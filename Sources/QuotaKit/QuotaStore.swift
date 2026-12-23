import Darwin
import Foundation
import Observation

@MainActor @Observable
public final class QuotaStore {
    public private(set) var snapshot: Snapshot = .empty
    public private(set) var refreshing: Set<Source> = []
    public private(set) var addingSource: Source?
    public var isAddingAccount: Bool { addingSource != nil }
    public private(set) var addAccountMessage: String?
    public private(set) var removeAccountMessage: String?
    public private(set) var removingAccountIDs: Set<String> = []
    public private(set) var copiedAccountID: String?
    public private(set) var copyKeyError: String?
    public var hasCopiedKey: Bool { clipboard.hasActiveCopy }
    public private(set) var lastOpened: Date?
    public private(set) var lastCoreError: String?
    var failureSpans = FailureSpans()
    private(set) var keysLoadFailed = false
    /// Seconds the Mac has been awake: a night asleep must not count as hours of failure.
    @ObservationIgnored var uptime: () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    public var refreshMode: RefreshMode

    /// A core that cannot run cannot record its failures either, so the pause is kept here.
    private static let brokenCorePause: TimeInterval = 300

    private let core: any QuotaCore
    private let keyStore: any KeyStoring
    private let clipboard: KeyClipboard
    private let stateDirectory: URL?
    private let now: @Sendable () -> Date
    private var storedKeys: [String: StoredKey] = [:]
    private var keyLoadTask: Task<Bool, Never>?
    private var keysLoaded = false
    private var refreshTasks: [Source: Task<Void, Never>] = [:]
    private var addAccountTask: Task<Void, Never>?
    private var userCancelledAdd = false
    private var removeAccountTasks: [String: Task<Void, Never>] = [:]
    private var copiedResetTask: Task<Void, Never>?
    private var brokenCoreUntil: [Source: Date] = [:]
    private var watcher: DirectoryWatcher?
    private var debounceTask: Task<Void, Never>?

    public init(
        core: any QuotaCore,
        keyStore: any KeyStoring = KeychainKeyStore(),
        clipboard: KeyClipboard? = nil,
        stateDirectory: URL? = nil,
        refreshMode: RefreshMode = .automatic,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.core = core
        self.keyStore = keyStore
        self.clipboard = clipboard ?? KeyClipboard()
        self.stateDirectory = stateDirectory
        self.refreshMode = refreshMode
        self.now = now
        watchIfPossible()
    }

    public func load() async {
        defer { watchIfPossible() }
        do {
            snapshot = try await core.snapshot()
            lastCoreError = nil
        } catch {
            lastCoreError = String(describing: error)
        }
    }

    public func panelOpened() {
        let current = now()
        lastOpened = current
        triggerDueSources(.panelOpened, now: current)
    }

    public func tick(now: Date) { triggerDueSources(.background, now: now) }

    public func refresh(_ source: Source) {
        guard shouldConsiderRefresh(for: source),
              RefreshPolicy.isDue(
                  .manual, status: status(for: source), currentReadAt: currentReadAt(for: source),
                  lastOpened: lastOpened, mode: refreshMode, now: now()
              ) else { return }
        startRefresh(source)
    }

    public func clearAddAccountMessage() { addAccountMessage = nil }

    public func addAccount(_ source: Source) {
        guard addingSource == nil else { return }
        addingSource = source
        addAccountMessage = nil
        userCancelledAdd = false
        addAccountTask = Task { [weak self] in
            guard let self else { return }
            defer { self.finishAddAccount() }
            do {
                let updated = try await self.core.addAccount(source)
                self.snapshot = updated
                self.lastCoreError = nil
                self.addAccountMessage = nil
            } catch is CancellationError {
                self.addAccountMessage = nil
            } catch let error as AccountAddError {
                self.addAccountMessage = self.message(for: error, source: source)
            } catch {
                self.lastCoreError = String(describing: error)
                self.addAccountMessage = self.userCancelledAdd ? nil : Strings.couldNotSignIn
            }
        }
    }

    @discardableResult
    public func addKeyAccount(_ source: Source, rawKey: String) async -> Bool {
        guard source.isKeySource, addingSource == nil else { return false }
        guard let key = SourceInfo.cleanKey(rawKey) else {
            addAccountMessage = Strings.keyNotAccepted
            return false
        }
        addingSource = source
        addAccountMessage = nil
        userCancelledAdd = false
        var succeeded = false
        let task = Task { [weak self] in
            guard let self else { return }
            defer { self.finishAddAccount() }
            succeeded = await self.executeAddKey(source: source, key: key)
        }
        addAccountTask = task
        await task.value
        return succeeded
    }

    public func cancelAddAccount() {
        guard isAddingAccount, let task = addAccountTask else { return }
        userCancelledAdd = true
        task.cancel()
    }

    public func cancelSignInAndWait() {
        cancelAddAccount()
        core.terminateActiveProcesses()
    }

    public func removeAccount(id: String) {
        guard !removingAccountIDs.contains(id) else { return }
        removingAccountIDs.insert(id)
        removeAccountMessage = nil
        removeAccountTasks[id] = Task { [weak self] in
            guard let self else { return }
            defer {
                self.removingAccountIDs.remove(id)
                self.removeAccountTasks[id] = nil
            }
            await self.performRemoval(id: id)
        }
    }

    @discardableResult
    public func copyKey(id: String) async -> Bool {
        copyKeyError = nil
        guard await ensureKeysLoaded(retryAfterFailure: true), let entry = storedKeys[id] else {
            copyKeyError = Strings.couldNotReadKeychain
            return false
        }
        clipboard.copy(entry.key)
        copiedAccountID = id
        copiedResetTask?.cancel()
        copiedResetTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, self?.copiedAccountID == id else { return }
            self?.copiedAccountID = nil
        }
        return true
    }

    public func clearClipboard() {
        copiedResetTask?.cancel()
        copiedResetTask = nil
        copiedAccountID = nil
        clipboard.clearIfUnchanged()
    }

    public func stopWatching() {
        debounceTask?.cancel()
        debounceTask = nil
        watcher?.stop()
        watcher = nil
    }

    internal func waitForRefresh(_ source: Source) async { await refreshTasks[source]?.value }
    internal func waitForAddAccount() async { await addAccountTask?.value }
    internal func waitForRemoveAccount(id: String) async { await removeAccountTasks[id]?.value }

    private func executeAddKey(source: Source, key: String) async -> Bool {
        guard await ensureKeysLoaded() else {
            addAccountMessage = Strings.couldNotAddKey
            return false
        }
        if hasStoredKey(key, for: source) {
            addAccountMessage = Strings.keyAlreadyHere
            return false
        }
        // A running refresh does not know the new key and would drop its account again.
        await refreshTasks[source]?.value
        let id = SourceInfo.newKeyAccountID(for: source)
        let payload = KeyPayload(id: id, label: SourceInfo.keyLabel(for: key), key: key, region: nil)
        do {
            let updated = try await core.addKeyAccount(source, payload: payload)
            return await keepKey(of: payload, updated: updated)
        } catch let error as AccountAddError {
            addAccountMessage = message(for: error, source: source)
        } catch {
            addAccountMessage = userCancelledAdd ? nil : Strings.couldNotAddKey
        }
        return false
    }

    private func keepKey(of payload: KeyPayload, updated: Snapshot) async -> Bool {
        let region = updated.accounts.first { $0.id == payload.id }?.region
        let entry = StoredKey(key: payload.key, region: region, addedAt: now())
        let store = keyStore
        do {
            try await Task.detached(priority: .userInitiated) {
                try store.save(entry, for: payload.id)
            }.value
        } catch {
            // Without its key the account could never be refreshed.
            if let cleaned = try? await core.removeAccount(id: payload.id) { snapshot = cleaned }
            addAccountMessage = Strings.couldNotAddKey
            return false
        }
        storedKeys[payload.id] = entry
        snapshot = updated
        lastCoreError = nil
        return true
    }

    private func performRemoval(id: String) async {
        if let source = SourceInfo.source(forAccountID: id), source.isKeySource {
            await refreshTasks[source]?.value
            let store = keyStore
            do {
                try await Task.detached(priority: .userInitiated) {
                    try store.delete(id: id)
                }.value
                storedKeys.removeValue(forKey: id)
            } catch {
                removeAccountMessage = Strings.couldNotRemoveKey
                return
            }
        }
        do {
            let updated = try await core.removeAccount(id: id)
            snapshot = updated
            lastCoreError = nil
        } catch {
            lastCoreError = String(describing: error)
        }
    }

    private func finishAddAccount() {
        addingSource = nil
        addAccountTask = nil
        userCancelledAdd = false
    }

    private func ensureKeysLoaded(retryAfterFailure: Bool = false) async -> Bool {
        if keysLoaded { return true }
        if keysLoadFailed && !retryAfterFailure { return false }
        if let existing = keyLoadTask { return await existing.value }

        let store = keyStore
        let task = Task<Bool, Never> { [weak self] in
            let result: Result<[String: StoredKey], Error> = await Task.detached(priority: .userInitiated) {
                Result { try store.loadAll() }
            }.value
            guard let self else { return false }
            switch result {
            case let .success(loaded):
                self.storedKeys = loaded
                self.keysLoaded = true
                self.keysLoadFailed = false
                return true
            case .failure:
                // Never replace keys with an empty list; core would drop accounts.
                self.keysLoadFailed = true
                return false
            }
        }
        keyLoadTask = task
        let ok = await task.value
        keyLoadTask = nil
        return ok
    }

    private func message(for error: AccountAddError, source: Source) -> String? {
        if userCancelledAdd { return nil }
        switch error {
        case .alreadyAdded: return source.isKeySource ? Strings.keyAlreadyHere : Strings.accountAlreadyHere
        case .cancelled: return Strings.signInNotCompleted
        case .notInstalled: return Strings.notInstalled(source)
        case .rejected: return Strings.keyNotAccepted
        case .unreachable: return Strings.couldNotReach(source)
        case .noPlan: return Strings.noPlanToShow
        case .failed: return source.isKeySource ? Strings.couldNotAddKey : Strings.couldNotSignIn
        }
    }

    private func triggerDueSources(_ trigger: Trigger, now: Date) {
        for source in Source.allCases where now >= brokenCoreUntil[source] ?? .distantPast {
            guard shouldConsiderRefresh(for: source),
                  RefreshPolicy.isDue(
                      trigger, status: status(for: source), currentReadAt: currentReadAt(for: source),
                      lastOpened: lastOpened, mode: refreshMode, now: now
                  ) else { continue }
            startRefresh(source)
        }
    }

    private func shouldConsiderRefresh(for source: Source) -> Bool {
        guard source.isKeySource else { return true }
        let isChanging = addingSource == source
            || removingAccountIDs.contains { SourceInfo.source(forAccountID: $0) == source }
        guard !isChanging, !keysLoadFailed else { return false }
        return !keysLoaded || hasSomethingToRefresh(source)
    }

    /// Accounts without a key count too: the empty list tells the core to drop them.
    private func hasSomethingToRefresh(_ source: Source) -> Bool {
        !keyPayloads(for: source).isEmpty || snapshot.accounts.contains { $0.source == source }
    }

    private func startRefresh(_ source: Source) {
        guard !refreshing.contains(source) else { return }
        refreshing.insert(source)
        refreshTasks[source] = Task { [weak self] in
            guard let self else { return }
            defer {
                self.refreshing.remove(source)
                self.refreshTasks[source] = nil
            }
            var payloads: [KeyPayload] = []
            if source.isKeySource {
                guard await self.ensureKeysLoaded() else { return }
                guard self.hasSomethingToRefresh(source) else { return }
                payloads = self.keyPayloads(for: source)
            }
            do {
                let updated = try await self.core.refresh(source, keys: payloads)
                self.snapshot = updated
                self.lastCoreError = nil
                self.brokenCoreUntil[source] = nil
                self.noteResult(of: source, hasFailed: updated.failingAccounts.contains { $0.source == source })
            } catch {
                self.lastCoreError = String(describing: error)
                self.brokenCoreUntil[source] = self.now().addingTimeInterval(Self.brokenCorePause)
                self.noteResult(of: source, hasFailed: true)
            }
        }
    }

    private func keyPayloads(for source: Source) -> [KeyPayload] {
        let prefix = "\(source.rawValue):"
        return storedKeys.filter { $0.key.hasPrefix(prefix) }.sorted { $0.key < $1.key }.map { id, entry in
            KeyPayload(id: id, label: SourceInfo.keyLabel(for: entry.key), key: entry.key, region: entry.region)
        }
    }

    private func hasStoredKey(_ key: String, for source: Source) -> Bool {
        storedKeys.contains { $0.key.hasPrefix("\(source.rawValue):") && $0.value.key == key }
    }

    private func status(for source: Source) -> SourceStatus? { snapshot.sources.first { $0.source == source } }

    private func currentReadAt(for source: Source) -> Date? {
        snapshot.accounts.filter { $0.source == source && $0.isActive }.map(\.readAt).max()
    }

    /// The directory does not exist until the core has run once.
    private func watchIfPossible() {
        guard watcher == nil, let stateDirectory else { return }
        watcher = DirectoryWatcher(directory: stateDirectory) { [weak self] in
            Task { @MainActor [weak self] in self?.scheduleDebouncedLoad() }
        }
    }

    private func scheduleDebouncedLoad() {
        debounceTask?.cancel()
        debounceTask = Task { [weak self] in
            // Coalesce rapid state.json temp-file writes into one load.
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, let self else { return }
            // From here on a further change must not stop the core while it writes.
            self.debounceTask = nil
            await self.load()
        }
    }
}

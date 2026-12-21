import Darwin
import Foundation
import Observation

@MainActor @Observable
public final class QuotaStore {
    public private(set) var snapshot: Snapshot = .empty
    public private(set) var refreshing: Set<Source> = []
    public private(set) var isAddingAccount = false
    public private(set) var addAccountMessage: String?
    public private(set) var removingAccountIDs: Set<String> = []
    public private(set) var lastOpened: Date?
    public private(set) var lastCoreError: String?
    public var refreshMode: RefreshMode

    /// A core that cannot run cannot record its failures either, so the pause is kept here.
    private static let brokenCorePause: TimeInterval = 300

    private let core: any QuotaCore
    private let stateDirectory: URL?
    private let now: @Sendable () -> Date
    private var refreshTasks: [Source: Task<Void, Never>] = [:]
    private var addAccountTask: Task<Void, Never>?
    private var userCancelledAdd = false
    private var removeAccountTasks: [String: Task<Void, Never>] = [:]
    private var brokenCoreUntil: [Source: Date] = [:]
    private var watcher: DirectoryWatcher?
    private var debounceTask: Task<Void, Never>?

    public init(
        core: any QuotaCore,
        stateDirectory: URL? = nil,
        refreshMode: RefreshMode = .automatic,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.core = core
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

    public func tick(now: Date) {
        triggerDueSources(.background, now: now)
    }

    public func refresh(_ source: Source) {
        let current = now()
        guard RefreshPolicy.isDue(
            .manual,
            status: status(for: source),
            currentReadAt: currentReadAt(for: source),
            lastOpened: lastOpened,
            mode: refreshMode,
            now: current
        ) else {
            return
        }
        startRefresh(source)
    }

    public func addAccount(_ source: Source) {
        guard !isAddingAccount else { return }
        isAddingAccount = true
        addAccountMessage = nil
        userCancelledAdd = false
        addAccountTask = Task { [weak self] in
            guard let self else { return }
            defer {
                self.isAddingAccount = false
                self.addAccountTask = nil
                self.userCancelledAdd = false
            }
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
        removeAccountTasks[id] = Task { [weak self] in
            guard let self else { return }
            defer {
                self.removingAccountIDs.remove(id)
                self.removeAccountTasks[id] = nil
            }
            do {
                let updated = try await self.core.removeAccount(id: id)
                self.snapshot = updated
                self.lastCoreError = nil
            } catch {
                self.lastCoreError = String(describing: error)
            }
        }
    }

    public func stopWatching() {
        debounceTask?.cancel()
        debounceTask = nil
        watcher?.stop()
        watcher = nil
    }

    internal func waitForRefresh(_ source: Source) async {
        await refreshTasks[source]?.value
    }

    internal func waitForAddAccount() async {
        await addAccountTask?.value
    }

    internal func waitForRemoveAccount(id: String) async {
        await removeAccountTasks[id]?.value
    }

    private func message(for error: AccountAddError, source: Source) -> String? {
        if userCancelledAdd { return nil }
        switch error {
        case .alreadyAdded: return Strings.accountAlreadyHere
        case .cancelled: return Strings.signInNotCompleted
        case .notInstalled: return Strings.notInstalled(source)
        case .failed: return Strings.couldNotSignIn
        }
    }

    private func triggerDueSources(_ trigger: Trigger, now: Date) {
        for source in Source.allCases where now >= brokenCoreUntil[source] ?? .distantPast {
            let due = RefreshPolicy.isDue(
                trigger,
                status: status(for: source),
                currentReadAt: currentReadAt(for: source),
                lastOpened: lastOpened,
                mode: refreshMode,
                now: now
            )
            if due {
                startRefresh(source)
            }
        }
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
            do {
                let updated = try await self.core.refresh(source)
                self.snapshot = updated
                self.lastCoreError = nil
                self.brokenCoreUntil[source] = nil
            } catch {
                self.lastCoreError = String(describing: error)
                self.brokenCoreUntil[source] = self.now().addingTimeInterval(Self.brokenCorePause)
            }
        }
    }

    private func status(for source: Source) -> SourceStatus? {
        snapshot.sources.first { $0.source == source }
    }

    private func currentReadAt(for source: Source) -> Date? {
        snapshot.accounts
            .filter { $0.source == source && $0.isActive }
            .map(\.readAt)
            .max()
    }

    /// The directory does not exist until the core has run once.
    private func watchIfPossible() {
        guard watcher == nil, let stateDirectory else { return }
        watcher = DirectoryWatcher(directory: stateDirectory) { [weak self] in
            Task { @MainActor [weak self] in
                self?.scheduleDebouncedLoad()
            }
        }
    }

    private func scheduleDebouncedLoad() {
        debounceTask?.cancel()
        debounceTask = Task { [weak self] in
            // Coalesce rapid state.json temp-file writes into one load.
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, let self else { return }
            await self.load()
        }
    }
}

private final class DirectoryWatcher: @unchecked Sendable {
    private let source: any DispatchSourceFileSystemObject

    init?(directory: URL, onEvent: @escaping @Sendable () -> Void) {
        let fd = open(directory.path, O_EVTONLY)
        guard fd >= 0 else { return nil }

        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: fd,
            eventMask: .write,
            queue: DispatchQueue.global(qos: .utility)
        )
        source.setEventHandler(handler: onEvent)
        source.setCancelHandler {
            close(fd)
        }
        self.source = source
        source.resume()
    }

    func stop() {
        source.cancel()
    }

    deinit {
        source.cancel()
    }
}

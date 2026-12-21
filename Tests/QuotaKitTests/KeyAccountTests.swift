import Foundation
import Testing
@testable import QuotaKit

enum FakeKeyError: Error {
    case boom
    case keychainUnavailable
}

final class InMemoryKeyStore: KeyStoring, @unchecked Sendable {
    private let lock = NSLock()
    private var entries: [String: StoredKey]
    var failLoad = false
    var failSave = false
    var failDelete = false
    /// When set, reading waits until it is signalled, like a locked keychain.
    var loadGate: DispatchSemaphore?
    private(set) var loadCount = 0

    init(_ initial: [String: StoredKey] = [:]) {
        self.entries = initial
    }

    func allEntries() -> [String: StoredKey] {
        lock.withLock { entries }
    }

    func loadAll() throws -> [String: StoredKey] {
        loadGate?.wait()
        return try lock.withLock {
            loadCount += 1
            if failLoad { throw FakeKeyError.keychainUnavailable }
            return entries
        }
    }

    func save(_ entry: StoredKey, for id: String) throws {
        try lock.withLock {
            if failSave { throw FakeKeyError.keychainUnavailable }
            entries[id] = entry
        }
    }

    func delete(id: String) throws {
        try lock.withLock {
            if failDelete { throw FakeKeyError.keychainUnavailable }
            entries.removeValue(forKey: id)
        }
    }
}

actor FakeKeyCore: QuotaCore {
    var snapshotResult: Result<Snapshot, Error> = .success(.empty)
    var refreshResult: Result<Snapshot, Error> = .success(.empty)
    var addAccountResult: Result<Snapshot, Error> = .success(.empty)
    var addKeyResult: Result<Snapshot, Error> = .success(.empty)
    var removeResult: Result<Snapshot, Error> = .success(.empty)

    var holdsRefresh = false
    var refreshCalls: [(Source, [KeyPayload])] = []
    var addAccountCalls: [Source] = []
    var addKeyCalls: [(Source, KeyPayload)] = []
    var removedIDs: [String] = []

    func setHoldsRefresh(_ holds: Bool) { holdsRefresh = holds }
    func setSnapshotResult(_ result: Result<Snapshot, Error>) { snapshotResult = result }
    func setRefreshResult(_ result: Result<Snapshot, Error>) { refreshResult = result }
    func setAddAccountResult(_ result: Result<Snapshot, Error>) { addAccountResult = result }
    func setAddKeyResult(_ result: Result<Snapshot, Error>) { addKeyResult = result }
    func setRemoveResult(_ result: Result<Snapshot, Error>) { removeResult = result }

    func snapshot() async throws -> Snapshot {
        try snapshotResult.get()
    }

    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot {
        refreshCalls.append((source, keys))
        while holdsRefresh { try await Task.sleep(for: .milliseconds(5)) }
        return try refreshResult.get()
    }

    func usage() async throws -> UsageReport { .empty }

    func addAccount(_ source: Source) async throws -> Snapshot {
        addAccountCalls.append(source)
        return try addAccountResult.get()
    }

    func addKeyAccount(_ source: Source, payload: KeyPayload) async throws -> Snapshot {
        addKeyCalls.append((source, payload))
        return try addKeyResult.get()
    }

    func removeAccount(id: String) async throws -> Snapshot {
        removedIDs.append(id)
        return try removeResult.get()
    }
}

@Suite("KeyAccounts")
struct KeyAccountTests {
    private static let fixedNow = Date(timeIntervalSince1970: 1_800_000_000)

    @Test @MainActor func openingAddAccountStartsNothing() async {
        let core = FakeKeyCore()
        let keyStore = InMemoryKeyStore()
        let store = QuotaStore(core: core, keyStore: keyStore, now: { Self.fixedNow })
        let flow = AddAccountFlow()

        flow.openSourceList()
        flow.select(.gemini)
        flow.select(.kimi)

        #expect(flow.isExpanded == true)
        #expect(flow.selectedSource == .kimi)
        #expect(store.isAddingAccount == false)
        #expect(await core.addAccountCalls.isEmpty)
        #expect(await core.addKeyCalls.isEmpty)
        #expect(await core.refreshCalls.isEmpty)
    }

    @Test @MainActor func keyIsStoredOnlyAfterItWorked() async {
        let now = Self.fixedNow
        let core = FakeKeyCore()
        let keyStore = InMemoryKeyStore()
        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })

        let addedAccount = Account(
            id: "kimi:placeholder",
            source: .kimi,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now,
            changedAt: now,
            isCurrent: false,
            isManaged: true,
            region: "cn",
            windows: [Window(kind: .fiveHour, usedPercent: 27, resetsAt: now.addingTimeInterval(3_600))]
        )
        await core.setAddKeyResult(.success(Snapshot(schema: 1, accounts: [addedAccount], sources: [])))

        let ok = await store.addKeyAccount(.kimi, rawKey: "  sk-kimi-1234a3f2 \n")
        #expect(ok == true)
        #expect(store.addAccountMessage == nil)

        let calls = await core.addKeyCalls
        #expect(calls.count == 1)
        let payload = calls[0].1
        #expect(payload.id.hasPrefix("kimi:"))
        #expect(payload.label == "Key \u{00B7}\u{00B7}\u{00B7}a3f2")
        #expect(payload.key == "sk-kimi-1234a3f2")
        #expect(payload.region == nil)

        let stored = keyStore.allEntries()
        #expect(stored.count == 1)
        #expect(stored[payload.id]?.key == "sk-kimi-1234a3f2")
    }

    @Test @MainActor func failedKeyIsNotStored() async {
        let core = FakeKeyCore()
        let keyStore = InMemoryKeyStore()
        let store = QuotaStore(core: core, keyStore: keyStore, now: { Self.fixedNow })

        await core.setAddKeyResult(.failure(AccountAddError.rejected))
        let rejected = await store.addKeyAccount(.kimi, rawKey: "sk-kimi-badkey01")
        #expect(rejected == false)
        #expect(store.addAccountMessage == "That key was not accepted.")
        #expect(keyStore.allEntries().isEmpty)

        await core.setAddKeyResult(.failure(AccountAddError.unreachable))
        let unreachable = await store.addKeyAccount(.kimi, rawKey: "sk-kimi-badkey01")
        #expect(unreachable == false)
        #expect(store.addAccountMessage == "Could not reach Kimi Code. Check your connection.")
        #expect(keyStore.allEntries().isEmpty)

        await core.setAddKeyResult(.failure(AccountAddError.noPlan))
        let noPlan = await store.addKeyAccount(.openCodeGo, rawKey: "oc-key-12345678")
        #expect(noPlan == false)
        #expect(store.addAccountMessage == "This key has no plan to show.")
        #expect(keyStore.allEntries().isEmpty)
    }

    @Test @MainActor func sameKeyTwiceIsRefused() async {
        let now = Self.fixedNow
        let core = FakeKeyCore()
        let keyStore = InMemoryKeyStore([
            "kimi:11111111-1111-1111-1111-111111111111": StoredKey(
                key: "sk-kimi-1234a3f2",
                region: "cn",
                addedAt: now
            ),
        ])
        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })

        let ok = await store.addKeyAccount(.kimi, rawKey: "sk-kimi-1234a3f2")
        #expect(ok == false)
        #expect(store.addAccountMessage == "That key is already here.")
        #expect(await core.addKeyCalls.isEmpty)
        #expect(keyStore.allEntries().count == 1)
    }

    @Test @MainActor func removingDeletesTheKey() async {
        let now = Self.fixedNow
        let id = "kimi:11111111-1111-1111-1111-111111111111"
        let account = Account(
            id: id,
            source: .kimi,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now,
            changedAt: now,
            isCurrent: false,
            isManaged: true,
            windows: []
        )
        let core = FakeKeyCore()
        await core.setSnapshotResult(.success(Snapshot(schema: 1, accounts: [account], sources: [])))
        await core.setRemoveResult(.success(.empty))

        let keyStore = InMemoryKeyStore([
            id: StoredKey(key: "sk-kimi-1234a3f2", region: "cn", addedAt: now),
        ])
        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })
        await store.load()

        store.removeAccount(id: id)
        await store.waitForRemoveAccount(id: id)

        #expect(keyStore.allEntries().isEmpty)
        #expect(await core.removedIDs == [id])
        #expect(store.snapshot.accounts.isEmpty)
        #expect(store.removeAccountMessage == nil)
    }

    @Test @MainActor func refreshSendsEveryKeyOfTheSource() async {
        let now = Self.fixedNow
        let id1 = "kimi:11111111-1111-1111-1111-111111111111"
        let id2 = "kimi:22222222-2222-2222-2222-222222222222"
        let other = "deepSeek:33333333-3333-3333-3333-333333333333"
        let keyStore = InMemoryKeyStore([
            id1: StoredKey(key: "sk-kimi-aaaa1111", region: "cn", addedAt: now),
            id2: StoredKey(key: "sk-kimi-bbbb2222", region: "global", addedAt: now),
            other: StoredKey(key: "sk-ds-cccc3333", region: nil, addedAt: now),
        ])
        let core = FakeKeyCore()
        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })

        store.refresh(.kimi)
        await store.waitForRefresh(.kimi)

        let calls = await core.refreshCalls
        #expect(calls.count == 1)
        #expect(calls[0].0 == .kimi)
        #expect(calls[0].1.count == 2)
        #expect(Set(calls[0].1.map(\.id)) == [id1, id2])
        #expect(Set(calls[0].1.map(\.key)) == ["sk-kimi-aaaa1111", "sk-kimi-bbbb2222"])
        #expect(keyStore.loadCount == 1)
    }

    @Test @MainActor func sourcesWithoutKeysAreNeverRefreshed() async {
        let now = Self.fixedNow
        let core = FakeKeyCore()
        let keyStore = InMemoryKeyStore()
        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })

        await store.load()
        store.tick(now: now)
        for source in Source.allCases {
            await store.waitForRefresh(source)
        }

        let refreshedSources = Set((await core.refreshCalls).map(\.0))
        #expect(refreshedSources == [.claude, .codex, .gemini])
    }

    @Test func balanceOnlySourceTakesOneRow() {
        let now = Self.fixedNow
        let deepSeek = Account(
            id: "deepSeek:11111111-1111-1111-1111-111111111111",
            source: .deepSeek,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now,
            changedAt: now,
            isCurrent: false,
            isManaged: true,
            balance: "¥42.10",
            windows: []
        )
        #expect(SourceCard.isSingleRowBalanceCard(source: .deepSeek, accounts: [deepSeek]) == true)
        #expect(SourceCard.isSingleRowBalanceCard(source: .deepSeek, accounts: [deepSeek, deepSeek]) == false)
        #expect(SourceCard.isSingleRowBalanceCard(source: .kimi, accounts: [deepSeek]) == false)
    }

    @Test func rejectedKeyIsNamedAsSuch() {
        let now = Self.fixedNow
        let account = Account(
            id: "kimi:11111111-1111-1111-1111-111111111111",
            source: .kimi,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now.addingTimeInterval(-120),
            changedAt: now.addingTimeInterval(-120),
            isCurrent: false,
            isManaged: true,
            lastError: .signedOut,
            windows: [Window(kind: .fiveHour, usedPercent: 20, resetsAt: now.addingTimeInterval(3_600))]
        )
        #expect(SourceCard.accountHeaderSuffix(for: account, now: now) == "key not accepted")
    }

    @Test func existingAccountsDecodeWithoutBalanceOrRegion() throws {
        let json = """
        {
          "schema": 1,
          "accounts": [{
            "id": "claude:1", "source": "claude", "label": "a@b.com",
            "readAt": 1797844771, "changedAt": 1797844771, "isCurrent": true,
            "windows": []
          }],
          "sources": []
        }
        """
        let snapshot = try Snapshot.decode(from: Data(json.utf8))
        let account = try #require(snapshot.accounts.first)
        #expect(account.balance == nil)
        #expect(account.region == nil)
    }

    @Test func keyValidationAndLabelFormat() {
        #expect(SourceInfo.cleanKey("  sk-1234a3f2 \n") == "sk-1234a3f2")
        #expect(SourceInfo.cleanKey("short") == nil)
        #expect(SourceInfo.cleanKey("has space inside") == nil)
        #expect(SourceInfo.cleanKey("has\"quote1234") == nil)
        #expect(SourceInfo.cleanKey("has\\slash1234") == nil)
        #expect(SourceInfo.cleanKey("has\nnewline123") == nil)
        #expect(SourceInfo.keyLabel(for: "sk-1234a3f2") == "Key \u{00B7}\u{00B7}\u{00B7}a3f2")
    }

    @Test @MainActor func keychainLoadFailureKeepsSnapshotAndNeverSendsEmptyList() async {
        let now = Self.fixedNow
        let existing = Account(
            id: "kimi:11111111-1111-1111-1111-111111111111",
            source: .kimi,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now.addingTimeInterval(-3_600),
            changedAt: now.addingTimeInterval(-3_600),
            isCurrent: false,
            isManaged: true,
            windows: [Window(kind: .fiveHour, usedPercent: 30, resetsAt: now.addingTimeInterval(3_600))]
        )
        let core = FakeKeyCore()
        await core.setSnapshotResult(.success(Snapshot(schema: 1, accounts: [existing], sources: [])))

        let keyStore = InMemoryKeyStore()
        keyStore.failLoad = true

        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })
        await store.load()
        store.refresh(.kimi)
        await store.waitForRefresh(.kimi)

        #expect(store.snapshot.accounts == [existing])
        #expect(await core.refreshCalls.isEmpty)
    }

    @Test @MainActor func keychainDeleteFailureKeepsAccountAndShowsMessage() async {
        let now = Self.fixedNow
        let id = "kimi:11111111-1111-1111-1111-111111111111"
        let account = Account(
            id: id,
            source: .kimi,
            label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
            readAt: now,
            changedAt: now,
            isCurrent: false,
            isManaged: true,
            windows: []
        )
        let core = FakeKeyCore()
        await core.setSnapshotResult(.success(Snapshot(schema: 1, accounts: [account], sources: [])))

        let keyStore = InMemoryKeyStore([
            id: StoredKey(key: "sk-kimi-1234a3f2", region: "cn", addedAt: now),
        ])
        keyStore.failDelete = true

        let store = QuotaStore(core: core, keyStore: keyStore, now: { now })
        await store.load()
        store.removeAccount(id: id)
        await store.waitForRemoveAccount(id: id)

        #expect(await core.removedIDs.isEmpty)
        #expect(store.snapshot.accounts == [account])
        #expect(store.removeAccountMessage == "Could not remove this key.")
    }

    @Test func processCorePassesKeysViaStdinAndSurvivesEarlyExit() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-stdin-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let stdinCapture = dir.appendingPathComponent("stdin.json")
        let argsCapture = dir.appendingPathComponent("args.txt")
        let scriptURL = dir.appendingPathComponent("fake-core")
        let script = """
        #!/bin/sh
        printf '%s' "$*" > "\(argsCapture.path)"
        cat > "\(stdinCapture.path)"
        echo '{"schema":1,"accounts":[],"sources":[]}'
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        let payload = KeyPayload(id: "kimi:1111", label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2", key: "secret-key-a3f2", region: "cn")
        let core = ProcessCore(executableURL: scriptURL)
        _ = try await core.refresh(.kimi, keys: [payload])

        let args = try String(contentsOf: argsCapture, encoding: .utf8)
        let stdinText = try String(contentsOf: stdinCapture, encoding: .utf8)
        #expect(!args.contains("secret-key-a3f2"))
        #expect(stdinText.contains("secret-key-a3f2"))

        // Child that exits immediately without reading stdin must not cause SIGPIPE crash.
        let earlyExitURL = dir.appendingPathComponent("early-exit")
        let earlyScript = """
        #!/bin/sh
        exit 3
        """
        try earlyScript.write(to: earlyExitURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: earlyExitURL.path)

        let earlyCore = ProcessCore(executableURL: earlyExitURL)
        let bigPayload = KeyPayload(id: "kimi:2222", label: "Key \u{00B7}\u{00B7}\u{00B7}9999", key: String(repeating: "x", count: 500), region: nil)
        await #expect(throws: AccountAddError.failed) {
            _ = try await earlyCore.addKeyAccount(.kimi, payload: bigPayload)
        }
    }
}

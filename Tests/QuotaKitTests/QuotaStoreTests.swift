import Foundation
import Testing
@testable import QuotaKit

private enum FakeError: Error {
    case boom
}

private struct EmptyKeyStore: KeyStoring {
    func loadAll() throws -> [String: StoredKey] { [:] }
    func save(_ entry: StoredKey, for id: String) throws {}
    func delete(id: String) throws {}
}

private actor FakeQuotaCore: QuotaCore {
    var snapshotResult: Result<Snapshot, Error> = .success(.empty)
    var refreshResult: Result<Snapshot, Error> = .success(.empty)
    var addAccountResult: Result<Snapshot, Error> = .success(.empty)
    var removeAccountResult: Result<Snapshot, Error> = .success(.empty)
    var refreshCount: [Source: Int] = [:]
    var addAccountCount: [Source: Int] = [:]
    var removedIDs: [String] = []
    var snapshotCount = 0
    private var refreshGate: CheckedContinuation<Void, Never>?
    private var shouldSuspendRefresh = false
    private var addGate: CheckedContinuation<Void, Never>?
    private var shouldSuspendAdd = false

    func setSnapshotResult(_ result: Result<Snapshot, Error>) {
        snapshotResult = result
    }

    func setRefreshResult(_ result: Result<Snapshot, Error>) {
        refreshResult = result
    }

    func setAddAccountResult(_ result: Result<Snapshot, Error>) {
        addAccountResult = result
    }

    func setRemoveAccountResult(_ result: Result<Snapshot, Error>) {
        removeAccountResult = result
    }

    func suspendNextRefresh() {
        shouldSuspendRefresh = true
    }

    func releaseRefresh() {
        refreshGate?.resume()
        refreshGate = nil
        shouldSuspendRefresh = false
    }

    func suspendNextAdd() {
        shouldSuspendAdd = true
    }

    func releaseAdd() {
        addGate?.resume()
        addGate = nil
        shouldSuspendAdd = false
    }

    func snapshot() async throws -> Snapshot {
        snapshotCount += 1
        return try snapshotResult.get()
    }

    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot {
        refreshCount[source, default: 0] += 1
        if shouldSuspendRefresh {
            await withCheckedContinuation { continuation in
                refreshGate = continuation
            }
        }
        return try refreshResult.get()
    }

    func usage() async throws -> UsageReport {
        .empty
    }

    /// Waits for the condition itself, because a busy machine can be seconds late.
    func waitForSnapshots(_ count: Int) async throws {
        for _ in 0..<100 where snapshotCount < count {
            try await Task.sleep(for: .milliseconds(100))
        }
    }

    func addAccount(_ source: Source) async throws -> Snapshot {
        addAccountCount[source, default: 0] += 1
        if shouldSuspendAdd {
            await withCheckedContinuation { continuation in
                addGate = continuation
            }
        }
        return try addAccountResult.get()
    }

    func removeAccount(id: String) async throws -> Snapshot {
        removedIDs.append(id)
        return try removeAccountResult.get()
    }
}

@Suite("QuotaStore")
struct QuotaStoreTests {
    @Test @MainActor func usedUpQuotaIsNoFailureButABrokenUpdateIs() async {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func snapshot(error: SourceError?) -> Snapshot {
            Snapshot(schema: 1, accounts: [
                Account(
                    id: "claude:a", source: .claude, readAt: now, changedAt: now, isCurrent: true, lastError: error,
                    windows: [Window(kind: .weekly, usedPercent: 100, resetsAt: now.addingTimeInterval(3_600))]
                ),
            ], sources: [])
        }
        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore(), now: { now })

        await core.setSnapshotResult(.success(snapshot(error: nil)))
        await store.load()
        #expect(!store.hasUpdateFailure)

        await core.setSnapshotResult(.success(snapshot(error: .timedOut)))
        await store.load()
        #expect(store.hasUpdateFailure)

        await core.setSnapshotResult(.failure(FakeError.boom))
        await store.load()
        #expect(store.hasUpdateFailure)

        await core.setSnapshotResult(.success(snapshot(error: nil)))
        await store.load()
        #expect(!store.hasUpdateFailure)
    }

    @Test @MainActor func secondRefreshWhileRunningIsIgnored() async {
        let core = FakeQuotaCore()
        let updated = Snapshot(
            schema: 1,
            accounts: [],
            sources: [
                SourceStatus(
                    source: .claude,
                    isInstalled: true,
                    failures: 0,
                    lastAttemptAt: Date(timeIntervalSince1970: 1_800_000_000),
                    lastSuccessAt: Date(timeIntervalSince1970: 1_800_000_000),
                    lastError: nil
                ),
            ]
        )
        await core.setRefreshResult(.success(updated))
        await core.suspendNextRefresh()

        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())
        store.refresh(.claude)
        #expect(store.refreshing.contains(.claude))

        // Wait briefly so the first Task enters FakeQuotaCore.refresh.
        try? await Task.sleep(for: .milliseconds(20))
        store.refresh(.claude)

        await core.releaseRefresh()
        await store.waitForRefresh(.claude)

        #expect(store.refreshing.isEmpty)
        #expect(await core.refreshCount[.claude] == 1)
        #expect(store.snapshot == updated)
    }

    @Test @MainActor func failedCoreKeepsOldSnapshot() async {
        let initial = Snapshot(
            schema: 1,
            accounts: [
                Account(
                    id: "claude:1",
                    source: .claude,
                    label: "user@example.com",
                    readAt: Date(timeIntervalSince1970: 1_799_990_000),
                    changedAt: Date(timeIntervalSince1970: 1_799_990_000),
                    isCurrent: true,
                    windows: []
                ),
            ],
            sources: []
        )
        let core = FakeQuotaCore()
        await core.setSnapshotResult(.success(initial))

        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())
        await store.load()
        #expect(store.snapshot == initial)

        await core.setSnapshotResult(.failure(FakeError.boom))
        await store.load()
        #expect(store.snapshot == initial)

        await core.setRefreshResult(.failure(FakeError.boom))
        store.refresh(.claude)
        await store.waitForRefresh(.claude)
        #expect(store.snapshot == initial)
    }

    @Test @MainActor func stateDirectoryChangesDebounceIntoOneLoad() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-watch-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore(), stateDirectory: dir)
        defer { store.stopWatching() }

        let fileA = dir.appendingPathComponent("state.tmp")
        let fileB = dir.appendingPathComponent("state.json")
        try Data("a".utf8).write(to: fileA)
        try Data("b".utf8).write(to: fileB)
        try Data("c".utf8).write(to: fileB)

        try await core.waitForSnapshots(1)
        try await Task.sleep(for: .milliseconds(500))
        #expect(await core.snapshotCount == 1)
    }

    @Test @MainActor func startsWatchingOnceTheDirectoryAppears() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-late-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore(), stateDirectory: dir)
        defer { store.stopWatching() }

        // The core creates the directory on its first run.
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        await store.load()
        try Data("a".utf8).write(to: dir.appendingPathComponent("state.json"))

        try await core.waitForSnapshots(2)
        #expect(await core.snapshotCount == 2)
    }

    @Test @MainActor func brokenCoreIsNotRetriedOnEveryTick() async {
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        let core = FakeQuotaCore()
        await core.setRefreshResult(.failure(FakeError.boom))
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore(), now: { start })

        for seconds in [0, 30, 60, 270] {
            store.tick(now: start.addingTimeInterval(TimeInterval(seconds)))
            await store.waitForRefresh(.claude)
        }
        #expect(await core.refreshCount[.claude] == 1)

        store.tick(now: start.addingTimeInterval(300))
        await store.waitForRefresh(.claude)
        #expect(await core.refreshCount[.claude] == 2)
    }

    @Test @MainActor func permissionChangesDoNotCauseALoad() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-chmod-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore(), stateDirectory: dir)
        defer { store.stopWatching() }

        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path)

        try await Task.sleep(for: .milliseconds(600))
        #expect(await core.snapshotCount == 0)
    }

    @Test @MainActor func addAccountReplacesTheSnapshot() async {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let added = Snapshot(
            schema: 1,
            accounts: [
                Account(
                    id: "gemini:work@example.com",
                    source: .gemini,
                    label: "work@example.com",
                    readAt: now,
                    changedAt: now,
                    isCurrent: false,
                    isManaged: true,
                    windows: []
                ),
            ],
            sources: []
        )
        let core = FakeQuotaCore()
        await core.setAddAccountResult(.success(added))
        await core.suspendNextAdd()

        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())
        store.addAccount(.gemini)
        #expect(store.isAddingAccount == true)

        // Second sign-in while running is ignored.
        store.addAccount(.gemini)
        for _ in 0..<50 where await core.addAccountCount[.gemini, default: 0] == 0 {
            try? await Task.sleep(for: .milliseconds(10))
        }
        await core.releaseAdd()
        await store.waitForAddAccount()

        #expect(store.isAddingAccount == false)
        #expect(store.addAccountMessage == nil)
        #expect(store.snapshot == added)
        #expect(await core.addAccountCount[.gemini] == 1)
    }

    @Test @MainActor func addAccountReportsErrors() async {
        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())

        await core.setAddAccountResult(.failure(AccountAddError.alreadyAdded))
        store.addAccount(.gemini)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "That account is already here.")

        await core.setAddAccountResult(.failure(AccountAddError.cancelled))
        store.addAccount(.gemini)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "Sign-in was not completed.")

        await core.setAddAccountResult(.failure(AccountAddError.failed))
        store.addAccount(.gemini)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "Could not sign in.")
    }

    @Test @MainActor func cancellingSignInStopsTheCore() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-cancel-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let readyFile = dir.appendingPathComponent("ready")
        let termFile = dir.appendingPathComponent("term")
        let scriptURL = dir.appendingPathComponent("fake-core")
        let script = """
        #!/bin/sh
        if [ "$1" = "account" ] && [ "$2" = "add" ] && [ "$3" = "gemini" ]; then
          trap 'kill $!; echo caught > "\(termFile.path)"; echo cancelled >&2; exit 3' TERM
          echo started > "\(readyFile.path)"
          sleep 60 &
          wait $!
          exit 0
        fi
        exit 2
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        let core = ProcessCore(executableURL: scriptURL)
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())
        store.addAccount(.gemini)

        // Until its TERM trap is set. macOS can take seconds to start a new script on a busy machine.
        for _ in 0..<1200 where !FileManager.default.fileExists(atPath: readyFile.path) {
            try await Task.sleep(for: .milliseconds(25))
        }
        #expect(FileManager.default.fileExists(atPath: readyFile.path))

        store.cancelAddAccount()
        await store.waitForAddAccount()

        #expect(store.isAddingAccount == false)
        #expect(store.addAccountMessage == nil)
        #expect(FileManager.default.fileExists(atPath: termFile.path))
    }

    @Test @MainActor func quittingStopsRunningSignIn() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-quit-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let readyFile = dir.appendingPathComponent("ready")
        let termFile = dir.appendingPathComponent("term")
        let scriptURL = dir.appendingPathComponent("fake-core")
        let script = """
        #!/bin/sh
        trap 'kill $!; echo caught > "\(termFile.path)"; echo cancelled >&2; exit 3' TERM
        echo started > "\(readyFile.path)"
        sleep 60 &
        wait $!
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        let core = ProcessCore(executableURL: scriptURL)
        let store = QuotaStore(core: core, keyStore: EmptyKeyStore())
        store.addAccount(.gemini)

        for _ in 0..<1200 where !FileManager.default.fileExists(atPath: readyFile.path) {
            try await Task.sleep(for: .milliseconds(25))
        }
        #expect(FileManager.default.fileExists(atPath: readyFile.path))

        store.cancelSignInAndWait()
        #expect(FileManager.default.fileExists(atPath: termFile.path))
        await store.waitForAddAccount()
    }
}

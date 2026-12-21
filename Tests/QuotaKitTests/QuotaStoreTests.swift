import Foundation
import Testing
@testable import QuotaKit

private enum FakeError: Error {
    case boom
}

private actor FakeQuotaCore: QuotaCore {
    var snapshotResult: Result<Snapshot, Error> = .success(.empty)
    var refreshResult: Result<Snapshot, Error> = .success(.empty)
    var refreshCount: [Source: Int] = [:]
    var snapshotCount = 0
    private var refreshGate: CheckedContinuation<Void, Never>?
    private var shouldSuspendRefresh = false

    func setSnapshotResult(_ result: Result<Snapshot, Error>) {
        snapshotResult = result
    }

    func setRefreshResult(_ result: Result<Snapshot, Error>) {
        refreshResult = result
    }

    func suspendNextRefresh() {
        shouldSuspendRefresh = true
    }

    func releaseRefresh() {
        refreshGate?.resume()
        refreshGate = nil
        shouldSuspendRefresh = false
    }

    func snapshot() async throws -> Snapshot {
        snapshotCount += 1
        return try snapshotResult.get()
    }

    func refresh(_ source: Source) async throws -> Snapshot {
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
}

@Suite("QuotaStore")
struct QuotaStoreTests {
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

        let store = QuotaStore(core: core)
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

        let store = QuotaStore(core: core)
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
        let store = QuotaStore(core: core, stateDirectory: dir)
        defer { store.stopWatching() }

        let fileA = dir.appendingPathComponent("state.tmp")
        let fileB = dir.appendingPathComponent("state.json")
        try Data("a".utf8).write(to: fileA)
        try Data("b".utf8).write(to: fileB)
        try Data("c".utf8).write(to: fileB)

        for _ in 0..<50 where await core.snapshotCount == 0 {
            try await Task.sleep(for: .milliseconds(100))
        }
        try await Task.sleep(for: .milliseconds(500))
        #expect(await core.snapshotCount == 1)
    }

    @Test @MainActor func startsWatchingOnceTheDirectoryAppears() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-late-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let core = FakeQuotaCore()
        let store = QuotaStore(core: core, stateDirectory: dir)
        defer { store.stopWatching() }

        // The core creates the directory on its first run.
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        await store.load()
        try Data("a".utf8).write(to: dir.appendingPathComponent("state.json"))

        try await Task.sleep(for: .milliseconds(600))
        #expect(await core.snapshotCount == 2)
    }

    @Test @MainActor func brokenCoreIsNotRetriedOnEveryTick() async {
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        let core = FakeQuotaCore()
        await core.setRefreshResult(.failure(FakeError.boom))
        let store = QuotaStore(core: core, now: { start })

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
        let store = QuotaStore(core: core, stateDirectory: dir)
        defer { store.stopWatching() }

        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path)

        try await Task.sleep(for: .milliseconds(600))
        #expect(await core.snapshotCount == 0)
    }
}

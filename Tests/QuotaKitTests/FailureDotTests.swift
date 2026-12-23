import Foundation
import Testing
@testable import QuotaKit

private enum FakeError: Error {
    case boom
}

private struct NoKeys: KeyStoring {
    func loadAll() throws -> [String: StoredKey] { [:] }
    func save(_ entry: StoredKey, for id: String) throws {}
    func delete(id: String) throws {}
}

private actor FakeCore: QuotaCore {
    private var result: Result<Snapshot, Error> = .success(.empty)

    func set(_ result: Result<Snapshot, Error>) { self.result = result }
    func snapshot() async throws -> Snapshot { try result.get() }
    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot { try result.get() }
    func usage() async throws -> UsageReport { .empty }
    func addAccount(_ source: Source) async throws -> Snapshot { try result.get() }
    func removeAccount(id: String) async throws -> Snapshot { try result.get() }
}

/// Takes a moment to read, like the real core, and notes when it is stopped halfway.
private actor SlowCore: QuotaCore {
    private(set) var started = 0
    private(set) var finished = 0
    private(set) var stopped = 0

    func snapshot() async throws -> Snapshot {
        started += 1
        do {
            try await Task.sleep(for: .milliseconds(800))
        } catch {
            stopped += 1
            throw error
        }
        finished += 1
        return .empty
    }

    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot { .empty }
    func usage() async throws -> UsageReport { .empty }
    func addAccount(_ source: Source) async throws -> Snapshot { .empty }
    func removeAccount(id: String) async throws -> Snapshot { .empty }

    /// Waits for the condition itself, because a busy machine can be seconds late.
    func wait(until isDone: @Sendable (isolated SlowCore) -> Bool) async throws {
        for _ in 0..<200 where !isDone(self) {
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

@Suite("Red dot") @MainActor
struct FailureDotTests {
    private let core = FakeCore()
    private let store: QuotaStore

    init() { store = QuotaStore(core: core, keyStore: NoKeys()) }

    private func snapshot(claude: SourceError? = nil, gemini: SourceError? = nil) -> Snapshot {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func account(_ source: Source, _ error: SourceError?) -> Account {
            Account(
                id: "\(source.rawValue):a@example.com", source: source, readAt: now, changedAt: now, isCurrent: true,
                lastError: error, windows: []
            )
        }
        return Snapshot(schema: 1, accounts: [account(.claude, claude), account(.gemini, gemini)], sources: [])
    }

    private func refresh(_ source: Source, atMinute minute: Double, _ result: Result<Snapshot, Error>) async {
        store.uptime = { minute * 60 }
        await core.set(result)
        store.refresh(source)
        await store.waitForRefresh(source)
    }

    @Test func dotWaitsUntilUpdatesHaveFailedForHalfAnHour() async {
        await refresh(.claude, atMinute: 0, .success(snapshot(claude: .notUpdated)))
        #expect(store.hasUpdateFailure, "the panel says it at once")
        #expect(!store.showsFailureDot)
        await refresh(.claude, atMinute: 29, .success(snapshot(claude: .timedOut)))
        #expect(!store.showsFailureDot)
        await refresh(.claude, atMinute: 30, .success(snapshot(claude: .notUpdated)))
        #expect(store.showsFailureDot)
        await refresh(.claude, atMinute: 31, .success(snapshot()))
        #expect(!store.showsFailureDot)
    }

    @Test func aSuccessInBetweenStartsTheWaitAgain() async {
        await refresh(.claude, atMinute: 0, .success(snapshot(claude: .notUpdated)))
        await refresh(.claude, atMinute: 20, .success(snapshot()))
        await refresh(.claude, atMinute: 40, .success(snapshot(claude: .notUpdated)))
        await refresh(.claude, atMinute: 60, .success(snapshot(claude: .notUpdated)))
        #expect(!store.showsFailureDot)
    }

    @Test func oneFailureIsNotEnoughHoweverOldItIs() async {
        await refresh(.claude, atMinute: 0, .success(snapshot(claude: .notUpdated)))
        await refresh(.gemini, atMinute: 90, .success(snapshot(claude: .notUpdated, gemini: .timedOut)))
        #expect(!store.showsFailureDot)
    }

    @Test func aCoreThatKeepsFailingShowsTheDot() async {
        await refresh(.claude, atMinute: 0, .failure(FakeError.boom))
        #expect(!store.showsFailureDot)
        await refresh(.claude, atMinute: 30, .failure(FakeError.boom))
        #expect(store.showsFailureDot)
    }

    @Test func removingTheFailedAccountHidesTheDot() async {
        await refresh(.claude, atMinute: 0, .success(snapshot(claude: .signedOut)))
        await refresh(.claude, atMinute: 30, .success(snapshot(claude: .signedOut)))
        #expect(store.showsFailureDot)
        await core.set(.success(.empty))
        await store.load()
        #expect(!store.showsFailureDot)
    }

    /// Stopping it made a normal update look failed and left its half-written file behind.
    @Test func aRunningReadIsNotStoppedByTheNextChange() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-running-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let slow = SlowCore()
        let watching = QuotaStore(core: slow, keyStore: NoKeys(), stateDirectory: dir)
        defer { watching.stopWatching() }

        try Data("a".utf8).write(to: dir.appendingPathComponent("one.json"))
        try await slow.wait { $0.started == 1 }
        try Data("b".utf8).write(to: dir.appendingPathComponent("two.json"))
        try await slow.wait { $0.finished + $0.stopped == 2 }

        #expect(await slow.stopped == 0)
        #expect(await slow.finished == 2)
        #expect(!watching.hasUpdateFailure)
    }
}

import Foundation
import Testing
@testable import QuotaKit

@Suite("KeyFlow")
struct KeyFlowTests {
    private static let now = Date(timeIntervalSince1970: 1_800_000_000)
    private static let id = "kimi:11111111-1111-1111-1111-111111111111"

    private static func snapshot(ids: [String]) -> Snapshot {
        let accounts = ids.map { id in
            Account(
                id: id, source: .kimi, label: "Key", readAt: now, changedAt: now,
                isCurrent: false, isManaged: true, windows: []
            )
        }
        return Snapshot(schema: 1, accounts: accounts, sources: [])
    }

    private static func entry(_ key: String = "sk-kimi-1234a3f2") -> StoredKey {
        StoredKey(key: key, region: "cn", addedAt: now)
    }

    @MainActor
    private func waitUntil(_ condition: @MainActor () async -> Bool) async throws {
        for _ in 0..<1_000 {
            if await condition() { return }
            try await Task.sleep(for: .milliseconds(5))
        }
        Issue.record("condition not met in time")
    }

    /// Uses the real keychain under a throwaway service name: QUOTABAR_KEYCHAIN_TEST=1 swift test
    @Test(.enabled(if: ProcessInfo.processInfo.environment["QUOTABAR_KEYCHAIN_TEST"] == "1"))
    func realKeychainReturnsEverySavedKey() throws {
        let keychain = KeychainKeyStore(service: "local.quotabar.test.\(UUID().uuidString)")
        defer {
            try? keychain.delete(id: "kimi:a")
            try? keychain.delete(id: "kimi:b")
        }
        #expect(try keychain.loadAll().isEmpty)
        try keychain.save(Self.entry("made-up-key-a"), for: "kimi:a")
        try keychain.save(Self.entry("made-up-key-b"), for: "kimi:b")
        try keychain.save(Self.entry("made-up-key-c"), for: "kimi:b")
        #expect(try keychain.loadAll() == ["kimi:a": Self.entry("made-up-key-a"), "kimi:b": Self.entry("made-up-key-c")])
        try keychain.delete(id: "kimi:a")
        #expect(try keychain.loadAll().keys.sorted() == ["kimi:b"])
    }

    @Test @MainActor func numbersDoNotWaitForTheKeychain() async {
        let gate = DispatchSemaphore(value: 0)
        let core = FakeKeyCore()
        await core.setSnapshotResult(.success(Self.snapshot(ids: [Self.id])))
        let keyStore = InMemoryKeyStore([Self.id: Self.entry()])
        keyStore.loadGate = gate
        let store = QuotaStore(core: core, keyStore: keyStore, now: { Self.now })
        // Lets a wrong implementation fail instead of hanging.
        DispatchQueue.global().asyncAfter(deadline: .now() + 3) { gate.signal() }

        await store.load()

        #expect(store.snapshot.accounts.count == 1)
        #expect(keyStore.loadCount == 0)
        gate.signal()
    }

    @Test @MainActor func accountIsTakenBackWhenItsKeyCannotBeSaved() async throws {
        let core = FakeKeyCore()
        await core.setAddKeyResult(.success(Self.snapshot(ids: [Self.id])))
        let keyStore = InMemoryKeyStore()
        keyStore.failSave = true
        let store = QuotaStore(core: core, keyStore: keyStore, now: { Self.now })

        let ok = await store.addKeyAccount(.kimi, rawKey: "sk-kimi-1234a3f2")

        #expect(ok == false)
        #expect(store.addAccountMessage == "Could not add this key.")
        let addedID = try #require(await core.addKeyCalls.first?.1.id)
        #expect(await core.removedIDs == [addedID])
        #expect(store.snapshot.accounts.isEmpty)
    }

    @Test @MainActor func accountsWhoseKeyIsGoneAreDropped() async {
        let core = FakeKeyCore()
        await core.setSnapshotResult(.success(Self.snapshot(ids: [Self.id])))
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { Self.now })
        await store.load()

        store.refresh(.kimi)
        await store.waitForRefresh(.kimi)

        #expect(await core.refreshCalls.count == 1)
        #expect(await core.refreshCalls.first?.1.isEmpty == true)
        #expect(store.snapshot.accounts.isEmpty)
    }

    @Test @MainActor func addingAndRefreshingTheSameSourceNeverOverlap() async throws {
        let core = FakeKeyCore()
        let first = Self.snapshot(ids: [Self.id])
        await core.setRefreshResult(.success(first))
        await core.setAddKeyResult(.success(Self.snapshot(ids: [Self.id, "kimi:new"])))
        await core.setHoldsRefresh(true)
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore([Self.id: Self.entry()]), now: { Self.now })
        store.refresh(.kimi)
        try await waitUntil { await core.refreshCalls.count == 1 }

        let adding = Task { await store.addKeyAccount(.kimi, rawKey: "sk-kimi-second-b7c8") }
        try await waitUntil { store.isAddingAccount }
        try await Task.sleep(for: .milliseconds(50))
        #expect(await core.addKeyCalls.isEmpty)

        await core.setHoldsRefresh(false)
        #expect(await adding.value == true)
        #expect(store.snapshot.accounts.count == 2)
    }

    @Test @MainActor func pressingAddTwiceAddsOnce() async {
        let core = FakeKeyCore()
        await core.setAddKeyResult(.success(Self.snapshot(ids: [Self.id])))
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { Self.now })

        async let one = store.addKeyAccount(.kimi, rawKey: "sk-kimi-1234a3f2")
        async let two = store.addKeyAccount(.kimi, rawKey: "sk-kimi-1234a3f2")
        let results = await [one, two]

        #expect(results.filter { $0 }.count == 1)
        #expect(await core.addKeyCalls.count == 1)
    }
}

import AppKit
import Foundation
import Testing
@testable import QuotaKit

@Suite("KeyClipboard")
@MainActor
struct KeyClipboardTests {
    nonisolated private static let fixedNow = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func copyPutsTheWholeKeyOnTheClipboard() {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        defer { clipboard.clearIfUnchanged() }

        clipboard.copy("sk-kimi-test-secret-a3f2")

        #expect(pasteboard.string(forType: .string) == "sk-kimi-test-secret-a3f2")
        #expect(clipboard.hasActiveCopy)
    }

    @Test func copiedKeyIsConcealed() {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        defer { clipboard.clearIfUnchanged() }

        clipboard.copy("sk-kimi-test-secret-a3f2")

        #expect(pasteboard.types?.contains(KeyClipboard.concealedType) == true)
        #expect(pasteboard.data(forType: KeyClipboard.concealedType) == Data())
    }

    @Test func clipboardIsClearedAfterTheDelay() async {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .milliseconds(50))

        clipboard.copy("sk-kimi-test-secret-a3f2")
        #expect(pasteboard.string(forType: .string) == "sk-kimi-test-secret-a3f2")

        let cleared = await waitUntil {
            pasteboard.string(forType: .string) == nil && !clipboard.hasActiveCopy
        }
        #expect(cleared)
    }

    @Test func newerClipboardContentIsKept() async {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .milliseconds(50))

        clipboard.copy("sk-kimi-test-secret-a3f2")
        pasteboard.clearContents()
        pasteboard.setString("something-else", forType: .string)

        let finished = await waitUntil { !clipboard.hasActiveCopy }
        #expect(finished)
        #expect(pasteboard.string(forType: .string) == "something-else")
    }

    @Test func copyingAgainRestartsTheDelay() async {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .milliseconds(1_600))

        clipboard.copy("sk-kimi-first-1111")
        try? await Task.sleep(for: .milliseconds(800))
        clipboard.copy("sk-kimi-second-2222")
        try? await Task.sleep(for: .milliseconds(1_000))

        #expect(pasteboard.string(forType: .string) == "sk-kimi-second-2222")
        #expect(clipboard.hasActiveCopy)

        let cleared = await waitUntil {
            pasteboard.string(forType: .string) == nil && !clipboard.hasActiveCopy
        }
        #expect(cleared)
    }

    @Test func quittingClearsTheClipboard() {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        let store = QuotaStore(
            core: FakeKeyCore(),
            keyStore: InMemoryKeyStore(),
            clipboard: clipboard,
            now: { Self.fixedNow }
        )

        clipboard.copy("sk-kimi-test-secret-a3f2")
        store.clearClipboard()
        #expect(pasteboard.string(forType: .string) == nil)
        #expect(!clipboard.hasActiveCopy)

        clipboard.copy("sk-kimi-test-secret-a3f2")
        pasteboard.clearContents()
        pasteboard.setString("user-copy", forType: .string)
        store.clearClipboard()
        #expect(pasteboard.string(forType: .string) == "user-copy")
    }

    @Test func copyFailsWithoutTheKeychain() async {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        pasteboard.clearContents()
        pasteboard.setString("keep-me", forType: .string)

        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        let keyStore = InMemoryKeyStore()
        keyStore.failLoad = true
        let store = QuotaStore(
            core: FakeKeyCore(),
            keyStore: keyStore,
            clipboard: clipboard,
            now: { Self.fixedNow }
        )

        let copied = await store.copyKey(id: "kimi:11111111-1111-1111-1111-111111111111")

        #expect(!copied)
        #expect(store.copyKeyError == "Could not read the keychain.")
        #expect(store.copiedAccountID == nil)
        #expect(!clipboard.hasActiveCopy)
        #expect(pasteboard.string(forType: .string) == "keep-me")
    }

    @Test func copyTriesTheKeychainAgainAfterAFailure() async {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        defer { clipboard.clearIfUnchanged() }

        let id = "kimi:11111111-1111-1111-1111-111111111111"
        let keyStore = InMemoryKeyStore([
            id: StoredKey(key: "sk-kimi-recovered-a3f2", region: "cn", addedAt: Self.fixedNow),
        ])
        keyStore.failLoad = true
        let store = QuotaStore(
            core: FakeKeyCore(),
            keyStore: keyStore,
            clipboard: clipboard,
            now: { Self.fixedNow }
        )

        let first = await store.copyKey(id: id)
        #expect(!first)
        #expect(keyStore.loadCount == 1)
        #expect(store.copyKeyError == "Could not read the keychain.")

        keyStore.failLoad = false
        let second = await store.copyKey(id: id)
        #expect(second)
        #expect(keyStore.loadCount == 2)
        #expect(store.copyKeyError == nil)
        #expect(store.copiedAccountID == id)
        #expect(pasteboard.string(forType: .string) == "sk-kimi-recovered-a3f2")
    }

    private func waitUntil(
        timeout: Duration = .seconds(20),
        condition: @MainActor () -> Bool
    ) async -> Bool {
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: timeout)
        while clock.now < deadline {
            if condition() { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return condition()
    }
}

import Foundation
import Testing
@testable import QuotaKit

@Suite("CLIAccounts")
struct CLIAccountTests {
    private static let fixedNow = Date(timeIntervalSince1970: 1_800_000_000)

    @Test @MainActor func signInSourcesStartOnlyFromTheirButton() async {
        let core = FakeKeyCore()
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { Self.fixedNow })
        let flow = AddAccountFlow()

        #expect(Source.allCases.prefix(3) == [.claude, .codex, .gemini])
        #expect(SourceInfo.addableSources == Source.allCases)

        flow.openSourceList()
        for source in [Source.claude, .codex, .gemini] {
            flow.select(source)
            #expect(flow.isExpanded == true)
            #expect(flow.selectedSource == source)
            #expect(store.isAddingAccount == false)
        }

        #expect(await core.addAccountCalls.isEmpty)
        #expect(await core.refreshCalls.isEmpty)
        #expect(Strings.signInButton(.claude) == "Sign in with Claude")
        #expect(Strings.signInHint(.claude) == "Opens Claude sign-in in your browser. Your current sign-in stays as it is.")
        #expect(Strings.signInButton(.codex) == "Sign in with ChatGPT")
        #expect(Strings.signInHint(.codex) == "Opens ChatGPT sign-in in your browser. Your current sign-in stays as it is.")
        #expect(Strings.signInButton(.gemini) == "Sign in with Google")
        #expect(Strings.signInHint(.gemini) == "Opens Google sign-in in your browser. Your current sign-in stays as it is.")
    }

    @Test func codexCardAppearsOnlyWithAnAccount() {
        let now = Self.fixedNow
        let empty = Snapshot(
            schema: 1,
            accounts: [],
            sources: [
                SourceStatus(source: .codex, isInstalled: false, failures: 1, lastAttemptAt: now, lastSuccessAt: nil, lastError: .notInstalled),
            ]
        )
        #expect(PanelView.visibleSources(in: empty) == [.claude, .gemini])

        let signedOut = Snapshot(
            schema: 1,
            accounts: [],
            sources: [
                SourceStatus(source: .codex, isInstalled: true, failures: 1, lastAttemptAt: now, lastSuccessAt: nil, lastError: .signedOut),
            ]
        )
        #expect(PanelView.visibleSources(in: signedOut) == [.claude, .gemini])

        let codexAccount = Account(
            id: "codex:alex@example.com",
            source: .codex,
            label: "alex@example.com",
            readAt: now,
            changedAt: now,
            isCurrent: true,
            windows: [
                Window(kind: .fiveHour, usedPercent: 95, resetsAt: now.addingTimeInterval(3_600)),
                Window(kind: .weekly, usedPercent: 20, resetsAt: now.addingTimeInterval(3 * 86_400)),
            ]
        )
        let withCodex = Snapshot(schema: 1, accounts: [codexAccount], sources: [])
        #expect(PanelView.visibleSources(in: withCodex) == [.claude, .codex, .gemini])
        #expect(withCodex.lowAccountCount(now: now, countingOtherModels: false) == 1)
    }

    @Test @MainActor func codexIsRefreshedWithoutAnAccount() async {
        let now = Self.fixedNow
        let core = FakeKeyCore()
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { now })

        await store.load()
        store.tick(now: now)
        for source in Source.allCases {
            await store.waitForRefresh(source)
        }

        let refreshedSources = Set((await core.refreshCalls).map(\.0))
        #expect(refreshedSources.contains(.codex))
        #expect(refreshedSources == [.claude, .codex, .gemini])
    }

    @Test @MainActor func signInGoesToTheRightSource() async {
        let core = FakeKeyCore()
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { Self.fixedNow })
        let flow = AddAccountFlow()

        for source in [Source.claude, .codex, .gemini] {
            AccountsSection.startSignIn(for: source, flow: flow, store: store)
            #expect(flow.isExpanded == true)
            #expect(flow.selectedSource == source)
            await store.waitForAddAccount()
        }

        #expect(await core.addAccountCalls == [.claude, .codex, .gemini])
        #expect(Strings.signedInWithCLI(.claude) == "Signed in with claude")
        #expect(Strings.signedInWithCLI(.codex) == "Signed in with codex")
        #expect(Strings.signedInWithCLI(.gemini) == "Signed in with agy")
    }

    @Test @MainActor func codexNotInstalledSaysWhatToDo() async {
        let core = FakeKeyCore()
        await core.setAddAccountResult(.failure(AccountAddError.notInstalled))
        let store = QuotaStore(core: core, keyStore: InMemoryKeyStore(), now: { Self.fixedNow })

        store.addAccount(.codex)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "Codex was not found, or it does not start. Install it again and retry.")

        store.addAccount(.claude)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "Claude Code is not installed")

        store.addAccount(.gemini)
        await store.waitForAddAccount()
        #expect(store.addAccountMessage == "agy is not installed")
    }
}

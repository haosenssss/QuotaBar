import Foundation
import Testing
@testable import QuotaKit

@Suite("Models")
struct ModelsTests {
    @Test func decodesTheContract() throws {
        let json = """
        {
          "schema": 1,
          "accounts": [{
            "id": "claude:<uuid>", "source": "claude", "label": "a@b.com",
            "readAt": 1797844771, "changedAt": 1797844771, "isCurrent": true,
            "windows": [{"group": null, "kind": "fiveHour", "usedPercent": 45.2, "resetsAt": 1797846600}]
          }],
          "sources": [{
            "source": "claude", "isInstalled": true, "failures": 0,
            "lastAttemptAt": 1797844771, "lastSuccessAt": 1797844771, "lastError": null
          }]
        }
        """

        let snapshot = try Snapshot.decode(from: Data(json.utf8))
        #expect(snapshot.schema == 1)
        #expect(snapshot.accounts.count == 1)
        #expect(snapshot.sources.count == 1)

        let account = try #require(snapshot.accounts.first)
        #expect(account.id == "claude:<uuid>")
        #expect(account.source == .claude)
        #expect(account.label == "a@b.com")
        #expect(account.readAt == Date(timeIntervalSince1970: 1797844771))
        #expect(account.changedAt == Date(timeIntervalSince1970: 1797844771))
        #expect(account.isCurrent == true)

        let window = try #require(account.windows.first)
        #expect(window.group == nil)
        #expect(window.kind == .fiveHour)
        #expect(window.usedPercent == 45.2)
        #expect(window.resetsAt == Date(timeIntervalSince1970: 1797846600))

        let status = try #require(snapshot.sources.first)
        #expect(status.source == .claude)
        #expect(status.isInstalled == true)
        #expect(status.failures == 0)
        #expect(status.lastAttemptAt == Date(timeIntervalSince1970: 1797844771))
        #expect(status.lastSuccessAt == Date(timeIntervalSince1970: 1797844771))
        #expect(status.lastError == nil)
    }

    @Test func processCoreRunsFakeScript() async throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("quotabar-core-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let scriptURL = dir.appendingPathComponent("fake-core")
        let script = """
        #!/bin/sh
        if [ "$1" = "snapshot" ]; then
          echo '{"schema":1,"accounts":[],"sources":[]}'
        else
          echo "unexpected args: $@" >&2
          exit 2
        fi
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        let core = ProcessCore(environment: ["QUOTABAR_CORE": scriptURL.path])
        let snapshot = try await core.snapshot()
        #expect(snapshot == Snapshot(schema: 1, accounts: [], sources: []))
    }

    @Test func accountWithoutIsManagedDecodes() throws {
        let json = """
        {
          "schema": 1,
          "accounts": [{
            "id": "gemini:a@b.com", "source": "gemini", "label": "a@b.com",
            "readAt": 1797844771, "changedAt": 1797844771, "isCurrent": true,
            "windows": []
          }],
          "sources": []
        }
        """
        let snapshot = try Snapshot.decode(from: Data(json.utf8))
        let account = try #require(snapshot.accounts.first)
        #expect(account.isManaged == false)
        #expect(account.lastError == nil)
    }

    @Test func managedAccountsCountAsLow() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let managedLow = Account(
            id: "gemini:work@example.com",
            source: .gemini,
            label: "work@example.com",
            readAt: now,
            changedAt: now,
            isCurrent: false,
            isManaged: true,
            windows: [
                Window(group: "gemini", kind: .fiveHour, usedPercent: 95, resetsAt: now.addingTimeInterval(3_600)),
            ]
        )
        let rememberedLow = Account(
            id: "gemini:old@example.com",
            source: .gemini,
            label: "old@example.com",
            readAt: now.addingTimeInterval(-86_400),
            changedAt: now.addingTimeInterval(-86_400),
            isCurrent: false,
            isManaged: false,
            windows: [
                Window(group: "gemini", kind: .fiveHour, usedPercent: 98, resetsAt: now.addingTimeInterval(3_600)),
            ]
        )
        let snapshot = Snapshot(schema: 1, accounts: [managedLow, rememberedLow], sources: [])
        #expect(snapshot.lowAccountCount(now: now, countingOtherModels: false) == 1)
    }

    @Test func foldedModelsDoNotRaiseAnAlert() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let windows = [("gemini", 20.0), ("thirdParty", 97.0)].map {
            Window(group: $0.0, kind: .weekly, usedPercent: $0.1, resetsAt: now.addingTimeInterval(3600))
        }
        let account = Account(
            id: "gemini:a", source: .gemini, label: nil, readAt: now, changedAt: now, isCurrent: true, windows: windows
        )
        let snapshot = Snapshot(schema: 1, accounts: [account], sources: [])
        #expect(snapshot.lowAccountCount(now: now, countingOtherModels: false) == 0)
        #expect(snapshot.lowAccountCount(now: now, countingOtherModels: true) == 1)
    }

    @Test func accountOrderIsStable() {
        let t1 = Date(timeIntervalSince1970: 1_800_000_100)
        let t2 = Date(timeIntervalSince1970: 1_800_000_200)
        let t3 = Date(timeIntervalSince1970: 1_800_000_300)

        let first = [
            Account(id: "gemini:z@example.com", source: .gemini, label: "z@example.com", readAt: t3, changedAt: t3, isCurrent: false, isManaged: true, windows: []),
            Account(id: "gemini:a@example.com", source: .gemini, label: "a@example.com", readAt: t1, changedAt: t1, isCurrent: false, isManaged: true, windows: []),
            Account(id: "gemini:cur@example.com", source: .gemini, label: "cur@example.com", readAt: t2, changedAt: t2, isCurrent: true, isManaged: false, windows: []),
        ]
        // Swap readAt timestamps to simulate a refresh updating one account more recently.
        let afterRefresh = [
            Account(id: "gemini:z@example.com", source: .gemini, label: "z@example.com", readAt: t1, changedAt: t1, isCurrent: false, isManaged: true, windows: []),
            Account(id: "gemini:a@example.com", source: .gemini, label: "a@example.com", readAt: t3, changedAt: t3, isCurrent: false, isManaged: true, windows: []),
            Account(id: "gemini:cur@example.com", source: .gemini, label: "cur@example.com", readAt: t1, changedAt: t1, isCurrent: true, isManaged: false, windows: []),
        ]

        let order1 = SourceCard.sortedAccounts(first).map(\.id)
        let order2 = SourceCard.sortedAccounts(afterRefresh).map(\.id)
        #expect(order1 == ["gemini:cur@example.com", "gemini:a@example.com", "gemini:z@example.com"])
        #expect(order2 == order1)
    }

    @Test func failedAccountIsMarkedOnItsOwn() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let ok = Account(
            id: "gemini:ok@example.com",
            source: .gemini,
            label: "ok@example.com",
            readAt: now.addingTimeInterval(-120),
            changedAt: now.addingTimeInterval(-120),
            isCurrent: false,
            isManaged: true,
            windows: [Window(group: "gemini", kind: .fiveHour, usedPercent: 20, resetsAt: now.addingTimeInterval(3_600))]
        )
        let failed = Account(
            id: "gemini:bad@example.com",
            source: .gemini,
            label: "bad@example.com",
            readAt: now.addingTimeInterval(-120),
            changedAt: now.addingTimeInterval(-120),
            isCurrent: false,
            isManaged: true,
            lastError: .timedOut,
            windows: [Window(group: "gemini", kind: .fiveHour, usedPercent: 20, resetsAt: now.addingTimeInterval(3_600))]
        )
        let signedOut = Account(
            id: "gemini:out@example.com",
            source: .gemini,
            label: "out@example.com",
            readAt: now.addingTimeInterval(-7_200),
            changedAt: now.addingTimeInterval(-7_200),
            isCurrent: false,
            isManaged: true,
            lastError: .signedOut,
            windows: [Window(group: "gemini", kind: .fiveHour, usedPercent: 20, resetsAt: now.addingTimeInterval(3_600))]
        )

        #expect(SourceCard.accountHeaderSuffix(for: ok, now: now) == nil)
        #expect(SourceCard.accountHeaderSuffix(for: failed, now: now) == "couldn't refresh")
        #expect(SourceCard.accountHeaderSuffix(for: signedOut, now: now) == "2h ago · signed out")
    }
}

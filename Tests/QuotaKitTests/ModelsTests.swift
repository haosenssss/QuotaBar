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

    @Test func decodesHookStatus() throws {
        let json = #"{"state":"installed","settingsFound":true}"#
        let status = try JSONDecoder.quotaDecoder.decode(HookStatus.self, from: Data(json.utf8))
        #expect(status == HookStatus(state: .installed, settingsFound: true))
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
        elif [ "$1" = "hook" ] && [ "$2" = "status" ]; then
          echo '{"state":"notInstalled","settingsFound":false}'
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

        let hookStatus = try await core.hook(.status)
        #expect(hookStatus == HookStatus(state: .notInstalled, settingsFound: false))
    }
}

import Foundation
import Testing
@testable import QuotaKit

@Suite("RefreshPolicy")
struct RefreshPolicyTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func intervalFollowsLastOpen() {
        #expect(RefreshPolicy.backgroundInterval(lastOpened: now.addingTimeInterval(-59 * 60), now: now) == 300)
        #expect(RefreshPolicy.backgroundInterval(lastOpened: now.addingTimeInterval(-61 * 60), now: now) == 900)
        #expect(RefreshPolicy.backgroundInterval(lastOpened: now.addingTimeInterval(-(3 * 3600 + 59 * 60)), now: now) == 900)
        #expect(RefreshPolicy.backgroundInterval(lastOpened: now.addingTimeInterval(-(4 * 3600 + 60)), now: now) == 1800)
        #expect(RefreshPolicy.backgroundInterval(lastOpened: nil, now: now) == 1800)
    }

    @Test func freshLocalReadingSkipsBackground() {
        let status = SourceStatus(
            source: .claude,
            isInstalled: true,
            failures: 0,
            lastAttemptAt: now.addingTimeInterval(-600),
            lastSuccessAt: now.addingTimeInterval(-600),
            lastError: nil
        )
        let due = RefreshPolicy.isDue(
            .background,
            status: status,
            currentReadAt: now.addingTimeInterval(-60),
            lastOpened: now.addingTimeInterval(-600),
            mode: .automatic,
            now: now
        )
        #expect(due == false)
    }

    @Test func whenOpenedModeNeverRunsInBackground() {
        let due = RefreshPolicy.isDue(
            .background,
            status: nil,
            currentReadAt: nil,
            lastOpened: now.addingTimeInterval(-60),
            mode: .whenOpened,
            now: now
        )
        #expect(due == false)
    }

    @Test func failuresBackOffUpToThirtyMinutes() {
        let cases: [(failures: Int, backoff: TimeInterval)] = [
            (1, 300),
            (2, 600),
            (3, 1200),
            (4, 1800),
            (7, 1800),
        ]

        for entry in cases {
            let tooSoon = SourceStatus(
                source: .claude,
                isInstalled: true,
                failures: entry.failures,
                lastAttemptAt: now.addingTimeInterval(-(entry.backoff - 1)),
                lastSuccessAt: now.addingTimeInterval(-7200),
                lastError: .failed
            )
            #expect(
                RefreshPolicy.isDue(
                    .background,
                    status: tooSoon,
                    currentReadAt: nil,
                    lastOpened: now.addingTimeInterval(-60),
                    mode: .automatic,
                    now: now
                ) == false
            )

            let ready = SourceStatus(
                source: .claude,
                isInstalled: true,
                failures: entry.failures,
                lastAttemptAt: now.addingTimeInterval(-entry.backoff),
                lastSuccessAt: now.addingTimeInterval(-7200),
                lastError: .failed
            )
            #expect(
                RefreshPolicy.isDue(
                    .background,
                    status: ready,
                    currentReadAt: nil,
                    lastOpened: now.addingTimeInterval(-60),
                    mode: .automatic,
                    now: now
                ) == true
            )
        }
    }

    @Test func manualWaitsSixtySeconds() {
        let recentAttempt = SourceStatus(
            source: .gemini,
            isInstalled: true,
            failures: 0,
            lastAttemptAt: now.addingTimeInterval(-59),
            lastSuccessAt: now.addingTimeInterval(-59),
            lastError: nil
        )
        #expect(
            RefreshPolicy.isDue(
                .manual,
                status: recentAttempt,
                currentReadAt: now.addingTimeInterval(-59),
                lastOpened: now,
                mode: .whenOpened,
                now: now
            ) == false
        )

        let readyAttempt = SourceStatus(
            source: .gemini,
            isInstalled: true,
            failures: 0,
            lastAttemptAt: now.addingTimeInterval(-60),
            lastSuccessAt: now.addingTimeInterval(-60),
            lastError: nil
        )
        #expect(
            RefreshPolicy.isDue(
                .manual,
                status: readyAttempt,
                currentReadAt: now.addingTimeInterval(-60),
                lastOpened: now,
                mode: .whenOpened,
                now: now
            ) == true
        )
    }

    @Test func notInstalledSkipsBackgroundOnly() {
        let status = SourceStatus(
            source: .claude,
            isInstalled: false,
            failures: 1,
            lastAttemptAt: now.addingTimeInterval(-3600),
            lastSuccessAt: nil,
            lastError: .notInstalled
        )
        #expect(
            RefreshPolicy.isDue(
                .background,
                status: status,
                currentReadAt: nil,
                lastOpened: now,
                mode: .automatic,
                now: now
            ) == false
        )
        #expect(
            RefreshPolicy.isDue(
                .panelOpened,
                status: status,
                currentReadAt: nil,
                lastOpened: now,
                mode: .automatic,
                now: now
            ) == true
        )
        #expect(
            RefreshPolicy.isDue(
                .manual,
                status: status,
                currentReadAt: nil,
                lastOpened: now,
                mode: .automatic,
                now: now
            ) == true
        )
    }
}

import Foundation
import Testing
@testable import QuotaKit

@Suite("WindowDisplay")
struct WindowDisplayTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func remainingMatchesOfficialRounding() {
        let future = now.addingTimeInterval(3600)
        let cases: [(used: Double, expected: Int)] = [
            (45.2, 54),
            (48.9, 51),
            (66.5, 33),
            (38.2, 61),
            ((1.0 - 0.5) * 100.0, 50),
        ]

        for entry in cases {
            let window = Window(group: nil, kind: .fiveHour, usedPercent: entry.used, resetsAt: future)
            let display = WindowDisplay(window, now: now)
            #expect(display.remaining == entry.expected)
            #expect(display.isInferred == false)
        }
    }

    /// Pairs of real fractions and what `agy usage` printed for them.
    @Test func geminiRoundsToTheNearestLikeAgy() {
        let cases: [(left: Double, expected: Int)] = [
            (0.75923, 76), (0.8929590582847595, 89), (0.8735879063606262, 87), (0.5, 50), (1, 100),
        ]
        for group in ["gemini", "thirdParty"] {
            for entry in cases {
                let window = Window(group: group, kind: .weekly, usedPercent: (1 - entry.left) * 100, resetsAt: now.addingTimeInterval(3600))
                #expect(WindowDisplay(window, now: now).remaining == entry.expected)
            }
        }
    }

    @Test func pastResetShowsInferredFull() {
        let pastWindow = Window(
            group: nil,
            kind: .fiveHour,
            usedPercent: 85.0,
            resetsAt: now.addingTimeInterval(-5)
        )
        let display = WindowDisplay(pastWindow, now: now)
        #expect(display.remaining == 100)
        #expect(display.fraction == 1.0)
        #expect(display.isInferred == true)
        #expect(display.level == .ok)
        #expect(display.countdown == "Reset")

        let exactResetWindow = Window(group: nil, kind: .fiveHour, usedPercent: 50.0, resetsAt: now)
        let exactDisplay = WindowDisplay(exactResetWindow, now: now)
        #expect(exactDisplay.remaining == 100)
        #expect(exactDisplay.isInferred == true)
        #expect(exactDisplay.countdown == "Reset")
    }

    @Test func countdownFormats() {
        let cases: [(seconds: TimeInterval, expected: String)] = [
            (8048, "2h 14m"),
            (2301, "38m"),
            (60, "1m"),
            (59, "<1m"),
            (86399, "23h 59m"),
            (367200, "4d 6h"),
        ]

        for entry in cases {
            let window = Window(
                group: nil,
                kind: .fiveHour,
                usedPercent: 20.0,
                resetsAt: now.addingTimeInterval(entry.seconds)
            )
            let display = WindowDisplay(window, now: now)
            #expect(display.countdown == entry.expected)
        }

        let unstarted = Window(group: nil, kind: .fiveHour, usedPercent: 0.0, resetsAt: nil)
        #expect(WindowDisplay(unstarted, now: now).countdown == "Not started")
    }

    @Test func quotaColorChangesAllTheWay() {
        func channels(_ hex: UInt32) -> [Double] { [16, 8, 0].map { Double(hex >> $0 & 0xFF) } }
        func difference(_ a: UInt32, _ b: UInt32) -> Double {
            zip(channels(a), channels(b)).map { ($0 - $1) * ($0 - $1) }.reduce(0, +).squareRoot()
        }
        for step in stride(from: 0.0, to: 1.0, by: 0.2) {
            let (lower, upper) = (Theme.quotaHex(step), Theme.quotaHex(step + 0.2))
            #expect(difference(lower.light, upper.light) > 30, "light, from \(step)")
            #expect(difference(lower.dark, upper.dark) > 30, "dark, from \(step)")
        }
        #expect(Theme.quotaHex(0).light == 0xB23A2A)
        #expect(Theme.quotaHex(1).dark == 0x7FB26F)
        #expect(Theme.quotaHex(-1) == Theme.quotaHex(0))
        #expect(Theme.quotaHex(2) == Theme.quotaHex(1))
    }

    @Test func levelThresholds() {
        let future = now.addingTimeInterval(3600)
        #expect(WindowDisplay(Window(kind: .fiveHour, usedPercent: 91.0, resetsAt: future), now: now).level == .critical)
        #expect(WindowDisplay(Window(kind: .fiveHour, usedPercent: 90.0, resetsAt: future), now: now).level == .low)
        #expect(WindowDisplay(Window(kind: .fiveHour, usedPercent: 71.0, resetsAt: future), now: now).level == .low)
        #expect(WindowDisplay(Window(kind: .fiveHour, usedPercent: 70.0, resetsAt: future), now: now).level == .ok)
    }
}

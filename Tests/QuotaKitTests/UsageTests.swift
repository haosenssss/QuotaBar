import Foundation
import Testing
@testable import QuotaKit

@Suite("Usage")
struct UsageTests {
    private static var testCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "America/Los_Angeles") ?? .current
        return cal
    }

    private func date(_ year: Int, _ month: Int, _ day: Int) -> Date {
        Self.testCalendar.date(from: DateComponents(year: year, month: month, day: day, hour: 12))!
    }

    @Test func decodesUsageReport() throws {
        let json = """
        {"schema":1,"generatedAt":1797846106,"days":[{"day":"2026-12-20","models":{"Opus 5.5":5700000,"Gemini 4 Neon":2000000}}]}
        """
        let report = try UsageReport.decode(from: Data(json.utf8))
        #expect(report.schema == 1)
        #expect(report.generatedAt == Date(timeIntervalSince1970: 1_797_846_106))
        #expect(report.days.count == 1)
        #expect(report.days[0].day == "2026-12-20")
        #expect(report.days[0].models["Opus 5.5"] == 5_700_000)
        #expect(report.days[0].models["Gemini 4 Neon"] == 2_000_000)
    }

    @Test func gridHas27ColumnsEndingToday() {
        let cal = Self.testCalendar
        // 2026-12-20 is Sunday -> 26 full weeks + 1 day = 183 cells (27 columns).
        let sunday = date(2026, 12, 20)
        let sundaySummary = UsageSummary(.empty, today: sunday, calendar: cal)
        #expect(sundaySummary.cells.count == 26 * 7 + 1)
        #expect(cal.component(.weekday, from: sundaySummary.cells[0].date) == 1)
        #expect(cal.isDate(sundaySummary.cells.last!.date, inSameDayAs: sunday))

        // 2026-12-23 is Wednesday -> 26 full weeks + 4 days = 186 cells (27 columns).
        let wednesday = date(2026, 12, 23)
        let wedSummary = UsageSummary(.empty, today: wednesday, calendar: cal)
        #expect(wedSummary.cells.count == 26 * 7 + 4)
        #expect(cal.component(.weekday, from: wedSummary.cells[0].date) == 1)
        #expect(cal.isDate(wedSummary.cells.last!.date, inSameDayAs: wednesday))

        // 2026-12-26 is Saturday -> 27 full weeks = 189 cells.
        let saturday = date(2026, 12, 26)
        let satSummary = UsageSummary(.empty, today: saturday, calendar: cal)
        #expect(satSummary.cells.count == 27 * 7)
        #expect(cal.isDate(satSummary.cells.last!.date, inSameDayAs: saturday))
    }

    @Test func levelsUseQuartilesOfActiveDays() {
        let cal = Self.testCalendar
        let today = date(2026, 12, 20)
        // 8 active days with distinct values: 100..800.
        // Sorted: [100, 200, 300, 400, 500, 600, 700, 800]
        // Indices floor(8*0.25)=2 (300), floor(8*0.5)=4 (500), floor(8*0.75)=6 (700)
        let days = [
            UsageReport.Day(day: "2026-12-13", models: ["Opus 5.5": 100]),
            UsageReport.Day(day: "2026-12-14", models: ["Opus 5.5": 200]),
            UsageReport.Day(day: "2026-12-15", models: ["Opus 5.5": 300]),
            UsageReport.Day(day: "2026-12-16", models: ["Opus 5.5": 400]),
            UsageReport.Day(day: "2026-12-17", models: ["Opus 5.5": 500]),
            UsageReport.Day(day: "2026-12-18", models: ["Opus 5.5": 600]),
            UsageReport.Day(day: "2026-12-19", models: ["Opus 5.5": 700]),
            UsageReport.Day(day: "2026-12-20", models: ["Opus 5.5": 800]),
        ]
        let summary = UsageSummary(UsageReport(days: days), today: today, calendar: cal)
        let lastNine = summary.cells.suffix(9).map(\.level)
        // Dec 12 (0) -> 0; 100,200,300 -> 1; 400,500 -> 2; 600,700 -> 3; 800 -> 4
        #expect(lastNine == [0, 1, 1, 1, 2, 2, 3, 3, 4])
    }

    @Test func numbersAreAbbreviated() {
        #expect(Strings.abbreviateTokens(0) == "0")
        #expect(Strings.abbreviateTokens(999) == "999")
        #expect(Strings.abbreviateTokens(1_000) == "1K")
        #expect(Strings.abbreviateTokens(123_400) == "123K")
        #expect(Strings.abbreviateTokens(7_700_000) == "7.7M")
        #expect(Strings.abbreviateTokens(99_949_999) == "99.9M")
        #expect(Strings.abbreviateTokens(179_000_000) == "179M")
        #expect(Strings.abbreviateTokens(999_499_999) == "999M")
        #expect(Strings.abbreviateTokens(999_500_000) == "1.0B")
        #expect(Strings.abbreviateTokens(5_553_500_000) == "5.6B")
        #expect(Strings.headlineTotal(391_975_271) == ("392", "million tokens"))
        #expect(Strings.headlineTotal(15_432_000_000) == ("15.4", "billion tokens"))
    }

    @Test func longestStreakCountsAcrossMonths() {
        let cal = Self.testCalendar
        let today = date(2026, 12, 20)
        // 5-day streak across Nov 28 .. Dec 2, plus a shorter 2-day streak on Dec 19..20.
        let days = [
            "2026-11-28", "2026-11-29", "2026-11-30", "2026-12-01", "2026-12-02",
            "2026-12-19", "2026-12-20",
        ].map { UsageReport.Day(day: $0, models: ["Opus 5.5": 1_000]) }

        let summary = UsageSummary(UsageReport(days: days), today: today, calendar: cal)
        #expect(summary.longestStreak == 5)
    }

    @Test func modelsKeepSevenAndMergeTheRest() {
        let cal = Self.testCalendar
        let today = date(2026, 12, 20)
        let models: [String: Int] = [
            "M1": 1000, "M2": 900, "M3": 800, "M4": 700,
            "M5": 600, "M6": 500, "M7": 400, "M8": 300,
            "M9": 200, "Other": 100,
        ]
        let summary = UsageSummary(
            UsageReport(days: [UsageReport.Day(day: "2026-12-20", models: models)]),
            today: today,
            calendar: cal
        )
        #expect(summary.models.count == 8)
        #expect(summary.models.prefix(7).map(\.name) == ["M1", "M2", "M3", "M4", "M5", "M6", "M7"])
        #expect(summary.models.last?.name == "Other")
        #expect(summary.models.last?.tokens == 600)

        // With <= 7 models and no Other, Other is omitted.
        let few = UsageSummary(
            UsageReport(days: [UsageReport.Day(day: "2026-12-20", models: ["M1": 500, "M2": 200])]),
            today: today,
            calendar: cal
        )
        #expect(few.models.map(\.name) == ["M1", "M2"])
    }

    @Test func emptyReportHasNoDivisionByZero() {
        let summary = UsageSummary(.empty, today: date(2026, 12, 20), calendar: Self.testCalendar)
        #expect(summary.total == 0)
        #expect(summary.today == 0)
        #expect(summary.week == 0)
        #expect(summary.month == 0)
        #expect(summary.longestStreak == 0)
        #expect(summary.models.isEmpty)
        #expect(summary.cells.allSatisfy { $0.tokens == 0 && $0.level == 0 && $0.topModel == nil })
    }

    @Test func daysOutsideTheRangeAreIgnored() {
        let cal = Self.testCalendar
        let today = date(2026, 12, 20)
        // Start of range for 2026-12-20 (Sunday) is 2026-06-21.
        let days = [
            UsageReport.Day(day: "2026-06-20", models: ["Old": 9_000_000]),
            UsageReport.Day(day: "2026-06-21", models: ["InRange": 1_000]),
            UsageReport.Day(day: "2026-12-20", models: ["InRange": 2_000]),
            UsageReport.Day(day: "2026-12-21", models: ["Future": 8_000_000]),
        ]
        let summary = UsageSummary(UsageReport(days: days), today: today, calendar: cal)
        #expect(summary.total == 3_000)
        #expect(summary.today == 2_000)
        #expect(summary.models.map(\.name) == ["InRange"])
    }

    @Test @MainActor func failedReadIsReportedAndTriedAgain() async {
        let core = FakeUsageCore()
        await core.setResult(.failure(CoreClientError.binaryNotFound))
        let store = UsageStore(core: core)
        store.loadIfNeeded()
        await store.waitForLoad()
        #expect(store.report == nil)
        #expect(store.lastError != nil)

        await core.setResult(.success(.empty))
        store.loadIfNeeded()
        await store.waitForLoad()
        #expect(store.report == .empty)
        #expect(store.lastError == nil)
    }

    @Test @MainActor func usageStoreCachesForFiveMinutes() async {
        let core = FakeUsageCore()
        let clock = MutableClock(Date(timeIntervalSince1970: 1_800_000_000))
        let report = UsageReport(
            schema: 1,
            generatedAt: clock.now(),
            days: [UsageReport.Day(day: "2026-12-20", models: ["Opus 5.5": 500])]
        )
        await core.setResult(.success(report))

        let store = UsageStore(core: core, now: { clock.now() })
        store.loadIfNeeded()
        await store.waitForLoad()
        #expect(await core.usageCount == 1)
        #expect(store.report == report)

        // Within 5 minutes: no reload.
        clock.advance(by: 299)
        store.loadIfNeeded()
        await store.waitForLoad()
        #expect(await core.usageCount == 1)

        // At 5 minutes: reloads.
        clock.advance(by: 1)
        store.loadIfNeeded()
        await store.waitForLoad()
        #expect(await core.usageCount == 2)
    }
}

private final class MutableClock: @unchecked Sendable {
    private let lock = NSLock()
    private var date: Date

    init(_ date: Date) {
        self.date = date
    }

    func now() -> Date {
        lock.withLock { date }
    }

    func advance(by seconds: TimeInterval) {
        lock.withLock { date = date.addingTimeInterval(seconds) }
    }
}

private actor FakeUsageCore: QuotaCore {
    var result: Result<UsageReport, Error> = .success(.empty)
    var usageCount = 0

    func setResult(_ value: Result<UsageReport, Error>) {
        result = value
    }

    func snapshot() async throws -> Snapshot { .empty }
    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot { .empty }
    func addAccount(_ source: Source) async throws -> Snapshot { .empty }
    func removeAccount(id: String) async throws -> Snapshot { .empty }
    func usage() async throws -> UsageReport {
        usageCount += 1
        return try result.get()
    }
}

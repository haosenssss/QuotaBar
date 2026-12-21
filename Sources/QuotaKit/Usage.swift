import Foundation

public struct UsageReport: Codable, Equatable, Sendable {
    public struct Day: Codable, Equatable, Sendable {
        public let day: String
        public let models: [String: Int]

        public init(day: String, models: [String: Int]) {
            self.day = day
            self.models = models
        }
    }

    public let schema: Int
    public let generatedAt: Date
    public let days: [Day]

    public static let empty = UsageReport(schema: 1, generatedAt: .distantPast, days: [])

    public init(schema: Int = 1, generatedAt: Date = .distantPast, days: [Day] = []) {
        self.schema = schema
        self.generatedAt = generatedAt
        self.days = days
    }

    public static func decode(from data: Data) throws -> UsageReport {
        try JSONDecoder.quotaDecoder.decode(UsageReport.self, from: data)
    }
}

public struct UsageSummary: Equatable, Sendable {
    public struct Cell: Equatable, Sendable {
        public let date: Date
        public let tokens: Int
        public let level: Int
        public let topModel: String?

        public init(date: Date, tokens: Int, level: Int, topModel: String?) {
            self.date = date
            self.tokens = tokens
            self.level = level
            self.topModel = topModel
        }
    }

    public struct ModelShare: Equatable, Sendable {
        public let name: String
        public let tokens: Int
        public let share: Double

        public init(name: String, tokens: Int, share: Double) {
            self.name = name
            self.tokens = tokens
            self.share = share
        }
    }

    public let total: Int
    public let today: Int
    public let week: Int
    public let month: Int
    public let longestStreak: Int
    public let cells: [Cell]
    public let models: [ModelShare]

    public static var localCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current
        return cal
    }

    public init(_ report: UsageReport, today: Date, calendar: Calendar = UsageSummary.localCalendar) {
        let endDay = calendar.startOfDay(for: today)
        let weekdayIndex = calendar.component(.weekday, from: endDay) - 1
        let dayCount = 26 * 7 + weekdayIndex + 1
        let startDay = calendar.date(byAdding: .day, value: -(dayCount - 1), to: endDay) ?? endDay

        let dates = (0..<dayCount).compactMap { offset in
            calendar.date(byAdding: .day, value: offset, to: startDay)
        }
        let lookup = Self.modelsByDay(report: report, start: startDay, end: endDay, calendar: calendar)
        let dayTotals = dates.map { Self.sumModels(lookup[$0]) }
        let thresholds = Self.quartileThresholds(dayTotals.filter { $0 > 0 })

        self.cells = zip(dates, dayTotals).map { date, tokens in
            Cell(
                date: date,
                tokens: tokens,
                level: Self.level(for: tokens, thresholds: thresholds),
                topModel: Self.topModel(in: lookup[date])
            )
        }
        self.total = dayTotals.reduce(0, +)
        self.today = dayTotals.last ?? 0
        self.week = dayTotals.suffix(7).reduce(0, +)
        self.month = dayTotals.suffix(30).reduce(0, +)
        self.longestStreak = Self.computeLongestStreak(dayTotals)
        self.models = Self.aggregateModels(from: lookup, total: self.total)
    }

    private static func modelsByDay(
        report: UsageReport,
        start: Date,
        end: Date,
        calendar: Calendar
    ) -> [Date: [String: Int]] {
        var result: [Date: [String: Int]] = [:]
        for entry in report.days {
            guard let date = parseLocalDay(entry.day, calendar: calendar),
                  date >= start, date <= end else {
                continue
            }
            var merged = result[date] ?? [:]
            for (model, count) in entry.models where count > 0 {
                merged[model, default: 0] += count
            }
            result[date] = merged
        }
        return result
    }

    /// Parses YYYY-MM-DD in the explicit Gregorian calendar's local time zone, never UTC.
    static func parseLocalDay(_ text: String, calendar: Calendar) -> Date? {
        let parts = text.split(separator: "-")
        guard parts.count == 3,
              let year = Int(parts[0]),
              let month = Int(parts[1]),
              let day = Int(parts[2]) else {
            return nil
        }
        var components = DateComponents()
        components.year = year
        components.month = month
        components.day = day
        guard let date = calendar.date(from: components) else { return nil }
        return calendar.startOfDay(for: date)
    }

    private static func sumModels(_ models: [String: Int]?) -> Int {
        guard let models else { return 0 }
        return models.values.reduce(0, +)
    }

    private static func quartileThresholds(_ activeTotals: [Int]) -> [Int] {
        guard !activeTotals.isEmpty else { return [] }
        let sorted = activeTotals.sorted()
        let count = sorted.count
        return [0.25, 0.5, 0.75].map { fraction in
            sorted[min(count - 1, Int(Double(count) * fraction))]
        }
    }

    private static func level(for tokens: Int, thresholds: [Int]) -> Int {
        guard tokens > 0 else { return 0 }
        return 1 + thresholds.filter { tokens > $0 }.count
    }

    private static func topModel(in models: [String: Int]?) -> String? {
        guard let models, !models.isEmpty else { return nil }
        return models.max { lhs, rhs in
            if lhs.value != rhs.value { return lhs.value < rhs.value }
            return lhs.key > rhs.key
        }?.key
    }

    private static func computeLongestStreak(_ totals: [Int]) -> Int {
        var current = 0
        var best = 0
        for value in totals {
            if value > 0 {
                current += 1
                best = max(best, current)
            } else {
                current = 0
            }
        }
        return best
    }

    private static func aggregateModels(from lookup: [Date: [String: Int]], total: Int) -> [ModelShare] {
        guard total > 0 else { return [] }
        var byModel: [String: Int] = [:]
        for dayModels in lookup.values {
            for (name, count) in dayModels where count > 0 {
                byModel[name, default: 0] += count
            }
        }
        var otherTokens = byModel.removeValue(forKey: "Other") ?? 0
        let sorted = byModel.sorted { lhs, rhs in
            if lhs.value != rhs.value { return lhs.value > rhs.value }
            return lhs.key < rhs.key
        }
        var shares = sorted.prefix(7).map { name, tokens in
            ModelShare(name: name, tokens: tokens, share: Double(tokens) / Double(total))
        }
        for (_, tokens) in sorted.dropFirst(7) {
            otherTokens += tokens
        }
        if otherTokens > 0 {
            shares.append(ModelShare(
                name: "Other",
                tokens: otherTokens,
                share: Double(otherTokens) / Double(total)
            ))
        }
        return shares
    }
}

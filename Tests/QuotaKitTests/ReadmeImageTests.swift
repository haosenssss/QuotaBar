import AppKit
import SwiftUI
import Testing
@testable import QuotaKit

/// Draws the pictures of the README from the app's own views and made-up data:
/// QUOTABAR_README_DIR="$PWD/docs" swift test --filter ReadmeImageTests
@Suite("ReadmeImages", .enabled(if: ProcessInfo.processInfo.environment["QUOTABAR_README_DIR"] != nil))
@MainActor
struct ReadmeImageTests {
    private static let now = Date(timeIntervalSince1970: 1_797_796_800)

    init() {
        RenderTests.registerFonts()
    }

    @Test func drawsTheHero() async throws {
        for dark in [false, true] {
            try write(hero, named: dark ? "hero-dark" : "hero-light", dark: dark)
            await Task.yield()
        }
    }

    @Test func drawsTheSourceIcons() throws {
        for source in Source.allCases {
            let tile = SourceIcon(source: source, size: 48)
                .frame(width: 88, height: 88)
                .background(Theme.bg, in: .rect(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(Theme.line, lineWidth: 1.5))
            // Always light: the tile keeps dark logos readable on GitHub's dark page.
            try write(tile, named: "sources/\(source.rawValue)", dark: false)
        }
    }

    private var hero: some View {
        HStack(alignment: .top, spacing: 28) {
            panel(.quota)
            panel(.usage)
        }
        .padding(.horizontal, 44)
        .padding(.vertical, 36)
        .background(Color(light: 0xEFEBDF, dark: 0x0F0F0E), in: .rect(cornerRadius: 18))
    }

    private func panel(_ tab: PanelTab) -> some View {
        PanelView(
            snapshot: snapshot, refreshing: [], maxHeight: 900, fixedNow: Self.now, selectedTab: tab,
            usageReport: usage, usageCalendar: Self.calendar, onRefresh: { _ in }, onOpenSettings: {}
        )
        .frame(width: PanelView.width)
        .shadow(color: .black.opacity(0.14), radius: 18, y: 8)
    }

    private static var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC") ?? .current
        return calendar
    }

    private var snapshot: Snapshot {
        Snapshot(schema: 1, accounts: [
            account("claude", .claude, nil, [(.fiveHour, 27, 2.2), (.weekly, 42, 98)], age: 20),
            account("codex", .codex, nil, [(.fiveHour, 12, 4.1), (.weekly, 35, 104)], age: 60),
            account("gemini:a", .gemini, "alex@example.com", [(.fiveHour, 76, 1.1), (.weekly, 11, 147)], age: 60),
            account("gemini:b", .gemini, "alex.dev@example.com", [(.fiveHour, 18, 3.7), (.weekly, 93, 41)], age: 60),
            account("deepSeek", .deepSeek, nil, [], balance: "$18.40", age: 120),
        ], sources: [])
    }

    private func account(
        _ id: String, _ source: Source, _ label: String?, _ windows: [(WindowKind, Double, Double)],
        balance: String? = nil, age: TimeInterval
    ) -> Account {
        let readAt = Self.now.addingTimeInterval(-age)
        return Account(
            id: id, source: source, label: label, readAt: readAt, changedAt: readAt, isCurrent: true, balance: balance,
            windows: windows.map { kind, used, hours in
                Window(
                    group: source == .gemini ? "gemini" : nil, kind: kind, usedPercent: used,
                    resetsAt: Self.now.addingTimeInterval(hours * 3_600)
                )
            }
        )
    }

    private var usage: UsageReport {
        let formatter = DateFormatter()
        formatter.calendar = Self.calendar
        formatter.timeZone = Self.calendar.timeZone
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd"
        let models: [(name: String, tokens: Int, everyDays: Int)] = [
            ("Opus 5.5", 420_000, 1), ("Gemini 4 Neon", 310_000, 2), ("Sonnet 5.5", 180_000, 3),
            ("Kimi K3", 150_000, 4), ("Haiku 5.5", 60_000, 4),
        ]
        let days = (0..<180).compactMap { offset -> UsageReport.Day? in
            // Busier lately, with free weekends now and then, like a real half year.
            let quiet = 1 + offset / 40
            guard offset == 0 || (offset * 5 + offset / 6) % (quiet + 6) >= quiet else { return nil }
            let factor = max(1, ((offset * 13) % 11) + 3 - quiet * 2)
            let date = Self.now.addingTimeInterval(-Double(offset) * 86_400)
            let used = models.filter { offset % $0.everyDays == 0 }.map { ($0.name, $0.tokens * factor) }
            return UsageReport.Day(day: formatter.string(from: date), models: Dictionary(uniqueKeysWithValues: used))
        }
        return UsageReport(schema: 1, generatedAt: Self.now, days: days)
    }

    private func write(_ view: some View, named name: String, dark: Bool) throws {
        let folder = URL(fileURLWithPath: ProcessInfo.processInfo.environment["QUOTABAR_README_DIR"] ?? "")
        let hosting = NSHostingView(rootView: view)
        hosting.frame = NSRect(origin: .zero, size: hosting.fittingSize)
        let window = NSWindow(contentRect: hosting.frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        let bitmap = try #require(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: bitmap)
        let file = folder.appendingPathComponent("\(name).png")
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try #require(bitmap.representation(using: .png, properties: [:])).write(to: file)
    }
}

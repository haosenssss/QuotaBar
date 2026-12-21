import AppKit
import CoreText
import SwiftUI
import Testing
@testable import QuotaKit

@Suite("Render", .serialized)
@MainActor
struct RenderTests {
    private static let fixedNow = Date(timeIntervalSince1970: 1_797_844_800)

    init() {
        Self.registerFonts()
    }

    static func registerFonts() {
        let fonts = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fonts")
        for weight in ["Regular", "Medium", "SemiBold"] {
            let url = fonts.appendingPathComponent("Poppins-\(weight).ttf")
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
        Font.registerLora(in: fonts)
        #expect(NSFont(name: "Poppins-SemiBold", size: 12) != nil)
        #expect(NSFont(name: "Lora-Medium", size: 38) != nil)
    }

    @Test func rendersPanel() async throws {
        let now = Self.fixedNow
        let sample = sampleSnapshot(now: now)
        let lightData = try render(
            PanelView(
                snapshot: sample,
                refreshing: [],
                maxHeight: 900,
                fixedNow: now,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: false
        )
        await Task.yield()
        let darkData = try render(
            PanelView(
                snapshot: sample,
                refreshing: [],
                maxHeight: 900,
                fixedNow: now,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: true
        )
        await Task.yield()
        let statesData = try render(
            statesView(now: now),
            width: PanelView.width,
            dark: false
        )

        #expect(!lightData.isEmpty)
        #expect(!darkData.isEmpty)
        #expect(!statesData.isEmpty)

        if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
            let folder = URL(fileURLWithPath: dir)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try lightData.write(to: folder.appendingPathComponent("light.png"))
            try darkData.write(to: folder.appendingPathComponent("dark.png"))
            try statesData.write(to: folder.appendingPathComponent("states.png"))
        }
    }

    @Test func rendersUsage() async throws {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "America/Los_Angeles") ?? .current
        let today = cal.date(from: DateComponents(year: 2026, month: 12, day: 20, hour: 12))!
        let report = sampleUsageReport(today: today, calendar: cal)

        let lightData = try render(
            PanelView(
                snapshot: .empty,
                refreshing: [],
                maxHeight: 900,
                fixedNow: today,
                selectedTab: .usage,
                usageReport: report,
                usageCalendar: cal,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: false
        )
        await Task.yield()
        let darkData = try render(
            PanelView(
                snapshot: .empty,
                refreshing: [],
                maxHeight: 900,
                fixedNow: today,
                selectedTab: .usage,
                usageReport: report,
                usageCalendar: cal,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: true
        )
        await Task.yield()
        let emptyData = try render(
            PanelView(
                snapshot: .empty,
                refreshing: [],
                maxHeight: 900,
                fixedNow: today,
                selectedTab: .usage,
                usageReport: .empty,
                usageCalendar: cal,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: false
        )

        #expect(!lightData.isEmpty)
        #expect(!darkData.isEmpty)
        #expect(!emptyData.isEmpty)

        if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
            let folder = URL(fileURLWithPath: dir)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try lightData.write(to: folder.appendingPathComponent("usage-light.png"))
            try darkData.write(to: folder.appendingPathComponent("usage-dark.png"))
            try emptyData.write(to: folder.appendingPathComponent("usage-empty.png"))
        }
    }

    @Test func rendersEveryQuotaColor() throws {
        let now = Self.fixedNow
        let rows = VStack(spacing: 6) {
            ForEach(0..<21) { step in
                QuotaRow(
                    window: Window(kind: .weekly, usedPercent: Double(step) * 5, resetsAt: now.addingTimeInterval(90_000)),
                    now: now
                )
            }
        }
        .padding(16)
        .background(Theme.card)
        for dark in [false, true] {
            let data = try render(rows, width: 348, dark: dark)
            #expect(!data.isEmpty)
            guard let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty else { continue }
            let folder = URL(fileURLWithPath: dir)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try data.write(to: folder.appendingPathComponent("quota-colors-\(dark ? "dark" : "light").png"))
        }
    }

    @Test func rendersSettings() async throws {
        let now = Self.fixedNow
        let accounts = [
            Account(
                id: "gemini:alex@example.com",
                source: .gemini,
                label: "alex@example.com",
                readAt: now.addingTimeInterval(-120),
                changedAt: now.addingTimeInterval(-120),
                isCurrent: true,
                isManaged: false,
                windows: []
            ),
            Account(
                id: "gemini:alex.work.very.long.email.address@company.example.com",
                source: .gemini,
                label: "alex.work.very.long.email.address@company.example.com",
                readAt: now.addingTimeInterval(-120),
                changedAt: now.addingTimeInterval(-120),
                isCurrent: false,
                isManaged: true,
                lastError: .signedOut,
                windows: []
            ),
            Account(
                id: "gemini:old.account@example.com",
                source: .gemini,
                label: "old.account@example.com",
                readAt: now.addingTimeInterval(-86_400),
                changedAt: now.addingTimeInterval(-86_400),
                isCurrent: false,
                isManaged: false,
                windows: []
            ),
        ]
        let sample = Snapshot(schema: 1, accounts: accounts, sources: [])
        let store = QuotaStore(core: StaticCore(snapshot: sample), keyStore: EmptyRenderKeyStore())
        await store.load()
        try withDefaults { defaults in
            let prefs = Preferences(defaults: defaults)
            let lightData = try render(
                SettingsView(preferences: prefs, store: store),
                width: 480,
                dark: false
            )
            let darkData = try render(
                SettingsView(preferences: prefs, store: store),
                width: 480,
                dark: true
            )

            #expect(!lightData.isEmpty)
            #expect(!darkData.isEmpty)

            if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
                let folder = URL(fileURLWithPath: dir)
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try lightData.write(to: folder.appendingPathComponent("settings-light.png"))
                try darkData.write(to: folder.appendingPathComponent("settings-dark.png"))
            }
        }
    }

    @Test func rendersKeySources() async throws {
        let now = Self.fixedNow
        let sample = allKeysSnapshot(now: now)
        let lightData = try render(
            PanelView(
                snapshot: sample,
                refreshing: [],
                maxHeight: 1200,
                fixedNow: now,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: false
        )
        await Task.yield()
        let darkData = try render(
            PanelView(
                snapshot: sample,
                refreshing: [],
                maxHeight: 1200,
                fixedNow: now,
                onRefresh: { _ in },
                onOpenSettings: {}
            ),
            width: PanelView.width,
            dark: true
        )

        #expect(!lightData.isEmpty)
        #expect(!darkData.isEmpty)

        if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
            let folder = URL(fileURLWithPath: dir)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try lightData.write(to: folder.appendingPathComponent("keys-light.png"))
            try darkData.write(to: folder.appendingPathComponent("keys-dark.png"))
        }
    }

    @Test func rendersAddAccountStates() async throws {
        let now = Self.fixedNow
        let existing = Snapshot(
            schema: 1,
            accounts: [
                Account(
                    id: "gemini:alex@example.com",
                    source: .gemini,
                    label: "alex@example.com",
                    readAt: now.addingTimeInterval(-120),
                    changedAt: now.addingTimeInterval(-120),
                    isCurrent: true,
                    windows: []
                ),
                Account(
                    id: "kimi:11111111-1111-1111-1111-111111111111",
                    source: .kimi,
                    label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
                    readAt: now.addingTimeInterval(-480),
                    changedAt: now.addingTimeInterval(-480),
                    isCurrent: false,
                    isManaged: true,
                    windows: []
                ),
            ],
            sources: []
        )
        let listStore = QuotaStore(core: StaticCore(snapshot: existing), keyStore: EmptyRenderKeyStore())
        await listStore.load()

        let errorStore = QuotaStore(core: StaticCore(snapshot: existing, addKeyError: .rejected), keyStore: EmptyRenderKeyStore())
        await errorStore.load()
        _ = await errorStore.addKeyAccount(.kimi, rawKey: "sk-kimi-invalid01")

        try withDefaults { defaults in
            let prefs = Preferences(defaults: defaults)
            let addListData = try render(
                SettingsView(
                    preferences: prefs,
                    store: listStore,
                    addFlow: AddAccountFlow(isExpanded: true, selectedSource: nil)
                ),
                width: 480,
                dark: false
            )
            let addKeyData = try render(
                SettingsView(
                    preferences: prefs,
                    store: errorStore,
                    addFlow: AddAccountFlow(isExpanded: true, selectedSource: .kimi),
                    initialKeyInput: "sk-kimi-invalid01"
                ),
                width: 480,
                dark: false
            )
            let addClaudeData = try render(
                SettingsView(
                    preferences: prefs,
                    store: listStore,
                    addFlow: AddAccountFlow(isExpanded: true, selectedSource: .claude)
                ),
                width: 480,
                dark: false
            )

            #expect(!addListData.isEmpty)
            #expect(!addKeyData.isEmpty)
            #expect(!addClaudeData.isEmpty)

            if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
                let folder = URL(fileURLWithPath: dir)
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try addListData.write(to: folder.appendingPathComponent("add-light.png"))
                try addKeyData.write(to: folder.appendingPathComponent("add-key-light.png"))
                try addClaudeData.write(to: folder.appendingPathComponent("add-claude-light.png"))
            }
        }
    }

    @Test func rendersCopiedKeySettings() async throws {
        let now = Self.fixedNow
        let firstID = "kimi:11111111-1111-1111-1111-111111111111"
        let secondID = "kimi:22222222-2222-2222-2222-222222222222"
        let sample = Snapshot(
            schema: 1,
            accounts: [
                Account(
                    id: firstID, source: .kimi, label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
                    readAt: now.addingTimeInterval(-120), changedAt: now.addingTimeInterval(-120),
                    isCurrent: false, isManaged: true, windows: []
                ),
                Account(
                    id: secondID, source: .kimi, label: "Key \u{00B7}\u{00B7}\u{00B7}9c1e",
                    readAt: now.addingTimeInterval(-240), changedAt: now.addingTimeInterval(-240),
                    isCurrent: false, isManaged: true, windows: []
                ),
            ],
            sources: []
        )
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let clipboard = KeyClipboard(pasteboard: pasteboard, clearAfter: .seconds(60))
        defer { clipboard.clearIfUnchanged() }
        let keyStore = InMemoryKeyStore([
            firstID: StoredKey(key: "sk-kimi-sample-a3f2", region: "cn", addedAt: now),
            secondID: StoredKey(key: "sk-kimi-sample-9c1e", region: "global", addedAt: now),
        ])
        let store = QuotaStore(core: StaticCore(snapshot: sample), keyStore: keyStore, clipboard: clipboard, now: { now })
        await store.load()
        #expect(await store.copyKey(id: firstID))

        try withDefaults { defaults in
            let prefs = Preferences(defaults: defaults)
            let lightData = try render(SettingsView(preferences: prefs, store: store), width: 480, dark: false)
            let darkData = try render(SettingsView(preferences: prefs, store: store), width: 480, dark: true)
            #expect(!lightData.isEmpty)
            #expect(!darkData.isEmpty)

            if let dir = ProcessInfo.processInfo.environment["QUOTABAR_RENDER_DIR"], !dir.isEmpty {
                let folder = URL(fileURLWithPath: dir)
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try lightData.write(to: folder.appendingPathComponent("copy-light.png"))
                try darkData.write(to: folder.appendingPathComponent("copy-dark.png"))
            }
        }
    }

    private func withDefaults(_ body: (UserDefaults) throws -> Void) throws {
        let name = "quotabar-render-test-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        try body(defaults)
    }

    private func allKeysSnapshot(now: Date) -> Snapshot {
        let extraCLI: [Account] = [
            Account(
                id: "claude:2", source: .claude, label: "alex.work@example.com",
                readAt: now.addingTimeInterval(-300), changedAt: now.addingTimeInterval(-300),
                isCurrent: false, isManaged: true,
                windows: [
                    Window(kind: .fiveHour, usedPercent: 31, resetsAt: now.addingTimeInterval(10_800)),
                    Window(kind: .weekly, usedPercent: 18, resetsAt: now.addingTimeInterval(5 * 86_400 + 4 * 3_600)),
                ]
            ),
            Account(
                id: "codex:alex@example.com", source: .codex, label: "alex@example.com",
                readAt: now.addingTimeInterval(-120), changedAt: now.addingTimeInterval(-120),
                isCurrent: true, isManaged: false,
                windows: [
                    Window(kind: .fiveHour, usedPercent: 22, resetsAt: now.addingTimeInterval(9_000)),
                    Window(kind: .weekly, usedPercent: 35, resetsAt: now.addingTimeInterval(4 * 86_400 + 8 * 3_600)),
                ]
            ),
        ]
        let accounts: [Account] = [
            Account(
                id: "kimi:1", source: .kimi, label: "Key \u{00B7}\u{00B7}\u{00B7}a3f2",
                readAt: now.addingTimeInterval(-480), changedAt: now.addingTimeInterval(-480),
                isCurrent: false, isManaged: true, region: "cn",
                windows: [
                    Window(kind: .fiveHour, usedPercent: 27, resetsAt: now.addingTimeInterval(14_571)),
                    Window(kind: .weekly, usedPercent: 34, resetsAt: now.addingTimeInterval(3 * 86_400 + 20 * 3_600)),
                ]
            ),
            Account(
                id: "kimi:2", source: .kimi, label: "Key \u{00B7}\u{00B7}\u{00B7}9c1e",
                readAt: now.addingTimeInterval(-480), changedAt: now.addingTimeInterval(-480),
                isCurrent: false, isManaged: true, lastError: .signedOut, region: "global",
                windows: [
                    Window(kind: .fiveHour, usedPercent: 0, resetsAt: nil),
                    Window(kind: .weekly, usedPercent: 3, resetsAt: now.addingTimeInterval(6 * 86_400 + 2 * 3_600)),
                ]
            ),
            Account(
                id: "openCodeGo:1", source: .openCodeGo, label: "Key \u{00B7}\u{00B7}\u{00B7}4b10",
                readAt: now.addingTimeInterval(-480), changedAt: now.addingTimeInterval(-480),
                isCurrent: false, isManaged: true,
                windows: [
                    Window(kind: .fiveHour, usedPercent: 45, resetsAt: now.addingTimeInterval(10_099)),
                    Window(kind: .weekly, usedPercent: 61, resetsAt: now.addingTimeInterval(2 * 86_400 + 14 * 3_600)),
                    Window(kind: .monthly, usedPercent: 36, resetsAt: now.addingTimeInterval(11 * 86_400 + 5 * 3_600)),
                ]
            ),
            Account(
                id: "glm:1", source: .glm, label: "Key \u{00B7}\u{00B7}\u{00B7}7d22",
                readAt: now.addingTimeInterval(-300), changedAt: now.addingTimeInterval(-300),
                isCurrent: false, isManaged: true,
                windows: [
                    Window(kind: .fiveHour, usedPercent: 18, resetsAt: now.addingTimeInterval(7_200)),
                    Window(kind: .weekly, usedPercent: 40, resetsAt: now.addingTimeInterval(4 * 86_400)),
                ]
            ),
            Account(
                id: "miniMax:1", source: .miniMax, label: "Key \u{00B7}\u{00B7}\u{00B7}8f91",
                readAt: now.addingTimeInterval(-300), changedAt: now.addingTimeInterval(-300),
                isCurrent: false, isManaged: true, region: "global",
                windows: [
                    Window(kind: .fiveHour, usedPercent: 78, resetsAt: now.addingTimeInterval(5_400)),
                    Window(kind: .weekly, usedPercent: 25, resetsAt: now.addingTimeInterval(5 * 86_400)),
                ]
            ),
            Account(
                id: "deepSeek:1", source: .deepSeek, label: "Key \u{00B7}\u{00B7}\u{00B7}2e04",
                readAt: now.addingTimeInterval(-180), changedAt: now.addingTimeInterval(-180),
                isCurrent: false, isManaged: true, balance: "¥42.10", windows: []
            ),
            Account(
                id: "openRouter:1", source: .openRouter, label: "Key \u{00B7}\u{00B7}\u{00B7}5a77",
                readAt: now.addingTimeInterval(-180), changedAt: now.addingTimeInterval(-180),
                isCurrent: false, isManaged: true, balance: "$37.66", windows: []
            ),
            Account(
                id: "openRouter:2", source: .openRouter, label: "Key \u{00B7}\u{00B7}\u{00B7}c901",
                readAt: now.addingTimeInterval(-180), changedAt: now.addingTimeInterval(-180),
                isCurrent: false, isManaged: true, balance: "$12.00", windows: []
            ),
        ]
        return Snapshot(
            schema: 1,
            accounts: sampleSnapshot(now: now).accounts + extraCLI + accounts,
            sources: sampleSnapshot(now: now).sources
        )
    }

    private func sampleUsageReport(today: Date, calendar: Calendar) -> UsageReport {
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd"

        // Made-up numbers, enough to fill the heatmap and the list of models.
        let models: [(name: String, tokens: Int, everyDays: Int)] = [
            ("Opus 5.5", 420_000, 1), ("Gemini 4 Neon", 310_000, 2), ("Sonnet 5.5", 180_000, 3),
            ("Kimi K3", 150_000, 4), ("Gemini 4 Hydrogen", 120_000, 5), ("Haiku 5.5", 60_000, 4),
            ("Fable 5.1", 90_000, 7), ("GLM 5", 50_000, 9), ("Opus 5", 40_000, 11),
        ]
        let days = (0..<180).compactMap { offset -> UsageReport.Day? in
            let isDayOff = offset % 7 == 3 || (offset > 45 && offset % 5 < 2)
            guard !isDayOff, let date = calendar.date(byAdding: .day, value: -offset, to: today) else { return nil }
            let factor = (offset * 7) % 10 + 1
            let used = models.filter { offset % $0.everyDays == 0 }.map { ($0.name, $0.tokens * factor) }
            return UsageReport.Day(day: formatter.string(from: date), models: Dictionary(uniqueKeysWithValues: used))
        }
        return UsageReport(schema: 1, generatedAt: today, days: days)
    }

    private func render(_ view: some View, width: CGFloat, dark: Bool) throws -> Data {
        let hosting = NSHostingView(rootView: view)
        let fitting = hosting.fittingSize
        let size = NSSize(width: width, height: max(fitting.height, 100))
        hosting.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(
            contentRect: hosting.frame,
            styleMask: .borderless,
            backing: .buffered,
            defer: false
        )
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        let bitmap = try #require(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
        hosting.cacheDisplay(in: hosting.bounds, to: bitmap)
        return try #require(bitmap.representation(using: .png, properties: [:]))
    }

    private func sampleSnapshot(now: Date) -> Snapshot {
        let claude = Account(
            id: "claude:1",
            source: .claude,
            label: "alex@example.com",
            readAt: now.addingTimeInterval(-10),
            changedAt: now.addingTimeInterval(-10),
            isCurrent: true,
            windows: [
                Window(kind: .fiveHour, usedPercent: 93, resetsAt: now.addingTimeInterval(2_301)),
                Window(kind: .weekly, usedPercent: 42, resetsAt: now.addingTimeInterval(4 * 86_400 + 2 * 3_600)),
            ]
        )
        let geminiPrimary = Account(
            id: "gemini:alex@example.com",
            source: .gemini,
            label: "alex@example.com",
            readAt: now.addingTimeInterval(-180),
            changedAt: now.addingTimeInterval(-180),
            isCurrent: true,
            windows: [
                Window(group: "gemini", kind: .fiveHour, usedPercent: 76, resetsAt: now.addingTimeInterval(3_993)),
                Window(group: "gemini", kind: .weekly, usedPercent: 11, resetsAt: now.addingTimeInterval(6 * 86_400 + 3 * 3_600)),
                Window(group: "thirdParty", kind: .fiveHour, usedPercent: 0, resetsAt: nil),
                Window(group: "thirdParty", kind: .weekly, usedPercent: 50, resetsAt: now.addingTimeInterval(6 * 86_400 + 11 * 3_600)),
            ]
        )
        let geminiSecondary = Account(
            id: "gemini:alex.dev@example.com",
            source: .gemini,
            label: "alex.dev@example.com",
            readAt: now.addingTimeInterval(-2 * 86_400),
            changedAt: now.addingTimeInterval(-2 * 86_400),
            isCurrent: false,
            windows: [
                Window(group: "gemini", kind: .fiveHour, usedPercent: 18, resetsAt: now.addingTimeInterval(13_512)),
                Window(group: "gemini", kind: .weekly, usedPercent: 29, resetsAt: now.addingTimeInterval(5 * 86_400 + 9 * 3_600)),
            ]
        )
        return Snapshot(
            schema: 1,
            accounts: [claude, geminiPrimary, geminiSecondary],
            sources: [
                SourceStatus(source: .claude, isInstalled: true, failures: 0, lastAttemptAt: now.addingTimeInterval(-10), lastSuccessAt: now.addingTimeInterval(-10), lastError: nil),
                SourceStatus(source: .gemini, isInstalled: true, failures: 0, lastAttemptAt: now.addingTimeInterval(-180), lastSuccessAt: now.addingTimeInterval(-180), lastError: nil),
            ]
        )
    }

    private func statesView(now: Date) -> some View {
        let oldClaude = Account(
            id: "claude:old",
            source: .claude,
            label: "alex@example.com",
            readAt: now.addingTimeInterval(-7_200),
            changedAt: now.addingTimeInterval(-7_200),
            isCurrent: true,
            windows: [
                Window(kind: .fiveHour, usedPercent: 45, resetsAt: now.addingTimeInterval(3_600)),
                Window(kind: .weekly, usedPercent: 20, resetsAt: now.addingTimeInterval(3 * 86_400)),
            ]
        )
        let inferredGemini = Account(
            id: "gemini:inferred",
            source: .gemini,
            label: "alex@example.com",
            readAt: now.addingTimeInterval(-3_600),
            changedAt: now.addingTimeInterval(-3_600),
            isCurrent: true,
            windows: [
                Window(group: "gemini", kind: .fiveHour, usedPercent: 60, resetsAt: now.addingTimeInterval(-60)),
                Window(group: "gemini", kind: .weekly, usedPercent: 30, resetsAt: now.addingTimeInterval(2 * 86_400)),
            ]
        )
        return VStack(spacing: 8) {
            SourceCard(
                source: .claude,
                accounts: [],
                status: SourceStatus(source: .claude, isInstalled: true, failures: 1, lastAttemptAt: now, lastSuccessAt: nil, lastError: .signedOut),
                isRefreshing: false,
                now: now,
                onRefresh: {}
            )
            SourceCard(
                source: .gemini,
                accounts: [],
                status: SourceStatus(source: .gemini, isInstalled: false, failures: 1, lastAttemptAt: now, lastSuccessAt: nil, lastError: .notInstalled),
                isRefreshing: false,
                now: now,
                onRefresh: {}
            )
            SourceCard(
                source: .claude,
                accounts: [],
                status: nil,
                isRefreshing: false,
                now: now,
                onRefresh: {}
            )
            SourceCard(
                source: .claude,
                accounts: [oldClaude],
                status: SourceStatus(source: .claude, isInstalled: true, failures: 2, lastAttemptAt: now, lastSuccessAt: now.addingTimeInterval(-7_200), lastError: .timedOut),
                isRefreshing: false,
                now: now,
                onRefresh: {}
            )
            SourceCard(
                source: .gemini,
                accounts: [inferredGemini],
                status: SourceStatus(source: .gemini, isInstalled: true, failures: 0, lastAttemptAt: now.addingTimeInterval(-3_600), lastSuccessAt: now.addingTimeInterval(-3_600), lastError: nil),
                isRefreshing: false,
                now: now,
                onRefresh: {}
            )
        }
        .padding(12)
        .frame(width: PanelView.width)
        .background(Theme.bg)
    }
}

private struct EmptyRenderKeyStore: KeyStoring {
    func loadAll() throws -> [String: StoredKey] { [:] }
    func save(_ entry: StoredKey, for id: String) throws {}
    func delete(id: String) throws {}
}

private struct StaticCore: QuotaCore {
    let snapshotValue: Snapshot
    let addKeyError: AccountAddError?

    init(snapshot: Snapshot, addKeyError: AccountAddError? = nil) {
        self.snapshotValue = snapshot
        self.addKeyError = addKeyError
    }

    func snapshot() async throws -> Snapshot { snapshotValue }
    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot { snapshotValue }
    func usage() async throws -> UsageReport { .empty }
    func addAccount(_ source: Source) async throws -> Snapshot { snapshotValue }
    func addKeyAccount(_ source: Source, payload: KeyPayload) async throws -> Snapshot {
        if let addKeyError { throw addKeyError }
        return snapshotValue
    }
    func removeAccount(id: String) async throws -> Snapshot { snapshotValue }
}

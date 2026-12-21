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
        let fonts = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fonts")
        for weight in ["Regular", "Medium", "SemiBold"] {
            let url = fonts.appendingPathComponent("Poppins-\(weight).ttf")
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
        #expect(NSFont(name: "Poppins-SemiBold", size: 12) != nil)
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

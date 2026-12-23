import SwiftUI

struct PanelView: View {
    static let width: CGFloat = 372
    private static let chromeHeight: CGFloat = 86

    private let store: QuotaStore?
    private let usageStore: UsageStore?
    private let staticSnapshot: Snapshot
    private let staticRefreshing: Set<Source>
    private let staticUsageReport: UsageReport?
    private let staticUsageFailed: Bool
    private let usageCalendar: Calendar
    let maxHeight: CGFloat
    private let fixedNow: Date?
    private let onRefresh: (Source) -> Void
    private let onSelectTab: (PanelTab) -> Void
    private let onToggleOtherModels: (Bool) -> Void
    private let onAddAccount: () -> Void
    private let onOpenSettings: () -> Void
    private let onHeightChange: (CGFloat) -> Void

    @State private var activeTab: PanelTab
    @State private var showsOtherModels: Bool
    @State private var listHeight: CGFloat = 0
    @State private var isHoveringAdd = false
    @State private var isHoveringSettings = false

    init(
        store: QuotaStore,
        usageStore: UsageStore,
        selectedTab: PanelTab,
        showsOtherModels: Bool,
        maxHeight: CGFloat,
        onSelectTab: @escaping (PanelTab) -> Void = { _ in },
        onToggleOtherModels: @escaping (Bool) -> Void = { _ in },
        onAddAccount: @escaping () -> Void = {},
        onOpenSettings: @escaping () -> Void,
        onHeightChange: @escaping (CGFloat) -> Void = { _ in }
    ) {
        self.store = store
        self.usageStore = usageStore
        self.staticSnapshot = .empty
        self.staticRefreshing = []
        self.staticUsageReport = nil
        self.staticUsageFailed = false
        self.usageCalendar = UsageSummary.localCalendar
        self.maxHeight = maxHeight
        self.fixedNow = nil
        self.onRefresh = { store.refresh($0) }
        self.onSelectTab = onSelectTab
        self.onToggleOtherModels = onToggleOtherModels
        self.onAddAccount = onAddAccount
        self.onOpenSettings = onOpenSettings
        self.onHeightChange = onHeightChange
        _activeTab = State(initialValue: selectedTab)
        _showsOtherModels = State(initialValue: showsOtherModels)
    }

    init(
        snapshot: Snapshot,
        refreshing: Set<Source>,
        maxHeight: CGFloat,
        fixedNow: Date? = nil,
        selectedTab: PanelTab = .quota,
        showsOtherModels: Bool = false,
        usageReport: UsageReport? = nil,
        usageFailed: Bool = false,
        usageCalendar: Calendar = UsageSummary.localCalendar,
        onRefresh: @escaping (Source) -> Void,
        onAddAccount: @escaping () -> Void = {},
        onOpenSettings: @escaping () -> Void,
        onHeightChange: @escaping (CGFloat) -> Void = { _ in }
    ) {
        self.store = nil
        self.usageStore = nil
        self.staticSnapshot = snapshot
        self.staticRefreshing = refreshing
        self.staticUsageReport = usageReport
        self.staticUsageFailed = usageFailed
        self.usageCalendar = usageCalendar
        self.maxHeight = maxHeight
        self.fixedNow = fixedNow
        self.onRefresh = onRefresh
        self.onSelectTab = { _ in }
        self.onToggleOtherModels = { _ in }
        self.onAddAccount = onAddAccount
        self.onOpenSettings = onOpenSettings
        self.onHeightChange = onHeightChange
        _activeTab = State(initialValue: selectedTab)
        _showsOtherModels = State(initialValue: showsOtherModels)
    }

    private var currentSnapshot: Snapshot { store?.snapshot ?? staticSnapshot }
    private var currentRefreshing: Set<Source> { store?.refreshing ?? staticRefreshing }
    private var currentUsageReport: UsageReport? { usageStore?.report ?? staticUsageReport }
    private var hasUsageFailed: Bool { usageStore.map { $0.lastError != nil } ?? staticUsageFailed }

    var body: some View {
        Group {
            if let fixedNow {
                content(now: fixedNow)
            } else {
                TimelineView(.periodic(from: .now, by: 10)) { context in
                    content(now: context.date)
                }
            }
        }
        .frame(width: Self.width)
        .fixedSize(horizontal: false, vertical: true)
        .background(Theme.bg, in: .rect(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(Theme.line, lineWidth: 1))
        .clipShape(.rect(cornerRadius: 18))
        .onGeometryChange(for: CGFloat.self, of: \.size.height, action: onHeightChange)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func content(now: Date) -> some View {
        let snap = currentSnapshot
        let active = currentRefreshing
        let headerNote = note(for: snap, now: now)
        return VStack(spacing: 0) {
            TabHeader(
                selectedTab: activeTab,
                noteText: headerNote.text,
                isCriticalNote: headerNote.isCritical,
                onSelect: { tab in
                    activeTab = tab
                    onSelectTab(tab)
                }
            )
            tabBody(snapshot: snap, refreshing: active, now: now)
            footer
        }
    }

    private func note(for snapshot: Snapshot, now: Date) -> (text: String?, isCritical: Bool) {
        if activeTab == .usage {
            return (Strings.readFromThisMac, false)
        }
        // Says at once what the red dot in the menu bar shows only when it lasts.
        let failingCount = snapshot.failingAccounts.count
        if failingCount > 0 {
            return (Strings.accountsNotUpdated(failingCount), true)
        }
        if store?.hasUpdateFailure == true {
            return (Strings.couldNotRefresh, true)
        }
        if let latest = latestUpdate(in: snapshot) {
            return (Strings.updatedAgo(latest, now: now), false)
        }
        return (nil, false)
    }

    @ViewBuilder
    private func tabBody(snapshot: Snapshot, refreshing: Set<Source>, now: Date) -> some View {
        let inner = Group {
            if activeTab == .quota {
                quotaCards(snapshot: snapshot, refreshing: refreshing, now: now)
            } else {
                UsageView(
                    report: currentUsageReport,
                    hasFailed: hasUsageFailed,
                    today: now,
                    calendar: usageCalendar
                )
            }
        }
        .id(activeTab)

        if fixedNow != nil {
            inner
        } else {
            ScrollView {
                inner.onGeometryChange(for: CGFloat.self, of: \.size.height) { listHeight = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollIndicators(.never)
            .frame(height: min(listHeight, max(120, maxHeight - Self.chromeHeight)))
        }
    }

    nonisolated static func visibleSources(in snapshot: Snapshot) -> [Source] {
        Source.allCases.filter { source in
            !source.hidesWhenEmpty || snapshot.accounts.contains { $0.source == source }
        }
    }

    private func quotaCards(snapshot: Snapshot, refreshing: Set<Source>, now: Date) -> some View {
        let visibleSources = Self.visibleSources(in: snapshot)
        return VStack(spacing: 8) {
            ForEach(visibleSources, id: \.self) { source in
                SourceCard(
                    source: source,
                    accounts: snapshot.accounts.filter { $0.source == source },
                    status: snapshot.sources.first { $0.source == source },
                    isRefreshing: refreshing.contains(source),
                    now: now,
                    showsOtherModels: showsOtherModels,
                    onToggleOtherModels: {
                        showsOtherModels.toggle()
                        onToggleOtherModels(showsOtherModels)
                    },
                    onRefresh: { onRefresh(source) }
                )
            }
        }
        .padding(.horizontal, 12)
    }

    private var footer: some View {
        HStack {
            Button(action: onAddAccount) {
                Text(Strings.addAccountPanelButton)
                    .font(.poppins(12, .medium))
                    .foregroundStyle(Theme.ink)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(isHoveringAdd ? Theme.track : .clear, in: .rect(cornerRadius: 6))
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Strings.addAccountAccessibility)
            .onHover { isHoveringAdd = $0 }
            Spacer()
            Button(action: onOpenSettings) {
                Text(Strings.settings)
                    .font(.poppins(12, .medium))
                    .foregroundStyle(Theme.ink)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(isHoveringSettings ? Theme.track : .clear, in: .rect(cornerRadius: 6))
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Strings.settings)
            .onHover { isHoveringSettings = $0 }
        }
        .padding(.top, 8)
        .padding(.horizontal, 10)
        .padding(.bottom, 10)
    }

    private func latestUpdate(in snapshot: Snapshot) -> Date? {
        let dates = snapshot.sources.compactMap(\.lastSuccessAt) + snapshot.accounts.map(\.readAt)
        return dates.max()
    }
}

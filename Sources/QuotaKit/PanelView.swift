import SwiftUI

struct PanelView: View {
    static let width: CGFloat = 372
    private static let chromeHeight: CGFloat = 86

    private let store: QuotaStore?
    private let staticSnapshot: Snapshot
    private let staticRefreshing: Set<Source>
    let maxHeight: CGFloat
    private let fixedNow: Date?
    private let onRefresh: (Source) -> Void
    private let onOpenSettings: () -> Void
    private let onHeightChange: (CGFloat) -> Void

    @State private var listHeight: CGFloat = 0
    @State private var isHoveringSettings = false

    init(
        store: QuotaStore,
        maxHeight: CGFloat,
        onOpenSettings: @escaping () -> Void,
        onHeightChange: @escaping (CGFloat) -> Void = { _ in }
    ) {
        self.store = store
        self.staticSnapshot = .empty
        self.staticRefreshing = []
        self.maxHeight = maxHeight
        self.fixedNow = nil
        self.onRefresh = { store.refresh($0) }
        self.onOpenSettings = onOpenSettings
        self.onHeightChange = onHeightChange
    }

    init(
        snapshot: Snapshot,
        refreshing: Set<Source>,
        maxHeight: CGFloat,
        fixedNow: Date? = nil,
        onRefresh: @escaping (Source) -> Void,
        onOpenSettings: @escaping () -> Void,
        onHeightChange: @escaping (CGFloat) -> Void = { _ in }
    ) {
        self.store = nil
        self.staticSnapshot = snapshot
        self.staticRefreshing = refreshing
        self.maxHeight = maxHeight
        self.fixedNow = fixedNow
        self.onRefresh = onRefresh
        self.onOpenSettings = onOpenSettings
        self.onHeightChange = onHeightChange
    }

    private var currentSnapshot: Snapshot { store?.snapshot ?? staticSnapshot }
    private var currentRefreshing: Set<Source> { store?.refreshing ?? staticRefreshing }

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
        return VStack(spacing: 0) {
            header(snapshot: snap, now: now)
            cardList(snapshot: snap, refreshing: active, now: now)
            footer
        }
    }

    private func header(snapshot: Snapshot, now: Date) -> some View {
        let lowCount = lowCurrentAccountCount(in: snapshot, now: now)
        return HStack {
            Text(Strings.quotaTitle)
                .font(.poppins(14, .semibold))
                .foregroundStyle(Theme.ink)
            Spacer()
            if lowCount > 0 {
                Text(Strings.accountsLow(lowCount))
                    .font(.poppins(11, .medium))
                    .foregroundStyle(Theme.critical)
            } else if let latest = latestUpdate(in: snapshot) {
                Text(Strings.updatedAgo(latest, now: now))
                    .font(.poppins(11))
                    .foregroundStyle(Theme.muted)
            }
        }
        .padding(.top, 12)
        .padding(.horizontal, 16)
        .padding(.bottom, 10)
    }

    @ViewBuilder
    private func cardList(snapshot: Snapshot, refreshing: Set<Source>, now: Date) -> some View {
        let cards = VStack(spacing: 8) {
            ForEach(Source.allCases, id: \.self) { source in
                SourceCard(
                    source: source,
                    accounts: snapshot.accounts.filter { $0.source == source },
                    status: snapshot.sources.first { $0.source == source },
                    isRefreshing: refreshing.contains(source),
                    now: now,
                    onRefresh: { onRefresh(source) }
                )
            }
        }
        .padding(.horizontal, 12)

        if fixedNow != nil {
            cards
        } else {
            ScrollView {
                cards.onGeometryChange(for: CGFloat.self, of: \.size.height) { listHeight = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollIndicators(.never)
            .frame(height: min(listHeight, max(120, maxHeight - Self.chromeHeight)))
        }
    }

    private var footer: some View {
        HStack {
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
            .onHover { isHoveringSettings = $0 }
        }
        .padding(.top, 8)
        .padding(.horizontal, 10)
        .padding(.bottom, 10)
    }

    private func lowCurrentAccountCount(in snapshot: Snapshot, now: Date) -> Int {
        snapshot.accounts.filter { account in
            guard account.isCurrent else { return false }
            return account.windows.contains { WindowDisplay($0, now: now).level == .critical }
        }.count
    }

    private func latestUpdate(in snapshot: Snapshot) -> Date? {
        let dates = snapshot.sources.compactMap(\.lastSuccessAt) + snapshot.accounts.map(\.readAt)
        return dates.max()
    }
}

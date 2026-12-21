import SwiftUI

struct SourceCard: View {
    let source: Source
    let accounts: [Account]
    let status: SourceStatus?
    let isRefreshing: Bool
    let now: Date
    var showsOtherModels = false
    var onToggleOtherModels: () -> Void = {}
    let onRefresh: () -> Void

    @State private var isHoveringAge = false

    private var orderedAccounts: [Account] {
        Self.sortedAccounts(accounts)
    }

    nonisolated static func sortedAccounts(_ accounts: [Account]) -> [Account] {
        accounts.sorted { lhs, rhs in
            if lhs.isCurrent != rhs.isCurrent { return lhs.isCurrent }
            let lhsKey = lhs.label.flatMap { $0.isEmpty ? nil : $0 } ?? lhs.id
            let rhsKey = rhs.label.flatMap { $0.isEmpty ? nil : $0 } ?? rhs.id
            let cmp = lhsKey.localizedCaseInsensitiveCompare(rhsKey)
            if cmp != .orderedSame { return cmp == .orderedAscending }
            return lhs.id < rhs.id
        }
    }

    nonisolated static func accountHeaderSuffix(for account: Account, now: Date) -> String? {
        var parts: [String] = []
        if !account.windows.isEmpty, now.timeIntervalSince(account.readAt) >= 3_600 {
            parts.append(Strings.relativeAge(account.readAt, now: now))
        }
        if let error = account.lastError {
            parts.append(error == .signedOut ? Strings.signedOutShort : Strings.couldNotRefresh)
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            if let notice = noticeText {
                Text(notice)
                    .font(.poppins(11.5))
                    .foregroundStyle(Theme.muted)
                    .padding(.top, 8)
            }
            ForEach(Array(orderedAccounts.enumerated()), id: \.element.id) { index, account in
                if index > 0 {
                    Rectangle()
                        .fill(Theme.line)
                        .frame(height: 1)
                        .padding(.top, 11)
                }
                accountSection(account, showLabel: orderedAccounts.count > 1)
            }
        }
        .padding(.top, 11)
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
        .background(Theme.card, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.line, lineWidth: 1))
    }

    private var header: some View {
        HStack(spacing: 8) {
            SourceIcon(source: source)
            Text(Strings.sourceName(source))
                .font(.poppins(13.5, .semibold))
                .foregroundStyle(Theme.ink)
                .frame(height: 18)
            Spacer(minLength: 4)
            refreshControl
        }
    }

    private var refreshControl: some View {
        Button(action: onRefresh) {
            HStack(spacing: 4) {
                if isRefreshing {
                    ProgressView()
                        .controlSize(.small)
                        .scaleEffect(0.55)
                        .frame(width: 12, height: 12)
                } else if let text = ageText {
                    Text(text)
                        .font(.poppins(11))
                        .foregroundStyle(isHoveringAge ? Theme.ink : Theme.muted)
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help(Strings.refreshHelp)
        .accessibilityLabel(Strings.refreshSource(source))
        .onHover { isHoveringAge = $0 }
    }

    private var noticeText: String? {
        if status?.lastError == .notInstalled {
            return Strings.notInstalled(source)
        }
        if status?.lastError == .signedOut {
            return Strings.signedOut(source)
        }
        if accounts.isEmpty {
            return Strings.noDataYet
        }
        return nil
    }

    private var ageText: String? {
        let accountDate = orderedAccounts.map(\.readAt).max()
        let timestamp: Date? = switch (accountDate, status?.lastSuccessAt) {
        case let (a?, b?): max(a, b)
        case let (a?, nil): a
        case let (nil, b?): b
        case (nil, nil): nil
        }
        guard let timestamp else { return nil }
        let age = Strings.relativeAge(timestamp, now: now)
        if let error = status?.lastError, error != .notInstalled, error != .signedOut {
            return "\(age) · \(Strings.couldNotRefresh)"
        }
        return age
    }

    @ViewBuilder
    private func accountSection(_ account: Account, showLabel: Bool) -> some View {
        if showLabel {
            accountHeaderView(account)
                .padding(.top, 9)
        }
        if account.windows.isEmpty {
            Text(Strings.noDataYet)
                .font(.poppins(11.5))
                .foregroundStyle(Theme.muted)
                .padding(.top, showLabel ? 4 : 8)
        } else {
            let primary = primaryWindows(for: account)
            ForEach(Array(primary.enumerated()), id: \.offset) { index, window in
                QuotaRow(window: window, now: now)
                    .padding(.top, index == 0 && showLabel ? 4 : 8)
            }
            ForEach(secondaryGroups(for: account), id: \.title) { group in
                groupTitle(group)
                    .padding(.top, 9)
                if !group.isFoldable || showsOtherModels {
                    ForEach(Array(group.windows.enumerated()), id: \.offset) { index, window in
                        QuotaRow(window: window, now: now)
                            .padding(.top, index == 0 ? 3 : 8)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func groupTitle(_ group: WindowGroup) -> some View {
        let title = Text(group.title)
            .font(.poppins(10.5))
            .foregroundStyle(Theme.muted)
        if group.isFoldable {
            Button(action: onToggleOtherModels) {
                HStack(spacing: 4) {
                    title
                    Image(systemName: "chevron.right")
                        .font(.system(size: 7, weight: .semibold))
                        .foregroundStyle(Theme.muted)
                        .rotationEffect(.degrees(showsOtherModels ? 90 : 0))
                    Spacer(minLength: 0)
                }
                .frame(height: 14)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(group.title)
            .accessibilityValue(showsOtherModels ? Strings.unfolded : Strings.folded)
        } else {
            title.frame(height: 14, alignment: .leading)
        }
    }

    private func accountHeaderView(_ account: Account) -> some View {
        let name = account.label.flatMap { $0.isEmpty ? nil : $0 } ?? Strings.currentAccount
        let suffix = Self.accountHeaderSuffix(for: account, now: now)
        return HStack(spacing: 0) {
            Text(name)
                .lineLimit(1)
                .truncationMode(.middle)
            if let suffix {
                Text(" · \(suffix)")
                    .lineLimit(1)
                    .layoutPriority(1)
            }
            Spacer(minLength: 0)
        }
        .font(.poppins(11))
        .foregroundStyle(Theme.muted)
        .frame(height: 14, alignment: .leading)
    }

    private func primaryWindows(for account: Account) -> [Window] {
        let primaryGroup: String? = source == .gemini ? "gemini" : nil
        return account.windows
            .filter { $0.group == primaryGroup || (source == .gemini && $0.group == nil) }
            .sorted { kindOrder($0.kind) < kindOrder($1.kind) }
    }

    private func secondaryGroups(for account: Account) -> [WindowGroup] {
        let order = source == .gemini ? [Window.otherModelsGroup] : ["opus", "sonnet"]
        return order.compactMap { key in
            guard let title = Strings.groupName(key) else { return nil }
            let windows = account.windows
                .filter { $0.group == key }
                .sorted { kindOrder($0.kind) < kindOrder($1.kind) }
            guard windows.contains(where: { $0.usedPercent > 0 }) else { return nil }
            return WindowGroup(title: title, windows: windows, isFoldable: key == Window.otherModelsGroup)
        }
    }

    private func kindOrder(_ kind: WindowKind) -> Int {
        switch kind {
        case .fiveHour: 0
        case .weekly: 1
        case .monthly: 2
        }
    }
}

private struct WindowGroup {
    let title: String
    let windows: [Window]
    let isFoldable: Bool
}

import SwiftUI

struct SourceCard: View {
    let source: Source
    let accounts: [Account]
    let status: SourceStatus?
    let isRefreshing: Bool
    let now: Date
    let onRefresh: () -> Void

    @State private var isHoveringAge = false

    private var orderedAccounts: [Account] {
        accounts.sorted { lhs, rhs in
            if lhs.isCurrent != rhs.isCurrent { return lhs.isCurrent }
            return lhs.readAt > rhs.readAt
        }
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
        let accountDate = orderedAccounts.first?.readAt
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
            Text(accountHeader(account))
                .font(.poppins(11))
                .foregroundStyle(Theme.muted)
                .frame(height: 14, alignment: .leading)
                .padding(.top, 9)
        }
        let primary = primaryWindows(for: account)
        ForEach(Array(primary.enumerated()), id: \.offset) { index, window in
            QuotaRow(window: window, now: now)
                .padding(.top, index == 0 && showLabel ? 4 : 8)
        }
        ForEach(secondaryGroups(for: account), id: \.title) { group in
            Text(group.title)
                .font(.poppins(10.5))
                .foregroundStyle(Theme.muted)
                .frame(height: 14, alignment: .leading)
                .padding(.top, 9)
            ForEach(Array(group.windows.enumerated()), id: \.offset) { index, window in
                QuotaRow(window: window, now: now)
                    .padding(.top, index == 0 ? 3 : 8)
            }
        }
    }

    private func accountHeader(_ account: Account) -> String {
        let name = account.label.flatMap { $0.isEmpty ? nil : $0 } ?? Strings.currentAccount
        if account.isCurrent {
            return name
        }
        return "\(name) · \(Strings.relativeAge(account.readAt, now: now))"
    }

    private func primaryWindows(for account: Account) -> [Window] {
        let primaryGroup: String? = source == .gemini ? "gemini" : nil
        return account.windows
            .filter { $0.group == primaryGroup || (source == .gemini && $0.group == nil) }
            .sorted { kindOrder($0.kind) < kindOrder($1.kind) }
    }

    private func secondaryGroups(for account: Account) -> [WindowGroup] {
        let order = source == .gemini ? ["thirdParty"] : ["opus", "sonnet"]
        return order.compactMap { key in
            guard let title = Strings.groupName(key) else { return nil }
            let windows = account.windows
                .filter { $0.group == key }
                .sorted { kindOrder($0.kind) < kindOrder($1.kind) }
            guard windows.contains(where: { $0.usedPercent > 0 }) else { return nil }
            return WindowGroup(title: title, windows: windows)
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
}

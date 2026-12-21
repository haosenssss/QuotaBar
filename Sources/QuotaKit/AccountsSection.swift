import SwiftUI

struct AccountsSection: View {
    let store: QuotaStore
    @Bindable var addFlow: AddAccountFlow
    var initialKeyInput = ""

    @State private var pendingRemoval: Account?

    private var groupedAccounts: [(source: Source, accounts: [Account])] {
        Source.allCases.compactMap { source in
            let list = SourceCard.sortedAccounts(store.snapshot.accounts.filter { $0.source == source })
            return list.isEmpty ? nil : (source, list)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(Strings.accounts)
                .font(.poppins(12.5, .medium))
                .foregroundStyle(Theme.ink)
                .padding(.top, 12)
                .padding(.bottom, 6)

            ForEach(Array(groupedAccounts.enumerated()), id: \.element.source) { index, group in
                sourceGroup(group.source, accounts: group.accounts)
                    .padding(.top, index == 0 ? 2 : 10)
            }

            if let removeError = store.removeAccountMessage {
                statusLine(removeError, isError: true)
            }
            if let copyError = store.copyKeyError {
                statusLine(copyError, isError: true)
            } else if store.hasCopiedKey {
                statusLine(Strings.copiedNotice, isError: false)
            }

            AddAccountView(store: store, flow: addFlow, initialKeyInput: initialKeyInput)
                .padding(.top, groupedAccounts.isEmpty ? 4 : 10)
                .padding(.bottom, 12)
        }
        .padding(.horizontal, 16)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Theme.line).frame(height: 1)
        }
        .confirmationDialog(
            pendingRemovalTitle,
            isPresented: Binding(
                get: { pendingRemoval != nil },
                set: { if !$0 { pendingRemoval = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(Strings.remove, role: .destructive) {
                if let account = pendingRemoval {
                    pendingRemoval = nil
                    store.removeAccount(id: account.id)
                }
            }
            Button(Strings.cancel, role: .cancel) {
                pendingRemoval = nil
            }
        } message: {
            Text(pendingRemovalMessage)
        }
    }

    private var pendingRemovalTitle: String {
        let address = pendingRemoval.map(displayName) ?? Strings.currentAccount
        return Strings.removeAccountTitle(address)
    }

    private var pendingRemovalMessage: String {
        if pendingRemoval?.source.isKeySource == true {
            return Strings.removeKeyMessage
        }
        return Strings.removeAccountMessage
    }

    private func displayName(_ account: Account) -> String {
        account.label.flatMap { $0.isEmpty ? nil : $0 } ?? Strings.currentAccount
    }

    private func sourceGroup(_ source: Source, accounts: [Account]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                SourceIcon(source: source)
                Text(Strings.sourceName(source))
                    .font(.poppins(11.5, .semibold))
                    .foregroundStyle(Theme.muted)
            }
            .padding(.bottom, 2)

            ForEach(accounts) { account in
                accountRow(account)
            }
        }
    }

    private func accountRow(_ account: Account) -> some View {
        let address = displayName(account)
        let isRemoving = store.removingAccountIDs.contains(account.id)
        return HStack(spacing: 12) {
            Text(address)
                .font(.poppins(12))
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            accountControls(account, address: address, isRemoving: isRemoving)
        }
        .padding(.vertical, 3)
        .frame(minHeight: 28)
    }

    @MainActor
    static func startSignIn(for source: Source, flow: AddAccountFlow, store: QuotaStore) {
        // Shows the progress, the cancel button and any error of the sign-in.
        flow.select(source)
        store.addAccount(source)
    }

    @ViewBuilder
    private func accountControls(_ account: Account, address: String, isRemoving: Bool) -> some View {
        if account.source.isKeySource {
            let isCopied = store.copiedAccountID == account.id
            HStack(spacing: 6) {
                SettingsActionButton(
                    title: isCopied ? Strings.copied : Strings.copy,
                    accessibilityLabel: Strings.copyAccount(address),
                    disabled: isRemoving
                ) {
                    Task { await store.copyKey(id: account.id) }
                }
                SettingsActionButton(
                    title: Strings.remove,
                    accessibilityLabel: Strings.removeAccount(address),
                    disabled: isRemoving
                ) {
                    pendingRemoval = account
                }
            }
        } else if account.isManaged {
            HStack(spacing: 6) {
                if account.lastError == .signedOut {
                    signInButton(account, address: address, isRemoving: isRemoving)
                }
                SettingsActionButton(
                    title: Strings.remove,
                    accessibilityLabel: Strings.removeAccount(address),
                    disabled: isRemoving
                ) {
                    pendingRemoval = account
                }
            }
        } else if account.isCurrent {
            Text(Strings.signedInWithCLI(account.source))
                .font(.poppins(11.5))
                .foregroundStyle(Theme.muted)
                .fixedSize()
        } else {
            HStack(spacing: 6) {
                signInButton(account, address: address, isRemoving: isRemoving)
                SettingsActionButton(
                    title: Strings.remove,
                    accessibilityLabel: Strings.removeAccount(address),
                    disabled: isRemoving
                ) {
                    store.removeAccount(id: account.id)
                }
            }
        }
    }

    private func signInButton(_ account: Account, address: String, isRemoving: Bool) -> some View {
        SettingsActionButton(
            title: Strings.signIn,
            accessibilityLabel: Strings.signInAccount(address),
            disabled: store.isAddingAccount || isRemoving
        ) {
            Self.startSignIn(for: account.source, flow: addFlow, store: store)
        }
    }

    private func statusLine(_ text: String, isError: Bool) -> some View {
        Text(text)
            .font(.poppins(11))
            .foregroundStyle(isError ? Theme.lowText : Theme.muted)
            .padding(.top, 6)
            .fixedSize(horizontal: false, vertical: true)
    }
}

struct SettingsActionButton: View {
    let title: String
    let accessibilityLabel: String
    var disabled = false
    let action: () -> Void

    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.poppins(11.5))
                .foregroundStyle(disabled ? Theme.muted : Theme.ink)
                .padding(.horizontal, 10)
                .padding(.vertical, 3)
                .background(isHovered && !disabled ? Theme.track : .clear, in: .rect(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.line))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .accessibilityLabel(accessibilityLabel)
        .onHover { isHovered = $0 }
    }
}

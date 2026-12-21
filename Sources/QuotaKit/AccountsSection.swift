import SwiftUI

struct AccountsSection: View {
    let store: QuotaStore

    @State private var pendingRemoval: Account?
    @State private var hoveredButtonID: String?

    private var geminiAccounts: [Account] {
        SourceCard.sortedAccounts(store.snapshot.accounts.filter { $0.source == .gemini })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(Strings.geminiAccounts)
                .font(.poppins(12.5, .medium))
                .foregroundStyle(Theme.ink)
                .padding(.top, 12)
                .padding(.bottom, 6)

            ForEach(geminiAccounts) { account in
                accountRow(account)
            }

            addAccountRow
                .padding(.top, geminiAccounts.isEmpty ? 4 : 8)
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
            Text(Strings.removeAccountMessage)
        }
    }

    private var pendingRemovalTitle: String {
        let address = pendingRemoval.map(displayName) ?? Strings.currentAccount
        return Strings.removeAccountTitle(address)
    }

    private func displayName(_ account: Account) -> String {
        account.label.flatMap { $0.isEmpty ? nil : $0 } ?? Strings.currentAccount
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
        .padding(.vertical, 4)
        .frame(minHeight: 32)
    }

    @ViewBuilder
    private func accountControls(_ account: Account, address: String, isRemoving: Bool) -> some View {
        if account.isManaged {
            actionButton(
                id: "remove-\(account.id)",
                title: Strings.remove,
                accessibilityLabel: Strings.removeAccount(address),
                disabled: isRemoving
            ) {
                pendingRemoval = account
            }
        } else if account.isCurrent {
            Text(Strings.signedInWithAgy)
                .font(.poppins(11.5))
                .foregroundStyle(Theme.muted)
                .fixedSize()
        } else {
            HStack(spacing: 6) {
                actionButton(
                    id: "signin-\(account.id)",
                    title: Strings.signIn,
                    accessibilityLabel: Strings.signInAccount(address),
                    disabled: store.isAddingAccount || isRemoving
                ) {
                    store.addAccount(.gemini)
                }
                actionButton(
                    id: "remove-\(account.id)",
                    title: Strings.remove,
                    accessibilityLabel: Strings.removeAccount(address),
                    disabled: isRemoving
                ) {
                    store.removeAccount(id: account.id)
                }
            }
        }
    }

    private var addAccountRow: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                if store.isAddingAccount {
                    actionButton(
                        id: "cancel-add",
                        title: Strings.cancel,
                        accessibilityLabel: Strings.cancelSignInAccessibility,
                        disabled: false
                    ) {
                        store.cancelAddAccount()
                    }
                    HStack(spacing: 6) {
                        ProgressView()
                            .controlSize(.small)
                            .scaleEffect(0.65)
                            .frame(width: 12, height: 12)
                        Text(Strings.finishSigningIn)
                            .font(.poppins(11.5))
                            .foregroundStyle(Theme.muted)
                    }
                } else {
                    actionButton(
                        id: "add-account",
                        title: Strings.addAccount,
                        accessibilityLabel: Strings.addAccountAccessibility,
                        disabled: false
                    ) {
                        store.addAccount(.gemini)
                    }
                }
                Spacer(minLength: 0)
            }

            if let message = store.addAccountMessage {
                Text(message)
                    .font(.poppins(11))
                    .foregroundStyle(Theme.lowText)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Text(Strings.addAccountHint)
                .font(.poppins(11))
                .foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func actionButton(
        id: String,
        title: String,
        accessibilityLabel: String,
        disabled: Bool,
        action: @escaping () -> Void
    ) -> some View {
        let isHovered = hoveredButtonID == id && !disabled
        return Button(action: action) {
            Text(title)
                .font(.poppins(11.5))
                .foregroundStyle(disabled ? Theme.muted : Theme.ink)
                .padding(.horizontal, 10)
                .padding(.vertical, 3)
                .background(isHovered ? Theme.track : .clear, in: .rect(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.line))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .accessibilityLabel(accessibilityLabel)
        .onHover { hovering in
            hoveredButtonID = hovering ? id : (hoveredButtonID == id ? nil : hoveredButtonID)
        }
    }
}

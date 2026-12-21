import AppKit
import Observation
import SwiftUI

@MainActor @Observable
final class AddAccountFlow {
    var isExpanded: Bool
    var selectedSource: Source?

    init(isExpanded: Bool = false, selectedSource: Source? = nil) {
        self.isExpanded = isExpanded
        self.selectedSource = selectedSource
    }

    func openSourceList() {
        isExpanded = true
        selectedSource = nil
    }

    func select(_ source: Source) {
        isExpanded = true
        selectedSource = source
    }

    func collapse() {
        isExpanded = false
        selectedSource = nil
    }
}

struct AddAccountView: View {
    let store: QuotaStore
    @Bindable var flow: AddAccountFlow

    @State private var keyInput: String
    @State private var hoveredID: String?
    @FocusState private var isKeyFieldFocused: Bool

    init(store: QuotaStore, flow: AddAccountFlow, initialKeyInput: String = "") {
        self.store = store
        self.flow = flow
        _keyInput = State(initialValue: initialKeyInput)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !flow.isExpanded {
                actionButton(
                    id: "add-account",
                    title: Strings.addAccount,
                    accessibilityLabel: Strings.addAccountAccessibility,
                    disabled: false
                ) {
                    store.clearAddAccountMessage()
                    flow.openSourceList()
                }
            } else if let source = flow.selectedSource {
                if !source.isKeySource {
                    signInDetailView(for: source)
                } else {
                    keyDetailView(for: source)
                }
            } else {
                sourceListView
            }
        }
        .onChange(of: flow.selectedSource) { _, _ in
            keyInput = ""
        }
        .onChange(of: store.isAddingAccount) { wasAdding, isAdding in
            if wasAdding, !isAdding,
               let source = flow.selectedSource, !source.isKeySource,
               store.addAccountMessage == nil {
                flow.collapse()
            }
        }
        .onDisappear {
            keyInput = ""
        }
    }

    private var sourceListView: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(SourceInfo.addableSources.enumerated()), id: \.element) { index, source in
                    if index > 0 {
                        Rectangle().fill(Theme.line).frame(height: 1)
                    }
                    sourceRow(source)
                }
            }
            .background(Theme.card, in: .rect(cornerRadius: 10))
            .clipShape(.rect(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.line))
            actionButton(
                id: "cancel-source-list",
                title: Strings.cancel,
                accessibilityLabel: Strings.cancel,
                disabled: false
            ) {
                store.clearAddAccountMessage()
                flow.collapse()
            }
        }
    }

    private func sourceRow(_ source: Source) -> some View {
        let id = "source-\(source.rawValue)"
        let hovered = hoveredID == id
        return Button {
            store.clearAddAccountMessage()
            flow.select(source)
        } label: {
            HStack(spacing: 8) {
                SourceIcon(source: source)
                Text(Strings.sourceName(source))
                    .font(.poppins(12, .medium))
                    .foregroundStyle(Theme.ink)
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(Theme.muted)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(hovered ? Theme.track : .clear)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { hovering in
            hoveredID = hovering ? id : (hoveredID == id ? nil : hoveredID)
        }
    }

    private func signInDetailView(for source: Source) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            detailHeader(for: source, trailing: { EmptyView() })
            Text(Strings.signInHint(source))
                .font(.poppins(11))
                .foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
            signInControls(for: source)
            errorMessageView
        }
        .padding(12)
        .background(Theme.card, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.line))
    }

    private func signInControls(for source: Source) -> some View {
        HStack(spacing: 8) {
            if store.isAddingAccount {
                actionButton(
                    id: "cancel-signin-\(source.rawValue)",
                    title: Strings.cancel,
                    accessibilityLabel: Strings.cancelSignInAccessibility,
                    disabled: false
                ) {
                    store.cancelAddAccount()
                }
                ProgressView()
                    .controlSize(.small)
                    .scaleEffect(0.65)
                    .frame(width: 12, height: 12)
                Text(Strings.finishSigningIn)
                    .font(.poppins(11.5))
                    .foregroundStyle(Theme.muted)
            } else {
                let buttonTitle = Strings.signInButton(source)
                actionButton(
                    id: "signin-\(source.rawValue)",
                    title: buttonTitle,
                    accessibilityLabel: buttonTitle,
                    disabled: false
                ) {
                    store.addAccount(source)
                }
                actionButton(
                    id: "cancel-detail-\(source.rawValue)",
                    title: Strings.cancel,
                    accessibilityLabel: Strings.cancel,
                    disabled: false
                ) {
                    store.clearAddAccountMessage()
                    flow.collapse()
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func keyDetailView(for source: Source) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            detailHeader(for: source) {
                if let url = source.keyPageURL {
                    Button {
                        NSWorkspace.shared.open(url)
                    } label: {
                        Text(Strings.getAKey)
                            .font(.poppins(11))
                            .foregroundStyle(Theme.lowText)
                    }
                    .buttonStyle(.plain)
                }
            }
            if let hint = source.keyHint {
                Text(hint)
                    .font(.poppins(11))
                    .foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            SecureField(Strings.pasteYourKey(source), text: $keyInput)
                .textFieldStyle(.plain)
                .font(.poppins(12))
                .foregroundStyle(Theme.ink)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(Theme.bg, in: .rect(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.line))
                .disabled(store.isAddingAccount)
                .focused($isKeyFieldFocused)
                .onAppear { isKeyFieldFocused = true }
                .onSubmit { submitKey(for: source) }
            keyControls(for: source)
            errorMessageView
        }
        .padding(12)
        .background(Theme.card, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.line))
    }

    private func keyControls(for source: Source) -> some View {
        let canSubmit = !keyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !store.isAddingAccount
        return HStack(spacing: 8) {
            actionButton(
                id: "submit-key",
                title: Strings.add,
                accessibilityLabel: Strings.add,
                disabled: !canSubmit
            ) {
                submitKey(for: source)
            }
            actionButton(
                id: "cancel-key",
                title: Strings.cancel,
                accessibilityLabel: Strings.cancel,
                disabled: false
            ) {
                keyInput = ""
                if store.isAddingAccount { store.cancelAddAccount() }
                store.clearAddAccountMessage()
                flow.collapse()
            }
            if store.isAddingAccount {
                ProgressView()
                    .controlSize(.small)
                    .scaleEffect(0.65)
                    .frame(width: 12, height: 12)
            }
            Spacer(minLength: 0)
        }
    }

    private func submitKey(for source: Source) {
        let candidate = keyInput
        guard !candidate.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !store.isAddingAccount else {
            return
        }
        Task {
            if await store.addKeyAccount(source, rawKey: candidate) {
                keyInput = ""
                flow.collapse()
            }
        }
    }

    private func detailHeader<Trailing: View>(
        for source: Source,
        @ViewBuilder trailing: () -> Trailing
    ) -> some View {
        HStack(spacing: 8) {
            SourceIcon(source: source)
            Text(Strings.sourceName(source))
                .font(.poppins(12.5, .semibold))
                .foregroundStyle(Theme.ink)
            Spacer(minLength: 8)
            trailing()
        }
    }

    @ViewBuilder
    private var errorMessageView: some View {
        if let message = store.addAccountMessage {
            Text(message)
                .font(.poppins(11))
                .foregroundStyle(Theme.lowText)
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
        let isHovered = hoveredID == id && !disabled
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
            hoveredID = hovering ? id : (hoveredID == id ? nil : hoveredID)
        }
    }
}

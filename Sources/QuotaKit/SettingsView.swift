import AppKit
import ServiceManagement
import SwiftUI

struct SettingsView: View {
    @Bindable var preferences: Preferences
    let store: QuotaStore

    @State private var opensAtLogin = SMAppService.mainApp.status == .enabled
    @State private var loginItemFailed = false
    @State private var isHoveringQuit = false

    var body: some View {
        VStack(spacing: 0) {
            row(Strings.backgroundRefresh) {
                refreshModePicker
            }
            row(Strings.openAtLogin, help: loginItemFailed ? Strings.loginItemFailed : nil) {
                Toggle(Strings.openAtLogin, isOn: Binding(
                    get: { opensAtLogin },
                    set: { setOpensAtLogin($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .accessibilityLabel(Strings.openAtLogin)
            }
            AccountsSection(store: store)
            footer
        }
        .frame(width: 480)
        .fixedSize(horizontal: false, vertical: true)
        .background(Theme.bg)
    }

    private var refreshModePicker: some View {
        HStack(spacing: 2) {
            modeButton(.automatic, title: Strings.automatic)
            modeButton(.whenOpened, title: Strings.onlyWhenPanelOpens)
        }
        .padding(2)
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.line))
    }

    private func modeButton(_ mode: RefreshMode, title: String) -> some View {
        let isSelected = preferences.refreshMode == mode
        return Button {
            preferences.refreshMode = mode
            store.refreshMode = mode
        } label: {
            Text(title)
                .font(.poppins(11.5))
                .foregroundStyle(isSelected ? Theme.bg : Theme.ink)
                .padding(.horizontal, 10)
                .padding(.vertical, 3)
                .background(isSelected ? Theme.ink : .clear, in: .rect(cornerRadius: 5))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(Strings.backgroundRefresh), \(title)")
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private var footer: some View {
        HStack {
            Spacer()
            Button {
                NSApplication.shared.terminate(nil)
            } label: {
                Text(Strings.quit)
                    .font(.poppins(12.5))
                    .foregroundStyle(Theme.ink)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(isHoveringQuit ? Theme.track : .clear, in: .rect(cornerRadius: 6))
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Strings.quit)
            .onHover { isHoveringQuit = $0 }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 8)
    }

    private func row(_ title: String, help: String? = nil, @ViewBuilder control: () -> some View) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 16) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.poppins(12.5))
                        .foregroundStyle(Theme.ink)
                    if let help {
                        Text(help)
                            .font(.poppins(11))
                            .foregroundStyle(Theme.muted)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: 12)
                control()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(minHeight: 50)
            Rectangle().fill(Theme.line).frame(height: 1)
        }
    }

    private func setOpensAtLogin(_ isOn: Bool) {
        do {
            if isOn {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            loginItemFailed = false
        } catch {
            NSLog("Login item change failed: \(error)")
            loginItemFailed = true
        }
        opensAtLogin = SMAppService.mainApp.status == .enabled
    }
}

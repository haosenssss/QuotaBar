import SwiftUI

public enum PanelTab: String, Equatable, Sendable {
    case quota
    case usage
}

struct TabHeader: View {
    let selectedTab: PanelTab
    let noteText: String?
    let isCriticalNote: Bool
    let onSelect: (PanelTab) -> Void

    var body: some View {
        HStack(alignment: .center) {
            HStack(spacing: 16) {
                tabButton(Strings.quotaTitle, tab: .quota)
                tabButton(Strings.usageTitle, tab: .usage)
            }
            Spacer(minLength: 8)
            if let noteText {
                Text(noteText)
                    .font(.poppins(11, isCriticalNote ? .medium : .regular))
                    .foregroundStyle(isCriticalNote ? Theme.critical : Theme.muted)
                    .lineLimit(1)
            }
        }
        .padding(.top, 12)
        .padding(.horizontal, 16)
        .padding(.bottom, 10)
    }

    private func tabButton(_ title: String, tab: PanelTab) -> some View {
        let isSelected = selectedTab == tab
        return Button {
            if !isSelected {
                onSelect(tab)
            }
        } label: {
            Text(title)
                .font(.poppins(14, isSelected ? .semibold : .medium))
                .foregroundStyle(isSelected ? Theme.ink : Theme.muted)
                .padding(.bottom, 2)
                .overlay(alignment: .bottom) {
                    Rectangle()
                        .fill(isSelected ? Theme.low : .clear)
                        .frame(height: 2)
                }
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

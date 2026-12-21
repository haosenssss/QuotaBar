import SwiftUI

struct QuotaRow: View {
    let window: Window
    let now: Date

    var body: some View {
        let display = WindowDisplay(window, now: now)
        let dim = display.isInferred ? 0.45 : 1.0

        HStack(spacing: 0) {
            Text(Strings.windowKind(window.kind))
                .font(.poppins(11.5))
                .foregroundStyle(Theme.ink)
                .frame(width: 56, alignment: .leading)

            progressBar(fraction: display.fraction, color: Theme.quota(display.fraction))
                .opacity(dim)

            percentLabel(display: display)
                .opacity(dim)
                .frame(width: 46, alignment: .trailing)

            Text(display.countdown)
                .font(.poppins(11))
                .monospacedDigit()
                .foregroundStyle(Theme.muted)
                .frame(width: 74, alignment: .trailing)
        }
        .frame(height: 16)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Strings.rowAccessibility(window: window, display: display, now: now))
    }

    private func progressBar(fraction: Double, color: Color) -> some View {
        GeometryReader { proxy in
            let width = max(0, proxy.size.width * fraction)
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: 3)
                    .fill(Theme.track)
                RoundedRectangle(cornerRadius: 3)
                    .fill(color)
                    .frame(width: width)
            }
        }
        .frame(height: 6)
    }

    private func percentLabel(display: WindowDisplay) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 1) {
            Text(display.isInferred ? "≈\(display.remaining)" : "\(display.remaining)")
                .font(.poppins(12.5, .semibold))
                .monospacedDigit()
                .foregroundStyle(Theme.text(display.level))
            Text("%")
                .font(.poppins(9))
                .foregroundStyle(Theme.muted)
        }
    }
}

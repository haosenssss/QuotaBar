import SwiftUI

struct ModelBars: View {
    let models: [UsageSummary.ModelShare]

    private var maxTokens: Int {
        max(1, models.first?.tokens ?? 1)
    }

    var body: some View {
        VStack(spacing: 8) {
            ForEach(models, id: \.name) { model in
                row(model)
            }
        }
        .padding(.top, 11)
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
        .background(Theme.card, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.line, lineWidth: 1))
    }

    private func row(_ model: UsageSummary.ModelShare) -> some View {
        let fraction = max(0.015, Double(model.tokens) / Double(maxTokens))
        return HStack(spacing: 0) {
            Text(model.name)
                .font(.poppins(11.5))
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(width: 122, alignment: .leading)

            bar(fraction: fraction)

            Text(Strings.abbreviateTokens(model.tokens))
                .font(.poppins(11.5, .medium))
                .monospacedDigit()
                .foregroundStyle(Theme.ink)
                .frame(width: 54, alignment: .trailing)

            Text(Strings.sharePercent(model.share))
                .font(.poppins(11))
                .monospacedDigit()
                .foregroundStyle(Theme.muted)
                .frame(width: 38, alignment: .trailing)
        }
        .frame(height: 16)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Strings.modelAccessibility(model))
    }

    private func bar(fraction: Double) -> some View {
        GeometryReader { proxy in
            let width = max(0, proxy.size.width * fraction)
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: 3)
                    .fill(Theme.track)
                RoundedRectangle(cornerRadius: 3)
                    .fill(Theme.heat3)
                    .frame(width: width)
            }
        }
        .frame(height: 6)
    }
}

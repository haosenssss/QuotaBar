import SwiftUI

struct UsageView: View {
    let report: UsageReport?
    let hasFailed: Bool
    let today: Date
    let calendar: Calendar

    var body: some View {
        VStack(spacing: 8) {
            if let report {
                let summary = UsageSummary(report, today: today, calendar: calendar)
                summaryCard(summary)
                Heatmap(
                    cells: summary.cells,
                    longestStreak: summary.longestStreak,
                    calendar: calendar
                )
                if !summary.models.isEmpty {
                    ModelBars(models: summary.models)
                }
            } else {
                waitingCard
            }
        }
        .padding(.horizontal, 12)
    }

    private var waitingCard: some View {
        HStack(spacing: 8) {
            if !hasFailed {
                ProgressView()
                    .controlSize(.small)
                    .scaleEffect(0.7)
            }
            Text(hasFailed ? Strings.couldNotReadLogs : Strings.readingLogs)
                .font(.poppins(11.5))
                .foregroundStyle(Theme.muted)
            Spacer(minLength: 0)
        }
        .padding(.top, 11)
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
        .background(Theme.card, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.line, lineWidth: 1))
    }

    private func summaryCard(_ summary: UsageSummary) -> some View {
        let headline = Strings.headlineTotal(summary.total)
        let subtitle = summary.total == 0 ? Strings.noUsageRecorded : Strings.usageSubtitle

        return VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(headline.value)
                    .font(.lora(38))
                    .tracking(-0.5)
                    .foregroundStyle(Theme.ink)
                Text(headline.unit)
                    .font(.poppins(15, .medium))
                    .foregroundStyle(Theme.ink)
                Spacer(minLength: 0)
            }
            .frame(height: 42, alignment: .bottomLeading)

            Text(subtitle)
                .font(.poppins(11))
                .foregroundStyle(Theme.muted)
                .padding(.top, 2)

            Rectangle()
                .fill(Theme.line)
                .frame(height: 1)
                .padding(.top, 12)

            HStack(spacing: 0) {
                statCell(value: Strings.abbreviateTokens(summary.today), label: Strings.todayLabel)
                statCell(value: Strings.abbreviateTokens(summary.week), label: Strings.sevenDaysLabel)
                statCell(value: Strings.abbreviateTokens(summary.month), label: Strings.thirtyDaysLabel)
                statCell(value: "\(summary.longestStreak)d", label: Strings.longestStreakLabel)
            }
            .padding(.top, 10)
        }
        .padding(.top, 11)
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
        .background(Theme.card, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.line, lineWidth: 1))
    }

    private func statCell(value: String, label: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(value)
                .font(.poppins(14, .semibold))
                .monospacedDigit()
                .foregroundStyle(Theme.ink)
                .frame(height: 18, alignment: .leading)
            Text(label)
                .font(.poppins(10.5))
                .foregroundStyle(Theme.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

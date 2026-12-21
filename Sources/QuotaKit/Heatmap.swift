import SwiftUI

struct Heatmap: View {
    private static let columns = 27
    private static let rows = 7
    private static let cellSize: CGFloat = 10
    private static let pitch: CGFloat = 12
    private static let cornerRadius: CGFloat = 2.5
    private static let labelHeight: CGFloat = 14
    private static let gridWidth: CGFloat = CGFloat(columns - 1) * pitch + cellSize
    private static let gridHeight: CGFloat = CGFloat(rows - 1) * pitch + cellSize

    let cells: [UsageSummary.Cell]
    let longestStreak: Int
    let calendar: Calendar

    @State private var hoveredIndex: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            monthLabels
            grid
            legendOrHover
        }
        .padding(.top, 11)
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
        .background(Theme.card, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.line, lineWidth: 1))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Strings.heatmapAccessibility(
            activeDays: cells.filter { $0.tokens > 0 }.count,
            longestStreak: longestStreak
        ))
    }

    private var monthLabels: some View {
        ZStack(alignment: .topLeading) {
            ForEach(monthLabelPositions(), id: \.column) { item in
                Text(item.label)
                    .font(.poppins(9.5))
                    .foregroundStyle(Theme.muted)
                    .offset(x: CGFloat(item.column) * Self.pitch, y: 0)
            }
        }
        .frame(width: Self.gridWidth, height: Self.labelHeight, alignment: .topLeading)
    }

    private var grid: some View {
        Canvas { context, _ in
            for (index, cell) in cells.enumerated() {
                let col = index / Self.rows
                let row = index % Self.rows
                let rect = CGRect(
                    x: CGFloat(col) * Self.pitch,
                    y: CGFloat(row) * Self.pitch,
                    width: Self.cellSize,
                    height: Self.cellSize
                )
                let path = Path(roundedRect: rect, cornerRadius: Self.cornerRadius)
                context.fill(path, with: .color(Theme.heat(cell.level)))
                if hoveredIndex == index {
                    context.stroke(path, with: .color(Theme.ink.opacity(0.5)), lineWidth: 1)
                }
            }
        }
        .frame(width: Self.gridWidth, height: Self.gridHeight)
        .onContinuousHover { phase in
            switch phase {
            case .active(let location):
                hoveredIndex = cellIndex(at: location)
            case .ended:
                hoveredIndex = nil
            }
        }
    }

    private var legendOrHover: some View {
        HStack(spacing: 3) {
            if let hoveredIndex, hoveredIndex < cells.count {
                Text(Strings.hoverSummary(for: cells[hoveredIndex], calendar: calendar))
                    .font(.poppins(10))
                    .foregroundStyle(Theme.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
            } else {
                Spacer(minLength: 0)
                Text(Strings.lessLabel)
                    .font(.poppins(10))
                    .foregroundStyle(Theme.muted)
                ForEach(0..<5, id: \.self) { level in
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Theme.heat(level))
                        .frame(width: 8, height: 8)
                }
                Text(Strings.moreLabel)
                    .font(.poppins(10))
                    .foregroundStyle(Theme.muted)
            }
        }
        .frame(height: 14)
        .padding(.top, 9)
    }

    private func cellIndex(at point: CGPoint) -> Int? {
        guard point.x >= 0, point.y >= 0 else { return nil }
        let col = Int(point.x / Self.pitch)
        let row = Int(point.y / Self.pitch)
        guard col >= 0, col < Self.columns, row >= 0, row < Self.rows else { return nil }
        let xInCell = point.x - CGFloat(col) * Self.pitch
        let yInCell = point.y - CGFloat(row) * Self.pitch
        guard xInCell <= Self.cellSize, yInCell <= Self.cellSize else { return nil }
        let index = col * Self.rows + row
        return index < cells.count ? index : nil
    }

    private func monthLabelPositions() -> [(column: Int, label: String)] {
        var result: [(column: Int, label: String)] = []
        var lastColumn = -9
        for col in 0..<(Self.columns - 1) {
            let index = col * Self.rows
            guard index < cells.count else { break }
            let date = cells[index].date
            let dayOfMonth = calendar.component(.day, from: date)
            if dayOfMonth <= 7 && col - lastColumn > 2 {
                result.append((col, Strings.shortMonth(date, calendar: calendar)))
                lastColumn = col
            }
        }
        return result
    }
}

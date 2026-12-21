import AppKit

enum StatusIcon {
    static let size = NSSize(width: 18, height: 14)

    static func image(for snapshot: Snapshot, now: Date) -> NSImage {
        let levels = primaryFractions(in: snapshot, now: now)
        let image = NSImage(size: size, flipped: true) { _ in
            drawBar(y: 3, fraction: levels.fiveHour)
            drawBar(y: 8.5, fraction: levels.weekly)
            return true
        }
        image.isTemplate = true
        return image
    }

    static func hasCriticalAccount(in snapshot: Snapshot, now: Date) -> Bool {
        snapshot.accounts.contains { account in
            account.isCurrent && account.windows.contains { WindowDisplay($0, now: now).level == .critical }
        }
    }

    static func accessibilitySummary(for snapshot: Snapshot, now: Date) -> String {
        let lowCount = snapshot.accounts.filter { account in
            account.isCurrent && account.windows.contains { WindowDisplay($0, now: now).level == .critical }
        }.count
        if lowCount > 0 {
            return "\(Strings.appName), \(Strings.accountsLow(lowCount))"
        }
        return Strings.appName
    }

    private static func primaryFractions(in snapshot: Snapshot, now: Date) -> (fiveHour: Double?, weekly: Double?) {
        guard let account = snapshot.accounts
            .filter(\.isCurrent)
            .max(by: { $0.changedAt < $1.changedAt }) else {
            return (nil, nil)
        }
        let primary = account.windows.filter { $0.group == nil || $0.group == "gemini" }
        let fiveHour = primary.first { $0.kind == .fiveHour }.map { WindowDisplay($0, now: now).fraction }
        let weekly = primary.first { $0.kind == .weekly }.map { WindowDisplay($0, now: now).fraction }
        return (fiveHour, weekly)
    }

    private static func drawBar(y: CGFloat, fraction: Double?) {
        let track = NSRect(x: 1, y: y, width: 16, height: 3)
        NSColor.black.withAlphaComponent(0.28).setFill()
        NSBezierPath(roundedRect: track, xRadius: 1.5, yRadius: 1.5).fill()

        guard let fraction, fraction > 0 else { return }
        let width = max(2, track.width * min(fraction, 1))
        let fill = NSRect(x: track.minX, y: track.minY, width: width, height: track.height)
        NSColor.black.setFill()
        NSBezierPath(roundedRect: fill, xRadius: 1.5, yRadius: 1.5).fill()
    }
}

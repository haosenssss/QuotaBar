import Foundation

public enum RefreshMode: String, Codable, Equatable, Sendable {
    case automatic
    case whenOpened
}

public enum Trigger: Equatable, Sendable {
    case background
    case panelOpened
    case manual
}

public enum RefreshPolicy {
    private static let minAttemptGap: TimeInterval = 60
    private static let panelOpenedAge: TimeInterval = 120
    private static let recentOpenWindow: TimeInterval = 3600
    private static let mediumOpenWindow: TimeInterval = 14400
    private static let fastInterval: TimeInterval = 300
    private static let mediumInterval: TimeInterval = 900
    private static let slowInterval: TimeInterval = 1800

    public static func backgroundInterval(lastOpened: Date?, now: Date) -> TimeInterval {
        guard let lastOpened else { return slowInterval }
        let elapsed = now.timeIntervalSince(lastOpened)
        if elapsed < recentOpenWindow {
            return fastInterval
        }
        if elapsed < mediumOpenWindow {
            return mediumInterval
        }
        return slowInterval
    }

    public static func isDue(
        _ trigger: Trigger,
        status: SourceStatus?,
        currentReadAt: Date?,
        lastOpened: Date?,
        mode: RefreshMode,
        now: Date
    ) -> Bool {
        if trigger == .background && mode != .automatic {
            return false
        }
        if trigger == .background && status?.isInstalled == false {
            return false
        }
        if let lastAttempt = status?.lastAttemptAt,
           now.timeIntervalSince(lastAttempt) < minAttemptGap {
            return false
        }
        if trigger == .background, let status, status.failures > 0,
           let lastAttempt = status.lastAttemptAt {
            let exponent = Double(min(status.failures - 1, 10))
            let backoff = min(slowInterval, fastInterval * pow(2.0, exponent))
            if now.timeIntervalSince(lastAttempt) < backoff {
                return false
            }
        }
        return isAgeDue(
            trigger,
            lastSuccessAt: status?.lastSuccessAt,
            currentReadAt: currentReadAt,
            lastOpened: lastOpened,
            now: now
        )
    }

    private static func isAgeDue(
        _ trigger: Trigger,
        lastSuccessAt: Date?,
        currentReadAt: Date?,
        lastOpened: Date?,
        now: Date
    ) -> Bool {
        if trigger == .manual {
            return true
        }
        guard let newest = newestDate(lastSuccessAt, currentReadAt) else {
            return true
        }
        let age = now.timeIntervalSince(newest)
        switch trigger {
        case .background:
            return age >= backgroundInterval(lastOpened: lastOpened, now: now)
        case .panelOpened:
            return age >= panelOpenedAge
        case .manual:
            return true
        }
    }

    private static func newestDate(_ lhs: Date?, _ rhs: Date?) -> Date? {
        switch (lhs, rhs) {
        case let (a?, b?):
            return max(a, b)
        case let (a?, nil):
            return a
        case let (nil, b?):
            return b
        case (nil, nil):
            return nil
        }
    }
}

import Foundation

enum Strings {
    static let appName = "QuotaBar"
    static let quotaTitle = "Quota"
    static let settings = "Settings"
    static let quit = "Quit"
    static let refreshHelp = "Refresh"
    static let currentAccount = "Current account"
    static let noDataYet = "No data yet"
    static let couldNotRefresh = "couldn't refresh"

    static let backgroundRefresh = "Background refresh"
    static let automatic = "Automatic"
    static let onlyWhenPanelOpens = "Only when the panel opens"
    static let severalGeminiAccounts = "Several Gemini accounts"
    static let severalGeminiHelp = "Adds a status line to agy so each account is remembered. Your own status line keeps working."
    static let openAtLogin = "Open at login"
    static let loginItemFailed = "Could not update login item."
    static let hookChanged = "Status line was changed outside QuotaBar."
    static let hookFailed = "Could not update agy settings."

    static func sourceName(_ source: Source) -> String {
        switch source {
        case .claude: "Claude"
        case .gemini: "Gemini"
        }
    }

    static func windowKind(_ kind: WindowKind) -> String {
        switch kind {
        case .fiveHour: "5-hour"
        case .weekly: "Weekly"
        case .monthly: "Monthly"
        }
    }

    static func groupName(_ group: String) -> String? {
        switch group {
        case "thirdParty": "Claude & GPT models"
        case "opus": "Opus only"
        case "sonnet": "Sonnet only"
        default: nil
        }
    }

    static func notInstalled(_ source: Source) -> String {
        switch source {
        case .claude: "Claude Code is not installed"
        case .gemini: "agy is not installed"
        }
    }

    static func signedOut(_ source: Source) -> String {
        switch source {
        case .claude: "Sign in with \"claude\""
        case .gemini: "Sign in with \"agy\""
        }
    }

    static func accountsLow(_ count: Int) -> String {
        count == 1 ? "1 account low" : "\(count) accounts low"
    }

    static func updatedAgo(_ date: Date, now: Date) -> String {
        let age = relativeAge(date, now: now)
        if age == "Just now" {
            return "Updated just now"
        }
        return "Updated \(age)"
    }

    static func relativeAge(_ date: Date, now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        if seconds < 60 { return "Just now" }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m ago" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h ago" }
        let days = hours / 24
        return "\(days)d ago"
    }

    static func rowAccessibility(window: Window, display: WindowDisplay, now: Date) -> String {
        let kind = windowKind(window.kind)
        if display.isInferred {
            return "\(kind), about 100 percent left, reset"
        }
        guard let resetsAt = window.resetsAt else {
            return "\(kind), \(display.remaining) percent left, not started"
        }
        let spoken = spokenDuration(max(0, Int(resetsAt.timeIntervalSince(now))))
        return "\(kind), \(display.remaining) percent left, resets in \(spoken)"
    }

    private static func spokenDuration(_ seconds: Int) -> String {
        if seconds >= 86_400 {
            let days = seconds / 86_400
            let hours = (seconds % 86_400) / 3_600
            let dayPart = plural(days, "day")
            return hours > 0 ? "\(dayPart) \(plural(hours, "hour"))" : dayPart
        }
        let hours = seconds / 3_600
        let minutes = (seconds % 3_600) / 60
        if hours > 0 {
            let hourPart = plural(hours, "hour")
            return minutes > 0 ? "\(hourPart) \(plural(minutes, "minute"))" : hourPart
        }
        if minutes > 0 {
            return plural(minutes, "minute")
        }
        return "less than a minute"
    }

    private static func plural(_ count: Int, _ unit: String) -> String {
        count == 1 ? "1 \(unit)" : "\(count) \(unit)s"
    }
}

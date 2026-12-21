import Foundation

enum Strings {
    static let appName = "QuotaBar"
    static let quotaTitle = "Quota"
    static let usageTitle = "Usage"
    static let settings = "Settings"
    static let quit = "Quit"
    static let refreshHelp = "Refresh"
    static let closeWindow = "Close Window"
    static let cut = "Cut"
    static let copy = "Copy"
    static let copied = "Copied"
    static let copiedNotice = "Copied. The clipboard is cleared in 60 seconds."
    static let paste = "Paste"
    static let selectAll = "Select All"
    static let folded = "Collapsed"
    static let unfolded = "Expanded"
    static let currentAccount = "Current account"
    static let noDataYet = "No data yet"
    static let couldNotRefresh = "couldn't refresh"
    static let signedOutShort = "signed out"
    static let keyNotAcceptedShort = "key not accepted"
    static let addAccountPanelButton = "+ Add account"
    static let addAccountAccessibility = "Add account"

    static let accounts = "Accounts"
    static let addAccount = "Add account"
    static let add = "Add"
    static let signIn = "Sign in"
    static let getAKey = "Get a key"
    static let miniMaxKeyHint = "Use your Token Plan subscription key."
    static let remove = "Remove"
    static let cancel = "Cancel"
    static let back = "Back"
    static let cancelSignInAccessibility = "Cancel sign-in"
    static let finishSigningIn = "Finish signing in in your browser"
    static let accountAlreadyHere = "That account is already here."
    static let keyAlreadyHere = "That key is already here."
    static let keyNotAccepted = "That key was not accepted."
    static let noPlanToShow = "This key has no plan to show."
    static let couldNotAddKey = "Could not add this key."
    static let couldNotRemoveKey = "Could not remove this key."
    static let couldNotReadKeychain = "Could not read the keychain."
    static let signInNotCompleted = "Sign-in was not completed."
    static let couldNotSignIn = "Could not sign in."
    static let removeAccountMessage = "Its sign-in in QuotaBar is deleted. Your other sign-ins and account are not changed."
    static let removeKeyMessage = "The key is deleted from this Mac's keychain."

    static func signedInWithCLI(_ source: Source) -> String {
        switch source {
        case .claude: "Signed in with claude"
        case .codex: "Signed in with codex"
        case .gemini: "Signed in with agy"
        default: ""
        }
    }

    static func signInButton(_ source: Source) -> String {
        switch source {
        case .claude: "Sign in with Claude"
        case .codex: "Sign in with ChatGPT"
        case .gemini: "Sign in with Google"
        default: signIn
        }
    }

    static func signInHint(_ source: Source) -> String {
        switch source {
        case .claude: "Opens Claude sign-in in your browser. Your current sign-in stays as it is."
        case .codex: "Opens ChatGPT sign-in in your browser. Your current sign-in stays as it is."
        case .gemini: "Opens Google sign-in in your browser. Your current sign-in stays as it is."
        default: ""
        }
    }

    static func pasteYourKey(_ source: Source) -> String {
        "Paste your \(sourceName(source)) key"
    }

    static func couldNotReach(_ source: Source) -> String {
        "Could not reach \(sourceName(source)). Check your connection."
    }

    static func removeAccountTitle(_ address: String) -> String {
        "Remove \(address)?"
    }

    static func refreshSource(_ source: Source) -> String {
        "Refresh \(sourceName(source))"
    }

    static func signInAccount(_ address: String) -> String {
        "Sign in to \(address)"
    }

    static func removeAccount(_ address: String) -> String {
        "Remove \(address)"
    }

    static func copyAccount(_ address: String) -> String {
        "Copy \(address)"
    }

    static let readFromThisMac = "Read from this Mac"
    static let readingLogs = "Reading logs on this Mac…"
    static let couldNotReadLogs = "Could not read the logs on this Mac"
    static let noUsageRecorded = "No usage recorded on this Mac yet"
    static let usageSubtitle = "Past 6 months, repeated cache reads not counted"
    static let millionTokens = "million tokens"
    static let tokensUnit = "tokens"
    static let todayLabel = "Today"
    static let sevenDaysLabel = "7 days"
    static let thirtyDaysLabel = "30 days"
    static let longestStreakLabel = "Longest streak"
    static let lessLabel = "Less"
    static let moreLabel = "More"
    static let noUsage = "No usage"

    static let appearance = "Appearance"
    static let backgroundRefresh = "Background refresh"
    static let automatic = "Automatic"
    static let onlyWhenPanelOpens = "Only when the panel opens"
    static let openAtLogin = "Open at login"
    static let loginItemFailed = "Could not update login item."

    static func sourceName(_ source: Source) -> String {
        switch source {
        case .claude: "Claude"
        case .codex: "Codex"
        case .gemini: "Gemini"
        case .kimi: "Kimi Code"
        case .openCodeGo: "OpenCode Go"
        case .glm: "GLM"
        case .miniMax: "MiniMax"
        case .deepSeek: "DeepSeek"
        case .openRouter: "OpenRouter"
        }
    }

    static func appearanceName(_ mode: AppearanceMode) -> String {
        switch mode {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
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
        case .codex: "Codex was not found, or it does not start. Install it again and retry."
        case .gemini: "agy is not installed"
        default: "\(sourceName(source)) is not available"
        }
    }

    static func signedOut(_ source: Source) -> String {
        switch source {
        case .claude: "Sign in with \"claude\""
        case .codex: "Sign in with \"codex\""
        case .gemini: "Sign in with \"agy\""
        default: keyNotAccepted
        }
    }

    static func accountsNotUpdated(_ count: Int) -> String {
        count == 1 ? "1 account not updated" : "\(count) accounts not updated"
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

    static func abbreviateTokens(_ count: Int) -> String {
        let locale = Locale(identifier: "en_US_POSIX")
        if count >= 100_000_000 {
            return String(format: "%.0fM", locale: locale, Double(count) / 1_000_000)
        }
        if count >= 1_000_000 {
            return String(format: "%.1fM", locale: locale, Double(count) / 1_000_000)
        }
        if count >= 1_000 {
            return "\(Int((Double(count) / 1_000).rounded()))K"
        }
        return "\(count)"
    }

    static func sharePercent(_ share: Double) -> String {
        if share < 0.01 { return "<1%" }
        return "\(Int((share * 100).rounded()))%"
    }

    static func headlineTotal(_ total: Int) -> (value: String, unit: String) {
        if total >= 1_000_000 {
            return ("\(Int((Double(total) / 1_000_000).rounded()))", millionTokens)
        }
        return (abbreviateTokens(total), tokensUnit)
    }

    static func hoverSummary(for cell: UsageSummary.Cell, calendar: Calendar) -> String {
        let day = formatDate(cell.date, calendar: calendar)
        guard cell.tokens > 0 else { return "\(day) · \(noUsage)" }
        let amount = abbreviateTokens(cell.tokens)
        if let model = cell.topModel {
            return "\(day) · \(amount) · mostly \(model)"
        }
        return "\(day) · \(amount)"
    }

    static func heatmapAccessibility(activeDays: Int, longestStreak: Int) -> String {
        "Activity heatmap for the past 6 months, \(plural(activeDays, "active day")), longest streak \(plural(longestStreak, "day"))"
    }

    static func modelAccessibility(_ model: UsageSummary.ModelShare) -> String {
        "\(model.name), \(abbreviateTokens(model.tokens)) tokens, \(sharePercent(model.share))"
    }

    static func shortMonth(_ date: Date, calendar: Calendar) -> String {
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "MMM"
        return formatter.string(from: date)
    }

    private static func formatDate(_ date: Date, calendar: Calendar) -> String {
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "MMM d, yyyy"
        return formatter.string(from: date)
    }
}

import Foundation

public enum Level: Equatable, Sendable {
    case ok
    case low
    case critical
}

extension Window {
    /// The group Gemini accounts have for Claude and GPT models.
    static let otherModelsGroup = "thirdParty"
}

extension Snapshot {
    /// Accounts whose last update failed. A tool that is not installed has nothing to connect to.
    var failingAccountCount: Int {
        func isFailure(_ error: SourceError?) -> Bool { error != nil && error != .notInstalled }
        let failingSources = Set(sources.filter { isFailure($0.lastError) }.map(\.source))
        return accounts.filter {
            $0.isActive && (isFailure($0.lastError) || failingSources.contains($0.source))
        }.count
    }
}

public struct WindowDisplay: Equatable, Sendable {
    public let remaining: Int
    public let fraction: Double
    public let isInferred: Bool
    public let level: Level
    public let countdown: String

    public init(_ window: Window, now: Date) {
        if let resetsAt = window.resetsAt, resetsAt <= now {
            self.remaining = 100
            self.fraction = 1.0
            self.isInferred = true
            self.level = .ok
            self.countdown = "Reset"
            return
        }

        let used = window.usedPercent.isFinite ? min(max(window.usedPercent, 0), 100) : 0
        // Same numbers as the official screens: agy rounds to the nearest, Claude rounds the used part up.
        let isFromAgy = window.group == "gemini" || window.group == Window.otherModelsGroup
        let computed = isFromAgy ? Int((100 - used).rounded()) : Int(floor(100 - used + 1e-6))
        self.remaining = min(max(computed, 0), 100)
        self.fraction = min(max((100.0 - used) / 100.0, 0.0), 1.0)
        self.isInferred = false
        self.level = Self.level(for: self.remaining)
        self.countdown = Self.formatCountdown(resetsAt: window.resetsAt, now: now)
    }

    private static func level(for remaining: Int) -> Level {
        if remaining < 10 {
            return .critical
        }
        if remaining < 30 {
            return .low
        }
        return .ok
    }

    private static func formatCountdown(resetsAt: Date?, now: Date) -> String {
        guard let resetsAt else { return "Not started" }
        let seconds = max(0, Int(resetsAt.timeIntervalSince(now)))
        if seconds >= 86_400 {
            let days = seconds / 86_400
            let hours = (seconds % 86_400) / 3_600
            return "\(days)d \(hours)h"
        }
        let hours = seconds / 3_600
        let minutes = (seconds % 3_600) / 60
        if hours > 0 { return "\(hours)h \(minutes)m" }
        return minutes > 0 ? "\(minutes)m" : "<1m"
    }
}

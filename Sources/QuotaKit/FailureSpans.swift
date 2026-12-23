import Foundation

/// How long the updates of each source have been failing, from the first failed try to the latest one.
struct FailureSpans: Equatable {
    /// Shorter failures usually repair themselves and are no reason for the red dot.
    static let patience: TimeInterval = 1_800

    private var spans: [Source: ClosedRange<TimeInterval>] = [:]

    func isLasting(_ source: Source) -> Bool {
        guard let span = spans[source] else { return false }
        return span.upperBound - span.lowerBound >= Self.patience
    }

    func noting(_ source: Source, hasFailed: Bool, at uptime: TimeInterval) -> FailureSpans {
        var next = self
        next.spans[source] = hasFailed ? (spans[source]?.lowerBound ?? uptime)...uptime : nil
        return next
    }
}

extension QuotaStore {
    /// Something could not be updated just now; the panel says so at once.
    public var hasUpdateFailure: Bool {
        hasUnreadableKeys || Source.allCases.contains(where: isFailing) || lastCoreError != nil
    }

    /// Only failures that last. Unreadable keys are not tried again by themselves, so waiting would not help.
    public var showsFailureDot: Bool {
        hasUnreadableKeys || Source.allCases.contains { failureSpans.isLasting($0) && isFailing($0) }
    }

    func noteResult(of source: Source, hasFailed: Bool) {
        failureSpans = failureSpans.noting(source, hasFailed: hasFailed, at: uptime())
    }

    private var hasUnreadableKeys: Bool {
        keysLoadFailed && snapshot.accounts.contains { $0.source.isKeySource }
    }

    private func isFailing(_ source: Source) -> Bool {
        lastCoreError != nil || snapshot.failingAccounts.contains { $0.source == source }
    }
}

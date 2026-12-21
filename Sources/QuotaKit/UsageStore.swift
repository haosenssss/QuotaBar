import Foundation
import Observation

@MainActor @Observable
public final class UsageStore {
    public private(set) var report: UsageReport?
    public private(set) var isLoading = false
    public private(set) var lastLoadedAt: Date?
    public private(set) var lastError: String?

    private static let staleInterval: TimeInterval = 300

    private let core: any QuotaCore
    private let now: @Sendable () -> Date
    private var loadTask: Task<Void, Never>?

    public init(
        core: any QuotaCore,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.core = core
        self.now = now
    }

    public func loadIfNeeded() {
        guard !isLoading else { return }
        if let lastLoadedAt, now().timeIntervalSince(lastLoadedAt) < Self.staleInterval {
            return
        }
        isLoading = true
        loadTask = Task { [weak self] in
            guard let self else { return }
            defer {
                self.isLoading = false
                self.loadTask = nil
            }
            do {
                let loaded = try await self.core.usage()
                self.report = loaded
                self.lastLoadedAt = self.now()
                self.lastError = nil
            } catch {
                self.lastError = String(describing: error)
            }
        }
    }

    internal func waitForLoad() async {
        await loadTask?.value
    }
}

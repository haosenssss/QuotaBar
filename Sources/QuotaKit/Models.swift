import Foundation

public enum Source: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case claude
    case codex
    case gemini
    case kimi
    case openCodeGo
    case glm
    case miniMax
    case deepSeek
    case openRouter
}

public enum WindowKind: String, Codable, Equatable, Hashable, Sendable {
    case fiveHour
    case weekly
    case monthly
}

public enum SourceError: String, Codable, Equatable, Hashable, Sendable {
    case notInstalled
    case signedOut
    case timedOut
    case failed
    case unreadable
    case notUpdated
}

public struct Window: Codable, Equatable, Hashable, Sendable {
    public let group: String?
    public let kind: WindowKind
    public let usedPercent: Double
    public let resetsAt: Date?

    public init(
        group: String? = nil,
        kind: WindowKind,
        usedPercent: Double,
        resetsAt: Date? = nil
    ) {
        self.group = group
        self.kind = kind
        self.usedPercent = usedPercent
        self.resetsAt = resetsAt
    }
}

public struct Account: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let source: Source
    public let label: String?
    public let readAt: Date
    public let changedAt: Date
    public let isCurrent: Bool
    public let isManaged: Bool
    public let lastError: SourceError?
    public let balance: String?
    public let region: String?
    public let windows: [Window]

    public var isActive: Bool {
        isCurrent || isManaged
    }

    public init(
        id: String,
        source: Source,
        label: String? = nil,
        readAt: Date,
        changedAt: Date,
        isCurrent: Bool,
        isManaged: Bool = false,
        lastError: SourceError? = nil,
        balance: String? = nil,
        region: String? = nil,
        windows: [Window]
    ) {
        self.id = id
        self.source = source
        self.label = label
        self.readAt = readAt
        self.changedAt = changedAt
        self.isCurrent = isCurrent
        self.isManaged = isManaged
        self.lastError = lastError
        self.balance = balance
        self.region = region
        self.windows = windows
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        source = try container.decode(Source.self, forKey: .source)
        label = try container.decodeIfPresent(String.self, forKey: .label)
        readAt = try container.decode(Date.self, forKey: .readAt)
        changedAt = try container.decode(Date.self, forKey: .changedAt)
        isCurrent = try container.decode(Bool.self, forKey: .isCurrent)
        isManaged = try container.decodeIfPresent(Bool.self, forKey: .isManaged) ?? false
        lastError = try container.decodeIfPresent(SourceError.self, forKey: .lastError)
        balance = try container.decodeIfPresent(String.self, forKey: .balance)
        region = try container.decodeIfPresent(String.self, forKey: .region)
        windows = try container.decode([Window].self, forKey: .windows)
    }
}

public struct SourceStatus: Codable, Equatable, Sendable {
    public let source: Source
    public let isInstalled: Bool
    public let failures: Int
    public let lastAttemptAt: Date?
    public let lastSuccessAt: Date?
    public let lastError: SourceError?

    public init(
        source: Source,
        isInstalled: Bool,
        failures: Int,
        lastAttemptAt: Date?,
        lastSuccessAt: Date?,
        lastError: SourceError?
    ) {
        self.source = source
        self.isInstalled = isInstalled
        self.failures = failures
        self.lastAttemptAt = lastAttemptAt
        self.lastSuccessAt = lastSuccessAt
        self.lastError = lastError
    }
}

public struct Snapshot: Codable, Equatable, Sendable {
    public let schema: Int
    public let accounts: [Account]
    public let sources: [SourceStatus]

    public static let empty = Snapshot(schema: 1, accounts: [], sources: [])

    public init(
        schema: Int = 1,
        accounts: [Account] = [],
        sources: [SourceStatus] = []
    ) {
        self.schema = schema
        self.accounts = accounts
        self.sources = sources
    }

    public static func decode(from data: Data) throws -> Snapshot {
        try JSONDecoder.quotaDecoder.decode(Snapshot.self, from: data)
    }
}

public extension JSONDecoder {
    static var quotaDecoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        return decoder
    }
}

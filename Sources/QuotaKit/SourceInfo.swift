import Foundation

public enum SourceInfo {
    public static let addableSources: [Source] = Source.allCases

    public static func cleanKey(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 8, trimmed.count <= 512 else { return nil }
        for scalar in trimmed.unicodeScalars {
            let value = scalar.value
            // Visible ASCII excluding quotes and backslash so keys never break config or headers.
            guard value >= 0x21, value <= 0x7E, value != 0x22, value != 0x5C else {
                return nil
            }
        }
        return trimmed
    }

    public static func keyLabel(for key: String) -> String {
        "Key \u{00B7}\u{00B7}\u{00B7}\(key.suffix(4))"
    }

    public static func newKeyAccountID(for source: Source) -> String {
        "\(source.rawValue):\(UUID().uuidString.lowercased())"
    }

    public static func source(forAccountID id: String) -> Source? {
        guard let prefix = id.split(separator: ":", maxSplits: 1).first else { return nil }
        return Source(rawValue: String(prefix))
    }
}

public extension Source {
    var isKeySource: Bool {
        switch self {
        case .claude, .codex, .gemini: false
        case .kimi, .openCodeGo, .glm, .miniMax, .deepSeek, .openRouter: true
        }
    }

    var hidesWhenEmpty: Bool {
        self == .codex || isKeySource
    }

    var isBalanceOnly: Bool {
        switch self {
        case .deepSeek, .openRouter: true
        default: false
        }
    }

    var keyPageURL: URL? {
        switch self {
        case .kimi: URL(string: "https://www.kimi.com/code/console")
        case .openCodeGo: URL(string: "https://opencode.ai/auth")
        case .glm: URL(string: "https://z.ai/manage-apikey/apikey-list")
        case .miniMax: URL(string: "https://platform.minimax.io/user-center/payment/token-plan")
        case .deepSeek: URL(string: "https://platform.deepseek.com/api_keys")
        case .openRouter: URL(string: "https://openrouter.ai/settings/keys")
        case .claude, .codex, .gemini: nil
        }
    }

    var keyHint: String? {
        self == .miniMax ? Strings.miniMaxKeyHint : nil
    }
}

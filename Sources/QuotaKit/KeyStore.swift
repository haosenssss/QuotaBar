import Foundation
import Security

public struct StoredKey: Codable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
    public let key: String
    public let region: String?
    public let addedAt: Date

    public init(key: String, region: String?, addedAt: Date) {
        self.key = key
        self.region = region
        self.addedAt = addedAt
    }

    public var description: String {
        "StoredKey(region: \(region ?? "nil"), addedAt: \(addedAt))"
    }

    public var debugDescription: String { description }
}

public struct KeyPayload: Encodable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
    public let id: String
    public let label: String
    public let key: String
    public let region: String?

    public init(id: String, label: String, key: String, region: String?) {
        self.id = id
        self.label = label
        self.key = key
        self.region = region
    }

    public var description: String {
        "KeyPayload(id: \(id), label: \(label), region: \(region ?? "nil"))"
    }

    public var debugDescription: String { description }
}

public enum KeyStoreError: Error, Equatable, Sendable {
    case keychainStatus(OSStatus)
    case invalidEntry
}

public protocol KeyStoring: Sendable {
    func loadAll() throws -> [String: StoredKey]
    func save(_ entry: StoredKey, for id: String) throws
    func delete(id: String) throws
}

public struct KeychainKeyStore: KeyStoring {
    private let service: String

    public init(service: String = "local.quotabar.key") {
        self.service = service
    }

    public func loadAll() throws -> [String: StoredKey] {
        var loaded: [String: StoredKey] = [:]
        for id in try accountIDs() {
            loaded[id] = try load(id: id)
        }
        return loaded
    }

    /// The keychain refuses to return the content of several passwords at once, so they are listed first.
    private func accountIDs() throws -> [String] {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecMatchLimit as String: kSecMatchLimitAll,
            kSecReturnAttributes as String: true,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess else { throw KeyStoreError.keychainStatus(status) }
        guard let items = result as? [[String: Any]] else { throw KeyStoreError.invalidEntry }
        return items.compactMap { $0[kSecAttrAccount as String] as? String }
    }

    private func load(id: String) throws -> StoredKey {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecReturnData as String: true,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess else { throw KeyStoreError.keychainStatus(status) }
        guard let data = result as? Data,
              let entry = try? JSONDecoder.quotaDecoder.decode(StoredKey.self, from: data) else {
            throw KeyStoreError.invalidEntry
        }
        return entry
    }

    public func save(_ entry: StoredKey, for id: String) throws {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        let data = try encoder.encode(entry)

        let addQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecAttrSynchronizable as String: kCFBooleanFalse as Any,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecValueData as String: data,
        ]
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        if status == errSecSuccess { return }
        guard status == errSecDuplicateItem else { throw KeyStoreError.keychainStatus(status) }

        let matchQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecAttrSynchronizable as String: kCFBooleanFalse as Any,
        ]
        let update: [String: Any] = [
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecValueData as String: data,
        ]
        let updateStatus = SecItemUpdate(matchQuery as CFDictionary, update as CFDictionary)
        guard updateStatus == errSecSuccess else { throw KeyStoreError.keychainStatus(updateStatus) }
    }

    public func delete(id: String) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecAttrSynchronizable as String: kCFBooleanFalse as Any,
        ]
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw KeyStoreError.keychainStatus(status)
        }
    }
}

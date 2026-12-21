import Foundation

public enum HookAction: String, Sendable {
    case install
    case remove
    case status
}

public enum HookState: String, Codable, Equatable, Sendable {
    case installed
    case notInstalled
    case changed
}

public struct HookStatus: Codable, Equatable, Sendable {
    public let state: HookState
    public let settingsFound: Bool

    public init(state: HookState, settingsFound: Bool) {
        self.state = state
        self.settingsFound = settingsFound
    }
}

public protocol QuotaCore: Sendable {
    func snapshot() async throws -> Snapshot
    func refresh(_ source: Source) async throws -> Snapshot
    func hook(_ action: HookAction) async throws -> HookStatus
}

public enum CoreClientError: Error, Equatable, Sendable {
    case binaryNotFound
    case launchFailed(String)
    case nonZeroExit(Int32, String)
    case decodingFailed(String)
}

public struct ProcessCore: QuotaCore {
    private let executableURL: URL?
    private let environment: [String: String]?

    public init(executableURL: URL? = nil, environment: [String: String]? = nil) {
        self.executableURL = executableURL
        self.environment = environment
    }

    public func snapshot() async throws -> Snapshot {
        let data = try await run(arguments: ["snapshot"])
        return try decode(Snapshot.self, from: data)
    }

    public func refresh(_ source: Source) async throws -> Snapshot {
        let data = try await run(arguments: ["refresh", source.rawValue])
        return try decode(Snapshot.self, from: data)
    }

    public func hook(_ action: HookAction) async throws -> HookStatus {
        let data = try await run(arguments: ["hook", action.rawValue])
        return try decode(HookStatus.self, from: data)
    }

    private func resolveExecutableURL() -> URL? {
        if let executableURL {
            return executableURL
        }
        let env = environment ?? ProcessInfo.processInfo.environment
        if let overridePath = env["QUOTABAR_CORE"], !overridePath.isEmpty {
            return URL(fileURLWithPath: overridePath)
        }
        return Bundle.main.executableURL?
            .deletingLastPathComponent()
            .appendingPathComponent("quotabar-core")
    }

    private func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try JSONDecoder.quotaDecoder.decode(type, from: data)
        } catch {
            throw CoreClientError.decodingFailed(String(describing: error))
        }
    }

    private func run(arguments: [String]) async throws -> Data {
        guard let url = resolveExecutableURL(),
              FileManager.default.isExecutableFile(atPath: url.path) else {
            throw CoreClientError.binaryNotFound
        }
        let env = environment ?? ProcessInfo.processInfo.environment
        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    let output = try Self.execute(url: url, arguments: arguments, environment: env)
                    continuation.resume(returning: output)
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    private static func execute(
        url: URL,
        arguments: [String],
        environment: [String: String]
    ) throws -> Data {
        let process = Process()
        process.executableURL = url
        process.arguments = arguments
        process.environment = environment
        process.standardInput = FileHandle.nullDevice

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        do {
            try process.run()
        } catch {
            throw CoreClientError.launchFailed(error.localizedDescription)
        }

        // Drain stderr concurrently to avoid pipe buffer deadlocks.
        let group = DispatchGroup()
        let stderrBox = DataBox()
        group.enter()
        DispatchQueue.global(qos: .utility).async {
            stderrBox.set(stderrPipe.fileHandleForReading.readDataToEndOfFile())
            group.leave()
        }

        let stdoutData = stdoutPipe.fileHandleForReading.readDataToEndOfFile()
        group.wait()
        process.waitUntilExit()

        if process.terminationStatus != 0 {
            let message = String(decoding: stderrBox.get(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw CoreClientError.nonZeroExit(process.terminationStatus, message)
        }
        return stdoutData
    }
}

private final class DataBox: @unchecked Sendable {
    private let lock = NSLock()
    private var data = Data()

    func set(_ value: Data) {
        lock.withLock { data = value }
    }

    func get() -> Data {
        lock.withLock { data }
    }
}

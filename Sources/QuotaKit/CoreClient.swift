import Darwin
import Foundation

public protocol QuotaCore: Sendable {
    func snapshot() async throws -> Snapshot
    func refresh(_ source: Source, keys: [KeyPayload]) async throws -> Snapshot
    func usage() async throws -> UsageReport
    func addAccount(_ source: Source) async throws -> Snapshot
    func addKeyAccount(_ source: Source, payload: KeyPayload) async throws -> Snapshot
    func removeAccount(id: String) async throws -> Snapshot
    func terminateActiveProcesses()
}

public extension QuotaCore {
    func refresh(_ source: Source) async throws -> Snapshot {
        try await refresh(source, keys: [])
    }

    func addKeyAccount(_ source: Source, payload: KeyPayload) async throws -> Snapshot {
        throw AccountAddError.failed
    }

    func terminateActiveProcesses() {}
}

public enum AccountAddError: String, Error, Equatable, Sendable {
    case alreadyAdded
    case cancelled
    case notInstalled
    case rejected
    case unreachable
    case noPlan
    case failed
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
    private let activeProcesses = ActiveProcesses()

    public init(executableURL: URL? = nil, environment: [String: String]? = nil) {
        self.executableURL = executableURL
        self.environment = environment
    }

    public func snapshot() async throws -> Snapshot {
        let data = try await run(arguments: ["snapshot"])
        return try decode(Snapshot.self, from: data)
    }

    public func refresh(_ source: Source, keys: [KeyPayload] = []) async throws -> Snapshot {
        let stdinData = source.isKeySource ? try JSONEncoder().encode(keys) : nil
        let data = try await run(arguments: ["refresh", source.rawValue], stdin: stdinData)
        return try decode(Snapshot.self, from: data)
    }

    public func usage() async throws -> UsageReport {
        let data = try await run(arguments: ["usage"])
        return try decode(UsageReport.self, from: data)
    }

    public func addAccount(_ source: Source) async throws -> Snapshot {
        try await runAccountAdd(arguments: ["account", "add", source.rawValue], stdin: nil)
    }

    public func addKeyAccount(_ source: Source, payload: KeyPayload) async throws -> Snapshot {
        let stdinData = try JSONEncoder().encode(payload)
        return try await runAccountAdd(arguments: ["account", "add", source.rawValue], stdin: stdinData)
    }

    private func runAccountAdd(arguments: [String], stdin: Data?) async throws -> Snapshot {
        do {
            let data = try await run(arguments: arguments, stdin: stdin)
            return try decode(Snapshot.self, from: data)
        } catch let CoreClientError.nonZeroExit(code, message) where code == 3 {
            if let addError = AccountAddError(rawValue: message) {
                throw addError
            }
            throw AccountAddError.failed
        }
    }

    public func removeAccount(id: String) async throws -> Snapshot {
        let data = try await run(arguments: ["account", "remove", id])
        return try decode(Snapshot.self, from: data)
    }

    public func terminateActiveProcesses() {
        activeProcesses.terminateAllAndWait()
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

    private func run(arguments: [String], stdin: Data? = nil) async throws -> Data {
        guard let url = resolveExecutableURL(),
              FileManager.default.isExecutableFile(atPath: url.path) else {
            throw CoreClientError.binaryNotFound
        }
        let env = environment ?? ProcessInfo.processInfo.environment
        let handle = ProcessHandle()
        let active = activeProcesses
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                DispatchQueue.global(qos: .userInitiated).async {
                    do {
                        let output = try Self.execute(
                            url: url,
                            arguments: arguments,
                            environment: env,
                            stdin: stdin,
                            handle: handle,
                            active: active
                        )
                        continuation.resume(returning: output)
                    } catch {
                        continuation.resume(throwing: error)
                    }
                }
            }
        } onCancel: {
            handle.cancel()
        }
    }

    private static func execute(
        url: URL,
        arguments: [String],
        environment: [String: String],
        stdin: Data?,
        handle: ProcessHandle,
        active: ActiveProcesses
    ) throws -> Data {
        let process = Process()
        process.executableURL = url
        process.arguments = arguments
        process.environment = environment

        let stdinPipe = attachStdin(to: process, hasInput: stdin != nil)
        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        try handle.start(process)
        active.insert(process)
        defer { active.remove(process) }

        let group = DispatchGroup()
        writeStdin(stdin, to: stdinPipe, in: group)

        // Drain stderr concurrently to avoid pipe buffer deadlocks.
        let stderrBox = DataBox()
        group.enter()
        DispatchQueue.global(qos: .utility).async {
            stderrBox.set(stderrPipe.fileHandleForReading.readDataToEndOfFile())
            group.leave()
        }

        let stdoutData = stdoutPipe.fileHandleForReading.readDataToEndOfFile()
        group.wait()
        process.waitUntilExit()

        if handle.wasCancelled {
            throw CancellationError()
        }
        if process.terminationStatus != 0 {
            let message = String(decoding: stderrBox.get(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw CoreClientError.nonZeroExit(process.terminationStatus, message)
        }
        return stdoutData
    }

    private static func attachStdin(to process: Process, hasInput: Bool) -> Pipe? {
        guard hasInput else {
            process.standardInput = FileHandle.nullDevice
            return nil
        }
        let pipe = Pipe()
        // Prevent SIGPIPE if the child exits before reading stdin.
        _ = fcntl(pipe.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        process.standardInput = pipe
        return pipe
    }

    private static func writeStdin(_ data: Data?, to pipe: Pipe?, in group: DispatchGroup) {
        guard let data, let pipe else { return }
        try? pipe.fileHandleForReading.close()
        group.enter()
        DispatchQueue.global(qos: .utility).async {
            try? pipe.fileHandleForWriting.write(contentsOf: data)
            try? pipe.fileHandleForWriting.close()
            group.leave()
        }
    }
}

/// Serializes process launch against SIGTERM cancellation so no signal is lost.
private final class ProcessHandle: @unchecked Sendable {
    private let lock = NSLock()
    private var process: Process?
    private var cancelled = false

    var wasCancelled: Bool {
        lock.withLock { cancelled }
    }

    func start(_ process: Process) throws {
        try lock.withLock {
            if cancelled {
                throw CancellationError()
            }
            do {
                try process.run()
            } catch {
                throw CoreClientError.launchFailed(error.localizedDescription)
            }
            self.process = process
        }
    }

    func cancel() {
        let running: Process? = lock.withLock {
            cancelled = true
            return process
        }
        if let running, running.isRunning {
            running.terminate()
        }
    }
}

private final class ActiveProcesses: @unchecked Sendable {
    private let lock = NSLock()
    private var processes: [ObjectIdentifier: Process] = [:]

    func insert(_ process: Process) {
        lock.withLock { processes[ObjectIdentifier(process)] = process }
    }

    func remove(_ process: Process) {
        lock.withLock { _ = processes.removeValue(forKey: ObjectIdentifier(process)) }
    }

    func terminateAllAndWait() {
        let current = lock.withLock { Array(processes.values) }
        for process in current where process.isRunning {
            process.terminate()
        }
        for process in current {
            process.waitUntilExit()
        }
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

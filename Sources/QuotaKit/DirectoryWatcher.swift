import Darwin
import Foundation

final class DirectoryWatcher: @unchecked Sendable {
    private let source: any DispatchSourceFileSystemObject

    init?(directory: URL, onEvent: @escaping @Sendable () -> Void) {
        let fd = open(directory.path, O_EVTONLY)
        guard fd >= 0 else { return nil }

        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: fd,
            eventMask: .write,
            queue: DispatchQueue.global(qos: .utility)
        )
        source.setEventHandler(handler: onEvent)
        source.setCancelHandler { close(fd) }
        self.source = source
        source.resume()
    }

    func stop() { source.cancel() }
    deinit { source.cancel() }
}

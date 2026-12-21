import AppKit
import Observation

@MainActor @Observable
public final class KeyClipboard {
    public static let concealedType = NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType")

    public private(set) var hasActiveCopy = false

    private let pasteboard: NSPasteboard
    private let clearAfter: Duration
    private var copiedChangeCount: Int?
    private var clearTask: Task<Void, Never>?

    public init(pasteboard: NSPasteboard = .general, clearAfter: Duration = .seconds(60)) {
        self.pasteboard = pasteboard
        self.clearAfter = clearAfter
    }

    public func copy(_ key: String) {
        clearTask?.cancel()
        let item = NSPasteboardItem()
        item.setString(key, forType: .string)
        item.setData(Data(), forType: Self.concealedType)
        _ = pasteboard.prepareForNewContents(with: .currentHostOnly)
        _ = pasteboard.writeObjects([item])
        copiedChangeCount = pasteboard.changeCount
        hasActiveCopy = true

        let delay = clearAfter
        clearTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self else { return }
            self.clearIfUnchanged()
        }
    }

    public func clearIfUnchanged() {
        clearTask?.cancel()
        clearTask = nil
        if let expected = copiedChangeCount, pasteboard.changeCount == expected {
            _ = pasteboard.clearContents()
        }
        copiedChangeCount = nil
        hasActiveCopy = false
    }
}

import AppKit
import SwiftUI

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate {
    private let preferences = Preferences()
    private let core = ProcessCore()
    private lazy var store = QuotaStore(
        core: core,
        stateDirectory: Self.defaultStateDirectory(),
        refreshMode: preferences.refreshMode
    )
    private lazy var usageStore = UsageStore(core: core)
    private var statusItem: StatusItemController?
    private var tickTask: Task<Void, Never>?
    private lazy var settingsWindow = makeWindow(
        SettingsView(preferences: preferences, store: store)
    )

    public override init() {
        super.init()
    }

    public func applicationDidFinishLaunching(_ notification: Notification) {
        if let resources = Bundle.main.resourceURL {
            Font.registerLora(in: resources.appendingPathComponent("Fonts"))
        }
        statusItem = StatusItemController(
            store: store,
            usageStore: usageStore,
            preferences: preferences
        ) { [weak self] in
            self?.showSettings()
        }
        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(didWake),
            name: NSWorkspace.didWakeNotification,
            object: nil
        )
        Task {
            await store.load()
            let now = Date()
            store.tick(now: now)
            statusItem?.updateIcon(now: now)
        }
        startTickLoop()
    }

    public func applicationWillTerminate(_ notification: Notification) {
        tickTask?.cancel()
        store.stopWatching()
    }

    @objc private func didWake() {
        Task {
            await store.load()
            let now = Date()
            store.tick(now: now)
            statusItem?.updateIcon(now: now)
        }
    }

    private func startTickLoop() {
        tickTask?.cancel()
        tickTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                guard !Task.isCancelled, let self else { break }
                let now = Date()
                self.store.tick(now: now)
                self.statusItem?.updateIcon(now: now)
            }
        }
    }

    private func showSettings() {
        settingsWindow.title = Strings.settings
        NSApplication.shared.activate()
        settingsWindow.makeKeyAndOrderFront(nil)
    }

    private func makeWindow(_ view: some View) -> NSWindow {
        let window = NSWindow(contentViewController: NSHostingController(rootView: view))
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        window.center()
        return window
    }

    private static func defaultStateDirectory() -> URL {
        if let custom = ProcessInfo.processInfo.environment["QUOTABAR_HOME"], !custom.isEmpty {
            return URL(fileURLWithPath: custom)
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/QuotaBar", isDirectory: true)
    }
}

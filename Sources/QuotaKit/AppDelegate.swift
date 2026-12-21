import AppKit
import SwiftUI

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate {
    private let preferences = Preferences()
    private let core = ProcessCore()
    private let addFlow = AddAccountFlow()
    private lazy var store = QuotaStore(
        core: core,
        stateDirectory: Self.defaultStateDirectory(),
        refreshMode: preferences.refreshMode
    )
    private lazy var usageStore = UsageStore(core: core)
    private var statusItem: StatusItemController?
    private var tickTask: Task<Void, Never>?
    private var terminationSignal: (any DispatchSourceSignal)?
    private lazy var settingsWindow = makeWindow(
        SettingsView(preferences: preferences, store: store, addFlow: addFlow) { [weak self] in
            self?.applyAppearance()
        }
    )

    public override init() {
        super.init()
    }

    public func applicationDidFinishLaunching(_ notification: Notification) {
        if let resources = Bundle.main.resourceURL {
            Font.registerLora(in: resources.appendingPathComponent("Fonts"))
        }
        NSApplication.shared.mainMenu = MainMenu.make()
        statusItem = StatusItemController(
            store: store,
            usageStore: usageStore,
            preferences: preferences,
            openSettings: { [weak self] in
                self?.showSettings(expandAddAccount: false)
            },
            openAddAccount: { [weak self] in
                self?.showSettings(expandAddAccount: true)
            }
        )
        statusItem?.panel.appearance = preferences.appearance.nsAppearance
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
        quitCleanlyOnSignal()
    }

    public func applicationWillTerminate(_ notification: Notification) {
        tickTask?.cancel()
        store.clearClipboard()
        store.cancelSignInAndWait()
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

    /// A plain SIGTERM, as sent by build.sh, would skip `applicationWillTerminate` and leave a sign-in running.
    private func quitCleanlyOnSignal() {
        signal(SIGTERM, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        source.setEventHandler { NSApplication.shared.terminate(nil) }
        source.resume()
        terminationSignal = source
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

    private func showSettings(expandAddAccount: Bool) {
        if expandAddAccount, !store.isAddingAccount {
            store.clearAddAccountMessage()
            addFlow.openSourceList()
        }
        settingsWindow.title = Strings.settings
        applyAppearance()
        NSApplication.shared.activate()
        settingsWindow.makeKeyAndOrderFront(nil)
    }

    /// Set per window: the menu bar icon has to keep following the menu bar.
    private func applyAppearance() {
        let appearance = preferences.appearance.nsAppearance
        settingsWindow.appearance = appearance
        statusItem?.panel.appearance = appearance
    }

    private func makeWindow(_ view: some View) -> NSWindow {
        let controller = NSHostingController(rootView: view)
        controller.sizingOptions = [.preferredContentSize]
        let window = NSWindow(contentViewController: controller)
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

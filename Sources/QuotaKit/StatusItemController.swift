import AppKit
import Observation
import SwiftUI

@MainActor
final class StatusItemController: NSObject {
    private let store: QuotaStore
    private let usageStore: UsageStore
    private let preferences: Preferences
    private let openSettings: () -> Void
    private let openAddAccount: () -> Void
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    let panel = HoverPanel()
    private let badge = NSView(frame: NSRect(x: 0, y: 0, width: 6, height: 6))
    private var hover = HoverState()
    private var timer: Task<Void, Never>?
    private var outsideClicks: Any?
    /// Kept while the panel is open, so moving the pointer never moves the panel.
    private var anchor: PanelAnchor?

    init(
        store: QuotaStore,
        usageStore: UsageStore,
        preferences: Preferences,
        openSettings: @escaping () -> Void,
        openAddAccount: @escaping () -> Void = {}
    ) {
        self.store = store
        self.usageStore = usageStore
        self.preferences = preferences
        self.openSettings = openSettings
        self.openAddAccount = openAddAccount
        super.init()
        panel.onCancel = { [weak self] in self?.handle(.dismissed) }
        setUpButton()
        watchStore()
    }

    func updateIcon(now: Date = Date()) {
        let snapshot = store.snapshot
        item.button?.image = StatusIcon.image(for: snapshot, now: now)
        let lowCount = snapshot.lowAccountCount(now: now, countingOtherModels: preferences.showsOtherModels)
        badge.isHidden = lowCount == 0
        item.button?.setAccessibilityLabel(StatusIcon.accessibilitySummary(lowCount: lowCount))
    }

    private func setUpButton() {
        guard let button = item.button else { return }
        button.image = StatusIcon.image(for: .empty, now: Date())
        button.target = self
        button.action = #selector(clicked)
        button.sendAction(on: [.leftMouseDown, .rightMouseDown])

        let hoverView = HoverView { [weak self] in self?.handle($0 ? .pointerEntered : .pointerLeft) }
        hoverView.frame = button.bounds
        button.addSubview(hoverView)

        badge.wantsLayer = true
        badge.layer?.cornerRadius = badge.frame.width / 2
        badge.layer?.backgroundColor = NSColor.systemRed.cgColor
        badge.frame.origin = NSPoint(x: button.bounds.maxX - 8, y: button.isFlipped ? 3 : button.bounds.maxY - 9)
        badge.autoresizingMask = [.minXMargin]
        badge.isHidden = true
        button.addSubview(badge)
    }

    private func watchStore() {
        withObservationTracking {
            updateIcon()
        } onChange: { [weak self] in
            Task { @MainActor in self?.watchStore() }
        }
    }

    @objc private func clicked() {
        if NSApplication.shared.currentEvent?.type == .rightMouseDown {
            showMenu()
        } else {
            handle(.iconClicked)
        }
    }

    private func showMenu() {
        handle(.dismissed)
        let menu = NSMenu()
        menu.addItem(withTitle: Strings.settings, action: #selector(settingsChosen), keyEquivalent: "").target = self
        menu.addItem(withTitle: Strings.quit, action: #selector(NSApplication.terminate), keyEquivalent: "")
        guard let button = item.button else { return }
        let y = button.isFlipped ? button.bounds.maxY + PanelAnchor.gap : -PanelAnchor.gap
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: y), in: button)
    }

    @objc private func settingsChosen() { openSettings() }

    func handle(_ event: HoverState.Event) {
        let previous = hover
        hover = hover.after(event)
        timer?.cancel()
        if let pending = hover.pending {
            timer = Task { [weak self] in
                try? await Task.sleep(for: .seconds(pending.delay))
                if !Task.isCancelled { self?.handle(.timerFired) }
            }
        }
        if hover.isOpen != previous.isOpen {
            hover.isOpen ? showPanel() : hidePanel()
        }
        if hover.isPinned != previous.isPinned {
            pinChanged()
        }
    }

    private func showPanel() {
        guard let icon = item.button?.window?.frame, let anchor = PanelAnchor(
            icon: icon,
            pointer: NSEvent.mouseLocation,
            screens: NSScreen.screens.map { .init(frame: $0.frame, visibleFrame: $0.visibleFrame) }
        ) else { return }
        self.anchor = anchor
        store.panelOpened()
        if preferences.selectedTab == .usage {
            usageStore.loadIfNeeded()
        }
        let height = anchor.maxHeight
        let content = NSView(frame: NSRect(x: 0, y: 0, width: PanelView.width, height: height))
        let host = FirstClickHostingView(rootView: panelView(maxHeight: height))
        host.sizingOptions = []
        host.frame = content.bounds
        host.autoresizingMask = [.width, .height]
        let hoverView = HoverView { [weak self] in self?.handle($0 ? .pointerEntered : .pointerLeft) }
        hoverView.frame = content.bounds
        content.subviews = [host, hoverView]
        // Invisible until the content reports its real height.
        panel.alphaValue = 0
        place(height: height)
        panel.contentView = content
        panel.orderFrontRegardless()
        item.button?.highlight(true)
    }

    private func panelView(maxHeight: CGFloat) -> PanelView {
        PanelView(
            store: store,
            usageStore: usageStore,
            selectedTab: preferences.selectedTab,
            showsOtherModels: preferences.showsOtherModels,
            maxHeight: maxHeight,
            onSelectTab: { [weak self] tab in
                self?.preferences.selectedTab = tab
                if tab == .usage {
                    self?.usageStore.loadIfNeeded()
                }
            },
            onToggleOtherModels: { [weak self] in self?.preferences.showsOtherModels = $0 },
            onAddAccount: { [weak self] in
                self?.handle(.dismissed)
                self?.openAddAccount()
            },
            onOpenSettings: { [weak self] in
                self?.handle(.dismissed)
                self?.openSettings()
            },
            onHeightChange: { [weak self] height in
                self?.place(height: height)
                self?.panel.alphaValue = 1
            }
        )
    }

    private func place(height: CGFloat) {
        guard let anchor else { return }
        panel.setFrame(anchor.frame(width: PanelView.width, height: height), display: true)
        panel.invalidateShadow()
    }

    private func hidePanel() {
        panel.orderOut(nil)
        // Drops the SwiftUI hierarchy so TimelineView stops while the panel is closed.
        panel.contentView = NSView()
        item.button?.highlight(false)
    }

    private func pinChanged() {
        if let outsideClicks { NSEvent.removeMonitor(outsideClicks) }
        outsideClicks = nil
        guard hover.isPinned else { return }
        outsideClicks = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
            self?.handle(.dismissed)
        }
        panel.makeKeyAndOrderFront(nil)
    }
}

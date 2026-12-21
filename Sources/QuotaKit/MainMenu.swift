import AppKit

/// Never visible in a menu bar app, but macOS only delivers shortcuts like Command-V through a main menu.
enum MainMenu {
    @MainActor
    static func make() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(submenu([
            NSMenuItem(title: Strings.closeWindow, action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w"),
            NSMenuItem(title: Strings.quit, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"),
        ]))
        menu.addItem(submenu([
            NSMenuItem(title: Strings.cut, action: #selector(NSText.cut(_:)), keyEquivalent: "x"),
            NSMenuItem(title: Strings.copy, action: #selector(NSText.copy(_:)), keyEquivalent: "c"),
            NSMenuItem(title: Strings.paste, action: #selector(NSText.paste(_:)), keyEquivalent: "v"),
            NSMenuItem(title: Strings.selectAll, action: #selector(NSText.selectAll(_:)), keyEquivalent: "a"),
        ]))
        return menu
    }

    @MainActor
    private static func submenu(_ items: [NSMenuItem]) -> NSMenuItem {
        let submenu = NSMenu()
        items.forEach(submenu.addItem)
        let item = NSMenuItem()
        item.submenu = submenu
        return item
    }
}

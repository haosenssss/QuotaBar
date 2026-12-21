import AppKit
import Testing
@testable import QuotaKit

@Suite("MainMenu")
struct MainMenuTests {
    @Test @MainActor func editingShortcutsReachTheFocusedField() {
        let items = MainMenu.make().items.flatMap { $0.submenu?.items ?? [] }
        let shortcuts = Dictionary(uniqueKeysWithValues: items.map { ($0.keyEquivalent, $0) })
        let expected = ["x": "cut:", "c": "copy:", "v": "paste:", "a": "selectAll:", "w": "performClose:"]
        for (key, action) in expected {
            #expect(shortcuts[key]?.action.map(NSStringFromSelector) == action)
            #expect(shortcuts[key]?.keyEquivalentModifierMask == .command)
            // No target: the action goes to whatever has the keyboard focus.
            #expect(shortcuts[key]?.target == nil)
        }
    }
}

import Foundation
import Testing
@testable import QuotaKit

@Suite("PanelAnchor")
struct PanelAnchorTests {
    private let left = PanelAnchor.Screen(
        frame: CGRect(x: 0, y: 0, width: 1512, height: 982),
        visibleFrame: CGRect(x: 0, y: 0, width: 1512, height: 945)
    )
    private let right = PanelAnchor.Screen(
        frame: CGRect(x: 1512, y: 100, width: 1920, height: 1080),
        visibleFrame: CGRect(x: 1512, y: 100, width: 1920, height: 1056)
    )
    private let icon = CGRect(x: 2900, y: 1156, width: 38, height: 24)

    @Test func hangsBelowTheIconOnTheActiveScreen() throws {
        let anchor = try #require(PanelAnchor(icon: icon, pointer: CGPoint(x: 2919, y: 1168), screens: [left, right]))
        #expect(anchor.screen == right)
        #expect(anchor.frame(width: 372, height: 300) == CGRect(x: 2566, y: 852, width: 372, height: 300))
        #expect(anchor.maxHeight == 1044)
    }

    @Test func hangsBelowThePointerOnAnotherScreen() throws {
        let anchor = try #require(PanelAnchor(icon: icon, pointer: CGPoint(x: 1036, y: 964), screens: [left, right]))
        #expect(anchor.screen == left)
        #expect(anchor.frame(width: 372, height: 300) == CGRect(x: 683, y: 641, width: 372, height: 300))
    }

    @Test func staysOnTheScreenNearItsEdges() throws {
        let atRight = try #require(PanelAnchor(icon: icon, pointer: CGPoint(x: 1505, y: 964), screens: [left, right]))
        #expect(atRight.frame(width: 372, height: 300).maxX == 1504)
        let atLeft = try #require(PanelAnchor(icon: icon, pointer: CGPoint(x: 40, y: 964), screens: [left, right]))
        #expect(atLeft.frame(width: 372, height: 300).minX == 0)
    }

    @Test func pointerInThePanelKeepsTheIconAsAnchor() throws {
        let anchor = try #require(PanelAnchor(icon: icon, pointer: CGPoint(x: 2700, y: 900), screens: [left, right]))
        #expect(anchor.frame(width: 372, height: 300).maxX == 2938)
    }

    @Test func noScreensMeansNoAnchor() {
        #expect(PanelAnchor(icon: icon, pointer: .zero, screens: []) == nil)
    }
}

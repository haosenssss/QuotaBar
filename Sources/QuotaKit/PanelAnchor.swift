import Foundation

/// Where the panel hangs. macOS shows a copy of the icon on every screen but only knows the
/// position of the one on the active screen, so on the others the pointer stands in for it.
struct PanelAnchor: Equatable {
    struct Screen: Equatable {
        let frame: CGRect
        let visibleFrame: CGRect
    }

    static let gap: CGFloat = 4
    static let margin: CGFloat = 8

    let screen: Screen
    private let right: CGFloat
    private let bottom: CGFloat

    init?(icon: CGRect, pointer: CGPoint, screens: [Screen]) {
        let pointed = screens.first { $0.frame.contains(pointer) }
        let isPointingAtACopy = pointed.map { pointer.y >= $0.visibleFrame.maxY && !icon.contains(pointer) } ?? false
        if isPointingAtACopy, let pointed {
            screen = pointed
            right = pointer.x + icon.width / 2
            bottom = pointed.visibleFrame.maxY
            return
        }
        let center = CGPoint(x: icon.midX, y: icon.midY)
        guard let own = screens.first(where: { $0.frame.contains(center) }) ?? screens.first else { return nil }
        screen = own
        right = icon.maxX
        bottom = icon.minY
    }

    var maxHeight: CGFloat { bottom - Self.gap - screen.visibleFrame.minY - Self.margin }

    func frame(width: CGFloat, height: CGFloat) -> CGRect {
        let x = min(right, screen.visibleFrame.maxX - Self.margin) - width
        return CGRect(
            x: max(screen.visibleFrame.minX, x),
            y: bottom - Self.gap - height,
            width: width,
            height: height
        )
    }
}

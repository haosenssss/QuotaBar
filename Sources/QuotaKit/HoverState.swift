import Foundation

/// Decides when the panel is open. The controller owns the timer and reports back with `timerFired`.
struct HoverState: Equatable {
    enum Event { case pointerEntered, pointerLeft, timerFired, iconClicked, dismissed }

    enum Pending {
        case open, close
        var delay: TimeInterval { self == .open ? 0.2 : 0.3 }
    }

    var isOpen = false
    var isPinned = false
    var pending: Pending?

    func after(_ event: Event) -> HoverState {
        switch event {
        case .pointerEntered:
            HoverState(isOpen: isOpen, isPinned: isPinned, pending: isOpen ? nil : .open)
        case .pointerLeft:
            HoverState(isOpen: isOpen, isPinned: isPinned, pending: isOpen && !isPinned ? .close : nil)
        case .timerFired:
            HoverState(isOpen: pending == .open || (isOpen && pending != .close), isPinned: isPinned)
        case .iconClicked:
            isPinned ? HoverState() : HoverState(isOpen: true, isPinned: true)
        case .dismissed:
            HoverState()
        }
    }
}

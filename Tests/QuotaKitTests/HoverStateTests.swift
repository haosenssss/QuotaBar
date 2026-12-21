import Testing
@testable import QuotaKit

private func run(_ events: HoverState.Event...) -> HoverState {
    events.reduce(HoverState()) { $0.after($1) }
}

@Suite("HoverState")
struct HoverStateTests {
    @Test func passingOverTheIconDoesNotOpen() {
        #expect(run(.pointerEntered).pending == .open)
        #expect(!run(.pointerEntered).isOpen)
        #expect(run(.pointerEntered, .pointerLeft) == HoverState())
    }

    @Test func movingIntoThePanelKeepsItOpen() {
        let open = run(.pointerEntered, .timerFired)
        #expect(open.isOpen && !open.isPinned)
        let crossing = open.after(.pointerLeft)
        #expect(crossing.isOpen && crossing.pending == .close)
        #expect(crossing.after(.pointerEntered) == open)
        #expect(crossing.after(.timerFired) == HoverState())
    }

    @Test func clickPinsAndSecondClickCloses() {
        let pinned = run(.pointerEntered, .iconClicked)
        #expect(pinned.isOpen && pinned.isPinned && pinned.pending == nil)
        #expect(pinned.after(.pointerLeft) == pinned)
        #expect(pinned.after(.iconClicked) == HoverState())
        #expect(run(.pointerEntered, .timerFired, .iconClicked).isPinned)
    }

    @Test func dismissAlwaysCloses() {
        #expect(run(.iconClicked, .dismissed) == HoverState())
        #expect(run(.pointerEntered, .dismissed) == HoverState())
    }
}

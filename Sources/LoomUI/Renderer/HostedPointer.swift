import CLoomHost
import Foundation
import LoomCore
#if LOOM_PORTABLE
import LoomUI
#endif

extension Screen {
    var pointerCursorKind: UInt32 { shownCursors.first ?? 0 }

    private var shownCursors: [UInt32] { underPointer.flatMap(\.shownCursors) + [shownCursor ?? nil].compactMap { $0 } }

    var tooltip: (text: String, at: CGPoint, palette: Palette)? {
        if let drag = painter.textDrag, drag.isActive { return (drag.label, placement.apply(drag.pointer), painter.palette) }
        if !isUnderMenu, let tip = tooltips.current(in: runtime.root) { return (tip.text, placement.apply(tip.at), painter.palette) }
        return underPointer.lazy.filter(isNested).compactMap(\.tooltip).first ?? nested.values.lazy.compactMap(\.tooltip).first
    }

    func dismissTooltips() {
        tooltips.dismiss()
        underPointer.forEach { $0.dismissTooltips() }
    }

    func hideTooltips() {
        tooltips.dismiss()
        for child in nested.values { child.hideTooltips() }
    }

    func isNested(_ screen: Screen) -> Bool { screen.hostElement.map { nested[Painter.source($0)] === screen } == true }

    var underPointer: [Screen] { [hoveredChild].compactMap { $0 } + hoveredHolders }

    var screensToExit: [Screen] {
        guard let lastInputPath else { return underPointer }
        let current = underPointer
        return current + lastInputPath.filter { old in !current.contains { $0 === old } }
    }

    func forget(_ screens: [Screen]) {
        lastInputPath?.removeAll { old in screens.contains { $0 === old } }
        if screens.contains(where: { $0 === hoveredChild }) { hoveredChild = nil }
        hoveredHolders.removeAll { holder in screens.contains { $0 === holder } }
    }

    func holders(of child: Screen) -> [Screen] { sequence(first: child) { $0.holdingScreen?() }.dropFirst().filter(isNested) }

    func enterChild(_ child: Screen, at p: CGPoint) {
        let front = lastInputPath == nil ? hoveredChild : lastInputPath?.first
        let holders = holders(of: child), changed = hoveredChild !== child || front !== child
        exitChildren(at: p) { screen in screen !== child && !holders.contains { $0 === screen } }
        if changed { hover(nil, leavingAt: p) }
        (hoveredChild, hoveredHolders, childPointer) = (child, holders, p)
        if let front, holders.contains(where: { $0 === front }) { front.stopInput(at: front.local(p), whileScrolling: holdsWheel(front, at: p)) }
    }

    func hoverAround(_ p: CGPoint, cause: LoomHoverHandler.Cause? = .move) {
        for holder in hoveredHolders { holder.hover(holder.local(p), cause: cause, redraws: false) }
    }

    func lookAgain(at p: CGPoint?) {
        stirred = false
        let child = p.flatMap { self.child($0) }, holders = child.map(self.holders) ?? []
        if child !== hoveredChild || !holders.elementsEqual(hoveredHolders, by: ===) {
            let previous = underPointer
            if lastInputPath == nil { lastInputPath = previous }
            for old in previous where old !== child && (old === hoveredChild || !holders.contains(where: { $0 === old })) {
                old.lookAgain(at: nil)
            }
            (hoveredChild, hoveredHolders) = (child, holders)
        }
        if let child, let p {
            childPointer = p
            child.lookAgain(at: child.local(p))
            hoverAround(p, cause: nil)
        }
        hover(child == nil ? p : nil, cause: nil, redraws: false)
    }

    private var aimsTooltip: Bool { tooltips.isAimed || hoveredChild?.aimsTooltip == true }

    var isUnderMenu: Bool {
        #if LOOM_PORTABLE
        LoomMenuPresenter.isShown && hostingView.map(LoomMenuWindow.holds) != true
        #else
        false
        #endif
    }

    private var isTooltipTaken: Bool {
        if isUnderMenu { return true }
        guard let parent, let place = parent.hoveredHolders.firstIndex(where: { $0 === self }) else { return false }
        return parent.underPointer.prefix(place + 1).contains(where: \.aimsTooltip)
    }

    var showsTooltip: Bool { !isTooltipTaken && painter.pressed == nil && gestures.drag?.active != true && painter.reorder?.drag.isActive != true && painter.textDrag?.isActive != true }

    func aimTooltip(at p: CGPoint?) {
        let point = RenderWindows.isActive && showsTooltip ? p : nil
        let tip = point.flatMap { hit($0) { !$0.style.tooltip.isEmpty } }
        tooltips.aim(at: tip?.element ?? point.flatMap(hostTooltip), p)
        if pointerChangesPicture { loom_host_redraw() }
    }

    func exitChildren(at point: CGPoint?, where leaves: (Screen) -> Bool = { _ in true }) {
        let left = screensToExit.filter(leaves)
        lastInputPath = nil
        forget(left)
        for child in left {
            if let point, let host = child.hostElement, LoomLazyAnchor.isAttached(host, in: runtime) {
                child.exit(at: child.local(point), whileScrolling: holdsWheel(child, at: point))
            } else {
                child.exit()
            }
        }
    }

    public func exit(at point: CGPoint? = nil, whileScrolling: Bool = false) {
        stopInput(at: point, whileScrolling: whileScrolling)
        hover(nil, leavingAt: point)
    }

    private func stopInput(at point: CGPoint?, whileScrolling: Bool) {
        exitChildren(at: point)
        if !whileScrolling {
            endScrollRoute(.cancelled)
            scrollRouter.reset()
            titleWheel = TitleWheel()
            endRustWheel(16)
            painter.swipes.lift(cancelled: true)
        }
        painter.presses.track(inside: false, at: clock.now)
        painter.leftPress = painter.pressed
        painter.ripples.end(at: clock.now)
    }

    func hoverAfterScroll(_ p: CGPoint) {
        if usesWheelFrames, nested.isEmpty, hoveredChild == nil {
            if parent?.hoveredHolders.contains(where: { $0 === self }) == true { parent?.movesUnderPointer = true }
            return followCursor(p, scrolling: true)
        }
        parent?.movesUnderPointer = true
        stirred = false
        if frameRoot?.drawing != true { drawnPlaces.2 = nil }
        if let parent, parent.hoveredChild !== self { return parent.pressedChild == nil && parent.hoveredHolders.contains { $0 === self } ? hover(p) : () }
        if let child = child(p) {
            #if LOOM_PORTABLE && !os(Android)
            if drawsRustPage { _ = hostedPage?.settle() }
            #endif
            enterChild(child, at: p)
            let moved = movesUnderPointer
            child.hoverAfterScroll(child.local(p))
            movesUnderPointer = moved
            hoverAround(p, cause: .content)
        } else {
            exitChildren(at: p)
            hover(p)
        }
    }

    func pressSecondary(at p: CGPoint) {
        if !usesSecondary(at: p) { passSecondary() }
    }

    public func opensMenu(at p: CGPoint) -> Bool? {
        menuPoint = p
        return usesSecondary(at: p)
    }

    private func usesSecondary(at p: CGPoint) -> Bool {
        guard menu(p) else { return false }
        parent?.underPointer.filter { $0 !== self }.forEach { $0.painter.selection = nil }
        return true
    }
}

extension Screen {
    public func scrollsContent(at p: CGPoint, wheel: Bool = false) -> Bool {
        hit(p) { $0.scrollsContent && (!wheel || $0.kind == .scroll || !$0.isPager && (!$0.style.stripWheel || $0.style.stripPassesWheel)) } != nil
    }

    public func scrolls(at p: CGPoint, isInScroll: Bool = false) -> Bool {
        if runtime.hasSwallowsScroll, let top = hit(p, { _ in true })?.element, sequence(first: top, next: \.parent).contains(where: { $0.style.swallowsScroll }) { return false }
        if let e = hit(p, Field.takes)?.element, !e.style.disabled {
            if e.kind == .tokenField && e.maxScrollOffset > 0 { return true }
            if let field = painter.field, field.element === e, Field.multiline(e), FieldLayout(e, type, field: field, texts: painter.texts).overflow > 0 { return true }
        }
        if hit(p, { $0.kind == .slider && $0.style.vertical && Self.interactive($0) }) != nil { return false }
        let scroll = isInScroll || scrollsContent(at: p, wheel: true)
        return child(p).map { $0.scrolls(at: $0.local(p), isInScroll: scroll) } ?? scroll
    }

    public func fingerReach(at p: CGPoint, isInScroll: Bool) -> LoomFingerReach {
        if showsMenu { return .scrolls }
        if let child = child(p) { return child.fingerReach(at: child.local(p), isInScroll: isInScroll || scrollsContent(at: p)) }
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage, let hostedPage {
            if !document.uses(.onMove), let reach = hostedPage.fingerReach(at: p, isInScroll: isInScroll) { return reach }
            wakeHostedPage()
        }
        #endif
        return LoomFingerReach(isInScroll: isInScroll, isInteractive: Self.interactive) { hit(p, $0)?.element }
    }

    public func liftHeldRow() {
        if let pressedChild { return pressedChild.liftHeldRow() }
        guard let reorder, reorder.drag.hold, !reorder.drag.isActive, reorder.drag.finishHold() else { return }
        reorder.cancelHold?()
        if liftRow(reorder), rustHoldsRow {
            let p = gestures.pressedPoint
            hostedPointer([[.int(12), .double(p.x), .double(p.y), .bool(true)]], at: p, modifiers: 0)
        }
    }
}

import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    func press(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        guard viewport != nil else { return false }
        switch event.eventKind {
        case .primaryDown:
            takeFocus()
            if composition != nil, inputMethodTakes(event) { return true }
            unmark()
            beginSelecting(event, at: point)
            return true
        case .primaryDragged:
            if let pending = pendingDrag {
                let start = location(of: pending.event)
                if hypot(point.x - start.x, point.y - start.y) >= 3 {
                    pendingDrag = nil
                    beginTextDrag(range: pending.range, event: pending.event)
                }
                return true
            }
            guard let origin = dragOrigin else { return true }
            scrollEnclosingView(toward: event)
            autoscrollWithinBounds(toward: point)
            keepAutoscrolling(event, outside: !isVisible(point))
            extendSelection(from: origin, to: point)
            return true
        case .primaryUp:
            if composition != nil { _ = inputMethodTakes(event) }
            if let pending = pendingDrag {
                pendingDrag = nil
                pendingUpstream = hitIsUpstream(location(of: pending.event), pending.index)
                moveHead(to: pending.index, extending: false)
            }
            stopAutoscrolling()
            dragOrigin = nil
            return true
        default:
            return false
        }
    }

    private func beginSelecting(_ event: LoomInputEvent, at point: CGPoint) {
        let index = self.index(at: point)
        let extending = event.eventModifiers.contains(.shift)
        switch event.clickCount {
        case 2:
            dragGranularity = .word
            let word = wordRange(at: characterIndex(at: point))
            dragOrigin = word
            setSelection(word, user: true)
        case 3...:
            dragGranularity = .paragraph
            let paragraph = paragraphRange(at: index)
            dragOrigin = paragraph
            setSelection(paragraph, user: true)
        default:
            dragGranularity = .character
            if !extending, pointInSelection(point) {
                pendingDrag = (event, selection, index)
                dragOrigin = nil
                return
            }
            dragOrigin = NSRange(location: extending ? anchor : index, length: 0)
            if !extending { pendingUpstream = hitIsUpstream(point, index) }
            moveHead(to: index, extending: extending)
        }
    }

    private func extendSelection(from origin: NSRange, to point: CGPoint) {
        let index = self.index(at: point)
        let target: NSRange
        switch dragGranularity {
        case .character: target = NSRange(location: index, length: 0)
        case .word: target = wordRange(at: characterIndex(at: point))
        case .paragraph: target = paragraphRange(at: index)
        }
        let start = min(origin.location, target.location)
        let end = max(NSMaxRange(origin), NSMaxRange(target))
        (anchor, head) = target.location < origin.location ? (end, start) : (start, end)
        applySelectionFilter(from: origin)
        goalX = nil
        closeUndoGroup()
        updateTypingAttributes()
        selectionDidChange()
    }

    func stopAutoscrolling() {
        autoscrollEvent = nil
        autoscrollTimer?.invalidate()
        autoscrollTimer = nil
    }

    func keepAutoscrolling(_ event: LoomInputEvent, outside: Bool) {
        guard outside else { return stopAutoscrolling() }
        autoscrollEvent = event
        guard autoscrollTimer == nil else { return }
        let timer = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in
            guard let self, self.viewport != nil, let event = self.autoscrollEvent, self.dragOrigin != nil else {
                self?.stopAutoscrolling()
                return
            }
            _ = self.press(event, at: self.location(of: event))
        }
        RunLoop.main.add(timer, forMode: .common)
        autoscrollTimer = timer
    }

    func setFocused(_ value: Bool) {
        let changed = focused != value
        focused = value
        if changed { onFocusChange?(value) }
        restartBlink()
        refreshSelection()
    }
}

import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    enum WheelGesture {
        case owned
        case passed
    }

    var textOriginY: CGFloat {
        textInset.height - (scrollsWithinBounds ? scrollOffset : 0)
    }

    public var maximumScrollOffset: CGFloat {
        guard scrollsWithinBounds, let viewport else { return 0 }
        return max(0, contentSize.height - viewport.height)
    }

    public func scroll(to offset: CGFloat) {
        stopBounce()
        setScrollOffset(min(max(0, offset), maximumScrollOffset))
    }

    func setScrollOffset(_ value: CGFloat) {
        guard value != scrollOffset else { return }
        scrollOffset = value
        reportAttachmentFrames()
        refresh()
        onScrollOffsetChange?(value)
    }

    func clampScrollOffset() {
        guard bounceTimer == nil else { return }
        let target = loomRustControls
            ? CGFloat(loom_scroll_clamped(scrollOffset, maximumScrollOffset))
            : min(max(0, scrollOffset), maximumScrollOffset)
        setScrollOffset(target)
    }

    public func revealCaret() {
        guard viewport != nil else { return }
        let rect = caretRect(at: head)
        if let revealHandler, revealHandler(rect) { return }
        if scrollsWithinBounds { return revealWithinBounds(rect) }
        revealInEnclosingView(rect)
    }

    func revealWithinBounds(_ rect: CGRect) {
        guard let viewport else { return }
        if rect.minY < 0 {
            scroll(to: scrollOffset + rect.minY)
        } else if rect.maxY > viewport.height {
            scroll(to: scrollOffset + min(rect.maxY - viewport.height, rect.minY))
        }
    }

    func autoscrollWithinBounds(toward point: CGPoint) {
        guard scrollsWithinBounds, let viewport else { return }
        let past = CGFloat(loom_wheel_autoscroll(true, maximumScrollOffset, point.y, 0, viewport.height))
        if past != 0 { scroll(to: scrollOffset + min(24, max(-24, past))) }
    }

    func handleScrollWheel(_ event: LoomInputEvent) -> Bool {
        guard scrollsWithinBounds else { return false }
        let legacy = event.eventPhase.isEmpty && event.eventMomentum.isEmpty
        let begins = event.eventPhase.contains(.began) || event.eventPhase.contains(.mayBegin)
        let maximum = maximumScrollOffset
        if legacy {
            let delta = event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : lines.lineHeight(typingAttributes))
            let target = min(max(0, scrollOffset - delta), maximum)
            guard target != scrollOffset else { return false }
            scroll(to: target)
            return true
        }
        if begins { wheelGesture = maximum > 0 ? .owned : .passed }
        guard wheelGesture == .owned else { return false }
        let delta = event.scrollingDeltaY
        if event.eventMomentum.isEmpty {
            stopBounce()
            let proposed = scrollOffset - delta
            if proposed >= 0, proposed <= maximum {
                setScrollOffset(proposed)
            } else {
                let overshoot = scrollOffset < 0 ? -scrollOffset : max(0, scrollOffset - maximum)
                setScrollOffset(scrollOffset - delta * 0.5 / (1 + overshoot / 40))
            }
        } else if bounceTimer == nil, scrollOffset >= 0, scrollOffset <= maximum {
            setScrollOffset(min(max(0, scrollOffset - delta), maximum))
        }
        let finished = event.eventPhase.contains(.ended) || event.eventPhase.contains(.cancelled) || event.eventMomentum.contains(.ended) || event.eventMomentum.contains(.cancelled)
        if finished { bounceBack() }
        return true
    }

    func bounceBack() {
        let target: CGFloat
        if loomRustControls {
            let recovered = loom_wheel_release(scrollOffset, maximumScrollOffset, 0)
            guard recovered.isFinite else { return }
            target = CGFloat(recovered)
        } else {
            target = min(max(0, scrollOffset), maximumScrollOffset)
        }
        guard target != scrollOffset else { return }
        stopBounce()
        let from = scrollOffset
        let start = ProcessInfo.processInfo.systemUptime
        let duration = scrollBounceDuration
        guard duration > 0 else { return setScrollOffset(target) }
        bounceTimer = startTimer(interval: 1.0 / 60) { editor in
            let progress = min(1, (ProcessInfo.processInfo.systemUptime - start) / duration)
            let eased = 1 - pow(1 - progress, 3)
            editor.setScrollOffset(from + (target - from) * CGFloat(eased))
            if progress >= 1 { editor.stopBounce() }
        }
    }

    func stopBounce() {
        bounceTimer?.invalidate()
        bounceTimer = nil
    }
}

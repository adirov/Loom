import CLoomHost
import Foundation
import LoomCore

extension Screen {
    func segmentFrames(of e: Element) -> [CGRect] { painter.segmentFrames(of: e) }

    func pressGlass(_ e: Element, _ p: CGPoint) {
        guard painter.glass.enabled, ![.segments, .chart, .chartLegend].contains(e.kind), case let .glass(target) = LoomGlassTouchPlan.answer(to: e),
              let local = local(p, in: target) else { return }
        let id = ObjectIdentifier(target)
        if let held = painter.swells[id], held.element === target {
            held.press.press(at: local, time: GlassClock.now())
        } else {
            painter.swells[id] = PressGlass(target, at: local)
        }
        pressingGlass = target
        loom_host_redraw()
    }

    func liftStep(_ e: Element) {
        guard painter.glass.enabled, e.kind == .stepSlider, !e.style.disabled, !e.style.vertical else { return }
        lens(e).lift(true, rest: LoomStepSliderGeometry.thumbSize, lifted: LoomStepSliderGeometry.liftedThumbSize)
        stepping = e
    }

    func lens(_ e: Element) -> LensGlass {
        let id = ObjectIdentifier(e)
        if let held = painter.lenses[id], held.element === e { return held }
        let made = LensGlass(e)
        painter.lenses[id] = made
        return made
    }

    func dragGlass(_ p: CGPoint) -> Bool {
        if let e = segmenting, let control = painter.glassControl(e), let at = local(p, in: e) {
            control.drag(at)
            return true
        }
        if let e = pressingGlass, let held = painter.swells[ObjectIdentifier(e)], let at = local(p, in: e) {
            held.press.drag(to: at, time: GlassClock.now())
            loom_host_redraw()
        }
        dragToggle(p)
        return false
    }

    func releaseGlass(_ p: CGPoint, modifiers: UInt32) -> Bool {
        if let e = pressingGlass, let held = painter.swells[ObjectIdentifier(e)] {
            held.press.endPress(at: local(p, in: e) ?? held.press.pointer, time: GlassClock.now())
        }
        pressingGlass = nil
        if let e = segmenting {
            segmenting = nil
            if let control = painter.glassControl(e), let at = local(p, in: e), let index = control.release(at) {
                pick(e, index)
            }
            return true
        }
        if let e = stepping {
            stepping = nil
            painter.lenses[ObjectIdentifier(e)]?.lift(false, rest: LoomStepSliderGeometry.thumbSize, lifted: LoomStepSliderGeometry.liftedThumbSize)
        }
        return releaseToggle(p, modifiers: modifiers)
    }

    func cancelGlass() {
        for child in nested.values { child.cancelGlass() }
        if let e = pressingGlass, let held = painter.swells[ObjectIdentifier(e)] {
            held.press.endPress(at: held.press.pointer, time: GlassClock.now())
        }
        if let e = segmenting { painter.glassControl(e)?.cancel() }
        if let e = stepping {
            painter.lenses[ObjectIdentifier(e)]?.lift(false, rest: LoomStepSliderGeometry.thumbSize, lifted: LoomStepSliderGeometry.liftedThumbSize)
        }
        if painter.toggleDrag?.motion.isDragged == true { painter.pressed = nil }
        let dropped = dropToggle()
        if pressingGlass != nil || segmenting != nil || stepping != nil || dropped { loom_host_redraw() }
        pressingGlass = nil
        segmenting = nil
        stepping = nil
    }

    func hoverSegments(_ p: CGPoint?, top: Element?) -> Bool {
        guard painter.glass.enabled else { return false }
        var changed = false
        let next = top.flatMap { painter.glassControl($0) == nil ? nil : $0 }
        if let old = hoveredSegments, old !== next, painter.glassControl(old)?.hover(nil) == true { changed = true }
        hoveredSegments = next
        if let next, let p, let at = local(p, in: next), painter.glassControl(next)?.hover(at) == true { changed = true }
        return changed
    }
}

import CLoomBridge
import LoomCore
import LoomCoreAnimationCA

final class LoomLift {
    let host: LoomRaisedView
    var plate: CALayer { host.content }
    let content = CALayer(), shape = CAShapeLayer()

    init(host: LoomRaisedView) {
        self.host = host
        let still: [String: CAAction] = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull(), "backgroundColor": NSNull(), "path": NSNull(), "mask": NSNull()]
        for layer in [plate, content, shape] { layer.anchorPoint = .zero; layer.actions = still }
        plate.addSublayer(content)
        plate.mask = shape
    }

    func move(to target: CGPoint, curve: LoomCurve?, key: String) {
        let offset = ReorderLiftMath.displacement(from: plate.position, to: target)
        guard offset != .zero else { return }
        plate.position = target
        let animation = curve?.animation(keyPath: "position", from: NSValue(point: offset), to: NSValue(point: .zero), additive: true)
        if let animation { plate.add(animation, forKey: key) }
        for view in host.subviews {
            view.setFrameOrigin(ReorderLiftMath.shiftedOrigin(view.frame.origin, by: offset))
            if let animation {
                if view.layer == nil { view.wantsLayer = true }
                view.layer?.add(animation, forKey: key)
            }
        }
    }

    var plateFrame: CGRect {
        get { plate.frame }
        set {
            if plate.frame != newValue { plate.frame = newValue }
            let inner = CGRect(origin: .zero, size: newValue.size)
            if content.frame != inner { content.frame = inner }
            if shape.frame != inner { shape.frame = inner }
        }
    }

}

final class LoomReorder: RowDrag {
    var holding: DispatchWorkItem?, sliding = false
    var lift: LoomLift?, gap: CALayer?, plate: Plate<CGColor>?

    var hole: Int { drag.hole }
    var landing: Bool { drag.isLanding }
    var commands: LoomRowState { loom_row_state(drag.phase.rawValue, drag.from, drag.hole) }
}

extension LoomView {
    public var isReordering: Bool { reorder != nil || rustPage?.observe([.string("reordering")])?.firstFlag == true }

    func reorderItem(at p: CGPoint) -> (loop: Element, row: Element)? {
        RowDrag.row(isInteractive: isInteractive) { hit(runtime.root, p, $0)?.0 }
    }

    func moveRange(_ fe: Element, around index: Int) -> ClosedRange<Int>? { fe.movableRange(around: index) }

    func slotRect(_ group: Element) -> CGRect? { ReorderLiftMath.unionSlotRect(group.layoutChildren.map(frameInRoot)) }

    func reorderMouseDown(_ p: CGPoint) {
        reorder?.holding?.cancel(); reorder = nil
        guard let (loop, row) = reorderItem(at: p), let rect = slotRect(row), let r = LoomReorder(loop, row, in: runtime, down: p, slot: rect) else { return }
        reorder = r
        guard r.drag.hold else { return }
        let item = DispatchWorkItem { [weak self, weak r] in
            guard let self, let r, loomRustControls ? loom_row_timer(self.reorder === r, r.drag.phase.rawValue) : self.reorder === r && !r.drag.isActive else { return }
            r.holding = nil
            guard r.drag.finishHold(), self.beginReorder(r) else { self.reorder = nil; return }
            self.cancelPressForReorder()
        }
        r.holding = item
        LoomView.scheduleLongPressWork(LoomView.longPressDelay, item)
    }

    func reorderMouseDragged(_ p: CGPoint) -> Bool {
        guard let r = reorder else { return false }
        let command: UInt8 = loomRustControls ? r.commands.drag : r.landing ? 0 : r.drag.isActive ? 2 : 1
        guard command != 0 else { return false }
        if command == 1 {
            guard r.drag.startsLift(at: p) else { return false }
            guard beginReorder(r) else { reorder = nil; return false }
            return true
        }
        autoscrollReorder(r, p); followReorder(r, p); updateHole(r, p)
        return true
    }

    func reorderMouseUp() -> Bool {
        guard let r = reorder else { return false }
        switch loomRustControls ? r.commands.release : r.drag.phase == .dragging ? 1 : r.landing ? 2 : 0 {
        case 1: dropReorder(r); return true
        case 2: return true
        default: r.holding?.cancel(); reorder = nil; return false
        }
    }

    private func beginReorder(_ r: LoomReorder) -> Bool {
        guard let rect = slotRect(r.row), r.lift(at: rect.origin) else { return false }
        drawForItself(r.row)
        let lift = LoomLift(host: raisedLayerHost(forLift: true))
        (lift.plateFrame, r.lift) = (rect, lift)
        addSubview(lift.host)
        (renderer.lifted, renderer.liftHost) = (r.row, lift.content)
        LoomPresentationPlan.markForRender(r.row)
        updateForReorder(animation: 0, curve: nil)
        return true
    }

    private func placeLiftedNatives(_ r: LoomReorder) {
        guard let lift = r.lift else { return }
        r.row.forEachDescendant { d in
            guard let control = nativeControl(for: d), let l = rustPage?.isLive == true ? rustPage?.place(of: d) : d.renderObject as? CALayer, l.superlayer != nil else { return }
            let v = control.view
            if v.superview !== lift.host { lift.host.addSubview(v) }
            let frame = control.frame(for: l.convert(l.bounds, to: lift.host.layer))
            if v.frame != frame { v.frame = frame }
        }
    }

    private func contentOrigin(_ container: Element) -> CGPoint {
        if loomRustControls, let origin = rustPage?.rowContent(container) { return origin }
        var o = frameInRoot(container).origin
        if container.kind.isScroll { o = ReorderLiftMath.shiftedOrigin(o, by: container.scrollOffset) }
        return o
    }

    private func followReorder(_ r: LoomReorder, _ p: CGPoint) {
        guard let lift = r.lift else { return }
        let contentStart = r.drag.grid ? nil : r.scroll.map { [horizontal = r.drag.horizontal] s in
            if loomRustControls { return CGFloat(loom_row_start(horizontal, .init(CGRect(origin: contentOrigin(s), size: .zero)), 0, 0)) }
            let frame = frameInRoot(s), offset = s.scrollOffset
            return horizontal ? frame.minX - offset.x : frame.minY - offset.y
        }
        let target = r.drag.position(at: p, from: lift.plate.position, contentStart: contentStart)
        guard target != lift.plate.position else { return }
        lift.move(to: target, curve: r.drag.springsToPointer() ? RowDrag.followCurve : nil, key: "loom.reorder.follow")
    }

    private func autoscrollReorder(_ r: LoomReorder, _ p: CGPoint) {
        guard let s = r.scroll else { return }
        let distance = r.drag.autoscroll(at: p, in: frameInRoot(s))
        guard distance != 0 else { return }
        if r.drag.horizontal { scroll(s, byX: distance) } else { scroll(s, by: distance) }
    }

    private func updateHole(_ r: LoomReorder, _ p: CGPoint) {
        let origin = contentOrigin(r.container)
        guard let index = r.hole(at: CGPoint(x: p.x - origin.x, y: p.y - origin.y)), r.moveHole(to: index) else { return }
        r.sliding = true
        updateForReorder(animation: r.slideCurve.duration, curve: r.slideCurve)
        r.sliding = false
        guard let slot = slotRect(r.row) else { return }
        styleLift(r, slot: slot, animated: true)
        placeGap(r, slot: slot, animated: true)
    }

    private func dropReorder(_ r: LoomReorder) {
        guard let lift = r.lift, let dest = slotRect(r.row) else { cancelReorder(revert: false); return }
        r.land()
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak self, weak r] in
            guard let self = self, let r = r, self.reorder === r else { return }
            self.landReorder(r, emit: true)
        }
        lift.move(to: dest.origin, curve: r.slideCurve, key: "loom.reorder.drop")
        LoomLayerTransaction.commit()
    }

    func landReorder(_ r: LoomReorder, emit: Bool) {
        (reorder, renderer.lifted, renderer.liftHost) = (nil, nil, nil)
        LoomLayerTransaction.begin(animated: false)
        r.gap?.removeFromSuperlayer(); r.gap = nil
        if let lift = r.lift {
            for v in lift.host.subviews {
                v.layer?.removeAnimation(forKey: "loom.reorder.follow")
                v.layer?.removeAnimation(forKey: "loom.reorder.drop")
                let f = convert(v.frame, from: lift.host)
                addSubview(v, positioned: .below, relativeTo: lift.host)
                v.frame = f
            }
        }
        LoomPresentationPlan.markForRender(r.row)
        LoomLayerTransaction.commit()
        updateForReorder(animation: 0, curve: nil)
        r.lift?.host.removeFromSuperview(); r.lift = nil
        r.finish(emit: emit)
    }

    func cancelReorder(revert: Bool) {
        guard let r = reorder else { return }
        let command: UInt8 = loomRustControls ? r.commands.cancel : !r.drag.isActive ? 0 : r.drag.hasMoved ? 2 : 1
        guard command != 0 else { r.holding?.cancel(); reorder = nil; return }
        r.lift?.plate.removeAllAnimations()
        if revert, command == 2 { _ = r.moveHole(to: r.drag.from) }
        landReorder(r, emit: false)
    }

    func syncReorder() {
        guard let r = reorder else { return }
        let fate = r.fate(isBusy: isBusy(r.row))
        guard fate == .goesOn else { return cancelReorder(revert: fate == .reverts) }
        guard r.drag.isActive else { return }
        if let lift = r.lift, lift.host.frame != bounds { lift.host.frame = bounds }
        placeLiftedNatives(r)
        guard !r.sliding, let slot = slotRect(r.row) else { return }
        r.plate = r.plate(otherwise: theme.color(nil, default: "background")) { theme.colorOrNil($0) }
        styleLift(r, slot: slot, animated: false)
        placeGap(r, slot: slot, animated: false)
    }

    private func styleLift(_ r: LoomReorder, slot: CGRect, animated: Bool) {
        guard let lift = r.lift else { return }
        let plate = lift.plate
        if plate.backgroundColor != r.plate?.color { plate.backgroundColor = r.plate?.color }
        let card = r.plate == nil ? nil : r.roundedCard
        let path = card.map { card in
            let frame = frameInRoot(card).offsetBy(dx: -slot.minX, dy: -slot.minY), radius = loomRustControls ? CGFloat(loom_row_corner(card.style.cornerRadius, frame.width, frame.height)) : min(card.style.cornerRadius, frame.width / 2, frame.height / 2)
            return CGPath(roundedRect: frame, cornerWidth: radius, cornerHeight: radius, transform: nil)
        } ?? CGPath(rect: plate.bounds, transform: nil)
        guard lift.shape.path != path else { return }
        if animated, let old = lift.shape.presentation()?.path ?? lift.shape.path {
            lift.shape.add(RowDrag.cornersCurve.animation(keyPath: "path", from: old, to: path), forKey: "loom.reorder.corners")
        }
        lift.shape.path = path
    }

    private func placeGap(_ r: LoomReorder, slot: CGRect, animated: Bool) {
        guard let (card, color) = r.plate?.gap,
              let host = rustPage?.isLive == true ? rustPage?.layers(of: [card])[ObjectIdentifier(card)]?.first : card.renderObject as? CALayer else {
            r.gap?.removeFromSuperlayer(); r.gap = nil; return
        }
        let gap: CALayer
        if let g = r.gap, g.superlayer === host { gap = g }
        else {
            r.gap?.removeFromSuperlayer()
            gap = CALayer()
            gap.actions = ["bounds": NSNull(), "position": NSNull(), "backgroundColor": NSNull()]
            gap.anchorPoint = .zero
            host.insertSublayer(gap, at: 0)
            (r.gap, renderer.reorderGap) = (gap, gap)
        }
        if gap.backgroundColor != color { gap.backgroundColor = color }
        let frame = host.convert(slot, from: content), old = gap.frame
        guard old != frame else { return }
        gap.frame = frame
        if loomRustControls ? loom_row_gap(animated, .init(old), .init(frame)) : animated && old.size == frame.size {
            renderer.slideAdditively(gap, from: old.origin, to: frame.origin, curve: r.slideCurve)
        }
    }

    func reorderActions(for e: Element) -> (group: Element, actions: [ReorderMove.Action])? {
        guard reorder == nil, let (fe, group) = e.reorderableRow, let index = fe.reorderIndex(of: group), let range = moveRange(fe, around: index) else { return nil }
        let horizontal = group.layoutChildren.first?.layoutParent?.rowLineIsHorizontal ?? false
        let actions = ReorderMove.actions(from: index, in: range, horizontal: horizontal) { runtime.environment?.localized($0) }
        return (group, actions)
    }

    func accessibilityMove(_ group: Element, by offset: Int) -> Bool {
        guard reorder == nil, let fe = group.parent, fe.kind == .forEach, fe.style.onMove != nil, let from = fe.reorderIndex(of: group) else { return false }
        guard let range = moveRange(fe, around: from), let to = ReorderMove.destination(from: from, by: offset, in: range),
              runtime.moveRow(fe, from: from, to: to) else { return false }
        updateForReorder(animation: 0, curve: nil)
        runtime.performMove(fe, from: from, to: to)
        postLayoutChange()
        return true
    }
}

import Foundation
import LoomCore

final class StepThumb {
    public let element: Element
    var state = LoomStepSliderState()
    var waiting: (index: Int, cancel: () -> Void)?
    var lens = ThumbLens()

    init(_ element: Element) { self.element = element }

    deinit { stopWaiting() }

    func stopWaiting() { waiting?.cancel(); waiting = nil }
}

extension Screen {
    private func stepThumb(_ e: Element) -> StepThumb {
        if let thumb = painter.stepThumbs[ObjectIdentifier(e)] { return thumb }
        let thumb = StepThumb(e)
        _ = thumb.state.show(currentValue(e.style), count: e.style.stepCount, changed: false, at: clock.now)
        painter.stepThumbs[ObjectIdentifier(e)] = thumb
        return thumb
    }

    func shownStep(_ e: Element) -> Int {
        let value = painter.stepThumbs[ObjectIdentifier(e)].map { Double($0.state.target) } ?? currentValue(e.style)
        return LoomStepSliderGeometry.index(of: value, count: e.style.stepCount)
    }

    func slideStep(_ e: Element, to local: CGPoint) {
        let thumb = stepThumb(e), track = painter.track(e)
        if thumb.state.drag(toX: local.x, in: track) { return moveLens(thumb) }
        guard let from = thumb.state.press(at: local, in: track, lifts: painter.glass.enabled, reduceMotion: reducesMotion, time: clock.now) else { return }
        thumb.stopWaiting()
        moveLens(thumb, from: from)
    }

    private func moveLens(_ thumb: StepThumb, from position: CGFloat? = nil) {
        switch thumb.state.lens(installed: thumb.lens.isInstalled, reduceMotion: reducesMotion, enabled: painter.glass.enabled) {
        case .unchanged: break
        case .remove: thumb.lens = ThumbLens()
        case .update:
            let track = painter.track(thumb.element)
            thumb.lens.aim(thumb.state.lensPose(in: track, from: position.map(track.thumbRect)), LoomStepSliderMotion.fade, animated: position != nil, at: clock.now)
        }
    }

    func releaseStep(_ e: Element) {
        guard !e.style.disabled, !isBusy(e) else { return painter.stepThumbs[ObjectIdentifier(e)] = nil }
        guard let thumb = painter.stepThumbs[ObjectIdentifier(e)], let release = thumb.state.release(reduceMotion: reducesMotion, time: clock.now) else { return }
        moveLens(thumb, from: release.from)
        guard release.changes, !drawsRustPage else { return }
        thumb.waiting = (release.index, clock.schedule(LoomStepSliderMotion.applyDelay) { [weak self, weak thumb] in
            if let self, let thumb { self.report(thumb) }
        })
    }

    private func report(_ thumb: StepThumb) {
        guard let index = thumb.waiting?.index else { return }
        thumb.stopWaiting()
        guard !thumb.element.style.disabled, LoomLazyAnchor.isAttached(thumb.element, in: runtime) else { return }
        thumb.state.report(index)
        change(thumb.element, .int(index))
    }

    public func reportSteps() {
        if drawsRustPage && document.nodes.contains(where: { $0.kind == .stepSlider }) { hostedPointer([[.int(11)]], at: .zero, modifiers: 0) }
        for thumb in painter.stepThumbs.values { report(thumb) }
        for child in nestedScreens { child.reportSteps() }
    }

    func chooseStep(_ step: Double, in e: Element) {
        let thumb = stepThumb(e)
        guard let index = thumb.state.step(LoomStepSliderGeometry.index(of: step, count: e.style.stepCount) - thumb.state.current) else { return }
        thumb.stopWaiting()
        change(e, .int(index))
    }

    func followSteps(dragged: Element?, at time: Double) {
        for (id, thumb) in painter.stepThumbs {
            let e = thumb.element
            _ = thumb.state.show(currentValue(e.style), count: e.style.stepCount, changed: false, at: time)
            if thumb.lens.isInstalled { moveLens(thumb) }
            let rests = thumb.state.tracking || thumb.waiting == nil && thumb.state.heldUntil == nil && thumb.state.settle(at: time) == nil && thumb.lens.look(at: time) == nil
            if rests && e !== dragged || e.style.disabled || !LoomLazyAnchor.isAttached(e, in: runtime) { painter.stepThumbs[id] = nil }
        }
    }
}

extension Painter {
    private func markers(_ e: Element) -> [TextBlock] {
        LoomStepOption.markers(e.style.markers).map { type.line("A", palette.face(FontSpec(size: $0)), Ink(0, 0, 0)) }
    }

    private func track(_ e: Element, _ markers: [TextBlock]) -> LoomStepSliderGeometry {
        let s = e.style
        return LoomStepSliderGeometry(size: e.frame.size, count: s.stepCount, insets: s.logicalPadding, titled: s.stepsTitled, markerWidths: markers.map(\.size.width), scale: CGFloat(scale))
    }

    func track(_ e: Element) -> LoomStepSliderGeometry { track(e, markers(e)) }

    func steps(_ e: Element, _ canvas: Canvas) {
        let s = e.style, markers = markers(e), track = track(e, markers)
        guard track.count > 0 else { return }
        let width = e.frame.width, mirrored = s.flipsForRightToLeft
        var c = canvas
        if mirrored { c.t = Affine.scale(-1, 1).then(.translation(Double(width), 0)).then(canvas.t) }
        func place(_ r: CGRect) -> CGRect { mirrored ? CGRect(x: width - r.maxX, y: r.minY, width: r.width, height: r.height) : r }
        func write(_ block: TextBlock, _ frame: CGRect, _ ink: Ink, on c: Canvas) {
            let r = place(frame)
            c.text(block, x: Double(r.minX), y: Double(r.minY), width: Double(r.width), align: .start, tint: ink)
        }
        func upright(_ draw: (Canvas) -> Void) {
            let area = c.t.area(CGRect(origin: .zero, size: e.frame.size))
            guard c.t.isMirrored, c.turned(area, { canvas, _ in draw(canvas) }) else { return draw(c) }
        }
        let thumb = stepThumbs[ObjectIdentifier(e)]?.state
        if thumb?.settle(at: time) != nil { again(1.0 / 60) }
        if let end = thumb?.heldUntil { again(max(0, end - time)) }
        let position = thumb?.position(at: time) ?? CGFloat(LoomStepSliderGeometry.index(of: s.value, count: s.stepCount))
        let knob = track.thumbRect(at: position), line = track.lineRect, marks = track.marks
        let colors = LoomStepSliderPalette(s, resolve: palette.ink)
        c.fill(place(CGRect(x: line.minX, y: line.minY, width: knob.midX - line.minX, height: line.height)), colors.accent)
        c.fill(place(CGRect(x: knob.midX, y: line.minY, width: line.maxX - knob.midX, height: line.height)), colors.gray)
        for step in marks { c.fill(place(track.squareRect(step)), colors.card) }
        for step in marks {
            c.fill(place(track.dotRect(step)), Radii(Double(LoomStepSliderGeometry.dot) / 2), LoomStepSliderGeometry.isPassed(step, at: position) ? colors.accent : colors.gray)
        }
        upright { c in
            for (index, block) in markers.enumerated() { write(block, track.markerRect(index, size: block.size), colors.text, on: c) }
            guard s.stepsTitled, track.per > 0 else { return }
            let face = palette.face(FontSpec(size: 12))
            var next = 0
            var previous = CGRect.null
            let options = LoomStepOption.read(s.steps)
            for (step, option) in options.enumerated() where !option.title.isEmpty || !option.image.isEmpty {
                guard step >= next || step == track.count - 1 else { continue }
                next = step + track.titleStride
                let block = type.line(option.title, face, Ink(0, 0, 0))
                guard track.count > 1 else {
                    write(block, track.captionRect(size: block.size), colors.secondary, on: c)
                    continue
                }
                let picture: CGSize? = option.image.isEmpty ? nil : images.size(option.image) ?? .zero
                var room: (min: CGFloat, max: CGFloat)?
                if step == track.count - 2, step > 0, !previous.isNull, let last = options.last, options.count == track.count, !last.title.isEmpty || !last.image.isEmpty {
                    let end = track.titleRects(step + 1, title: type.line(last.title, face, Ink(0, 0, 0)).size, image: last.image.isEmpty ? nil : images.size(last.image) ?? .zero)
                    room = LoomStepSliderGeometry.titleRoom(after: previous, before: end)
                }
                let frames = track.titleRects(step, title: block.size, image: picture, room: room)
                previous = frames.title
                guard frames.title.width > 0 || (frames.image?.width ?? 0) > 0 else { continue }
                if let frame = frames.image, !frame.isEmpty { image(e, self.face(e, option.image), c, place(frame), Radii()) }
                write(block, frames.title, colors.secondary, on: c)
            }
        }
        func drawThumb(_ c: Canvas) { c.fill(place(knob), Radii(10), Ink(1, 1, 1), border: 0.5, borderInk: colors.border) }
        guard let lens = stepThumbs[ObjectIdentifier(e)]?.lens.look(at: time) else { return drawThumb(c) }
        drawThumb(c.opaque(c.alpha * lens.thumb))
        if !drawsLens(lens, of: e, c, at: place(lens.glass.frame)) { drawThumb(c) }
    }
}

import CLoomHost
import Foundation
import LoomCore

typealias SwipeOption = LoomSwipeOptionFields

final class SwipeIcon {
    let name: String
    let picture = loom_image_create()
    let icon: LoomSwipeLayout.Icon
    let isFlipped: Bool
    private let play: (Bool) -> Void
    private(set) var isPlaying = false

    init(_ id: String, size: CGSize, offset: CGFloat, isFlipped: Bool, play: @escaping (Bool) -> Void) {
        (name, icon, self.isFlipped, self.play) = ("swipe:\(picture):" + id, LoomSwipeLayout.Icon(size: size, offset: offset, fits: false), isFlipped, play)
    }

    deinit { loom_image_close(picture) }

    func setPlaying(_ playing: Bool) {
        guard isPlaying != playing else { return }
        isPlaying = playing
        play(playing)
    }
}

final class RowSwipe: LoomRowSwipe<SwipeOption> {
    var icons: [SwipeIcon?] = []
    var aimed = false, rustId = 0, deadline: Double?

    init(_ e: Element, direction: CGFloat, lists: LoomSwipeOptionLists, options: [SwipeOption], layout: LoomSwipeLayout, time: Double) {
        super.init(element: e, rowSize: e.frame.size, options: options, layout: layout, lists: lists, direction: direction, time: time)
        configure(animated: false)
    }

    func playIcons() {
        for (index, icon) in icons.enumerated() { icon.map { $0.setPlaying(motion.playsIcon(index, in: layout, playing: $0.isPlaying)) } }
    }

    func stopIcons() { icons.forEach { $0?.setPlaying(false) } }
}

final class RowSwipes {
    private enum Gesture {
        case row
        case drag(LoomSwipeDragSession)
        case view(Element, CGFloat)
        case held(isReveal: Bool)
    }

    private struct WheelStart {
        private var last: Double?
        private(set) var isFirst = true

        mutating func note(at time: Double, within timeout: Double) {
            isFirst = last.map { time < $0 || time - $0 > timeout } ?? true
            last = time
        }

        mutating func end() { (last, isFirst) = (nil, true) }
    }

    private let type: Typesetter
    private let images: Images
    private let clock: Clock
    var perform: (Int32, Element, [Value]) -> Void = { _, _, _ in }
    var reducesMotion: () -> Bool = { false }
    var allows: ((CGFloat) -> Bool)?
    var needsHorizontalStart = false
    var isInverted: () -> Bool = { true }
    private var start = WheelStart()
    var busy: ((Element) -> Bool)?
    var makeIcon: ((SwipeOption, CGFloat) -> SwipeIcon?)?
    var onChange: ((String?) -> Void)?
    private var shownId: String?
    private(set) var open: RowSwipe? { didSet { noteChange() } }
    private var closing: [RowSwipe] = [] { didSet { noteChange() } }
    private var gesture: Gesture?

    init(type: Typesetter, images: Images, clock: Clock) {
        (self.type, self.images, self.clock) = (type, images, clock)
    }

    var tracks: Bool { gesture != nil }
    var tracksRow: Bool { if case .row = gesture { true } else { false } }
    var elements: [Element] { ([open] + closing).compactMap { $0?.element } }

    var isEmpty: Bool { open == nil && closing.isEmpty }
    var tracksReveal: Bool {
        switch gesture {
        case .row, .drag: true
        case let .held(isReveal): isReveal
        case .view, nil: false
        }
    }

    func noteWheel(within timeout: Double) { start.note(at: clock.now, within: timeout) }
    func endWheel() { start.end() }
    func mayBeginRow(dx: Double, dy: Double) -> Bool { !needsHorizontalStart || start.isFirst && LoomSwipeStart.isSideways(dx: dx, dy: dy) }

    private func noteChange() {
        let id = (open ?? closing.last)?.id
        guard id != shownId else { return }
        shownId = id
        onChange?(id)
    }

    func picture(named name: String) -> UInt32? {
        guard name.hasPrefix("swipe:") else { return nil }
        return ([open] + closing).lazy.compactMap { $0?.icons.lazy.compactMap { $0 }.first { $0.name == name } }.first?.picture
    }

    func swipe(_ e: Element) -> RowSwipe? {
        guard open != nil || !closing.isEmpty else { return nil }
        return open?.element === e ? open : closing.first { $0.element === e }
    }

    func offset(_ e: Element) -> CGFloat {
        swipe(e).map { $0.layout.header($0.motion).offset } ?? 0
    }

    static func claims(_ e: Element, at x: CGFloat) -> Bool {
        guard let fields = e.swipeFields, LoomSwipeOptionLists.isOffered(fields) else { return false }
        return LoomSwipeOptionLists.edgeClaims(fields) { (x, e.frame.width) }
    }

    private func turned(_ dx: CGFloat) -> CGFloat { isInverted() ? dx : -dx }

    func begin(_ e: Element, by wheel: CGFloat) -> Bool {
        guard let fields = e.swipeFields else { return false }
        let now = clock.now, dx = turned(wheel)
        if open?.element !== e, allows?((dx > 0) != e.rightToLeft ? 1 : -1) == false { return false }
        guard LoomSwipeOptionLists.drags(fields) else {
            guard let swipe = take(e, fields, direction: dx > 0 ? 1 : -1, now) else { return false }
            swipe.begin()
            swipe.run.samples.add(0, at: now)
            gesture = .row
            move(by: wheel)
            return true
        }
        guard LoomSwipeOptionLists.allowsDrag(fields, direction: dx, rightToLeft: e.rightToLeft) else { return false }
        shut()
        let drag = LoomSwipeDragSession(width: e.frame.width) { e }
        gesture = .drag(drag)
        drag.begin(at: now, perform: perform)
        move(by: wheel)
        return true
    }

    func beginView(_ e: Element, by dx: CGFloat) {
        gesture = .view(e, dx)
    }

    func move(by dx: CGFloat) {
        let now = clock.now
        loom_host_redraw()
        switch gesture {
        case .row:
            guard let swipe = open else { return gesture = nil }
            _ = swipe.run.drag(to: swipe.run.samples.translation + turned(dx), sampledAt: now, now: now, reduceMotion: reducesMotion())
        case let .drag(drag):
            drag.move(turned(dx), relative: true, at: now, perform: perform)
        case let .view(e, moved): gesture = .view(e, moved + dx)
        case .held, nil: break
        }
    }

    func lift(cancelled: Bool = false) {
        guard let ended = gesture else { return }
        let now = clock.now
        gesture = nil
        loom_host_redraw()
        switch ended {
        case .row:
            guard let swipe = open else { return }
            if swipe.run.lift(at: swipe.run.samples.translation, sampledAt: now, now: now, cancelled: cancelled, animated: !reducesMotion()), let option = swipe.primary { deliver(swipe, option) }
        case let .drag(drag): drag.finish(cancelled: cancelled, at: now, perform: perform)
        case let .view(e, moved):
            guard !cancelled, let hit = LoomViewSwipe.triggered(e, dx: moved) else { return }
            perform(hit.action, e, [.int(hit.direction)])
        case .held: break
        }
    }

    @discardableResult
    func close() -> Bool {
        lift(cancelled: true)
        guard let swipe = open, !swipe.run.isFilling, swipe.motion.wantsOpen else { return false }
        settle(swipe)
        return true
    }

    func press(_ p: CGPoint, inside: Bool) -> Bool {
        lift(cancelled: true)
        guard let swipe = open else { return false }
        swipe.run.catchUp(to: clock.now)
        if let index = swipe.layout.button(at: p, in: swipe.motion) {
            swipe.pressed = index
            swipe.aimed = true
            loom_host_redraw()
            return true
        }
        close()
        return inside
    }

    func aim(_ p: CGPoint) {
        guard let swipe = open, let pressed = swipe.pressed else { return }
        swipe.aimed = swipe.layout.button(at: p, in: swipe.motion) == pressed
        loom_host_redraw()
    }

    func release(_ p: CGPoint) {
        guard let swipe = open, let pressed = swipe.pressed else { return }
        swipe.pressed = nil
        loom_host_redraw()
        if swipe.layout.button(at: p, in: swipe.motion) == pressed, swipe.options.indices.contains(pressed) { deliver(swipe, swipe.options[pressed]) }
    }

    func update(root: Element) -> Bool {
        let now = clock.now
        for swipe in ([open] + closing).compactMap({ $0 }) where !sync(swipe, root, now) { drop(swipe) }
        return ([open] + closing).contains { $0?.motion.isAtRest == false }
    }

    private func sync(_ swipe: RowSwipe, _ root: Element, _ now: Double) -> Bool {
        guard let e = swipe.element, e.parent != nil || e === root, sequence(first: e, next: \.parent).allSatisfy({ !$0.style.hidden }), e.style.id == swipe.id, e.frame.size == swipe.rowSize, let fields = e.swipeFields, !LoomSwipeOptionLists.drags(fields) else { return false }
        let lists = LoomSwipeOptionLists(fields)
        if swipe.lists != lists {
            switch swipe.update(lists: lists, at: now, rightToLeft: e.rightToLeft, active: open === swipe, convert: { $0 }) {
            case .ended: return false
            case let .replace(close):
                swipe.stopIcons()
                (swipe.layout, swipe.icons) = layout(swipe.options, swipe.direction, size: swipe.layout.size, pills: fields["style"]?.asString == "pills")
                swipe.configure(animated: !reducesMotion())
                if close { settle(swipe) }
            case .close: settle(swipe)
            case .keep: break
            }
        }
        swipe.run.catchUp(to: now)
        swipe.playIcons()
        guard swipe.motion.isAtRest else { return true }
        if swipe.run.isFilling, !swipe.refills {
            swipe.refills = true
            close(swipe, at: clock.now + LoomSwipeRun.fillHold)
        }
        return swipe.run.isFilling || swipe.motion.wantsOpen
    }

    private func take(_ e: Element, _ fields: LoomRecord, direction: CGFloat, _ now: Double) -> RowSwipe? {
        if open?.element !== e { shut() }
        if open == nil, let index = closing.firstIndex(where: { $0.element === e }) { open = closing.remove(at: index) }
        if let swipe = open {
            switch swipe.resume(toward: direction, at: now) {
            case .refused: return nil
            case .ended: open = nil
            case .continues: break
            }
        }
        if open == nil {
            guard let swipe = make(e, fields, direction: direction, now) else { return nil }
            open = swipe
        }
        return open
    }

    private func make(_ e: Element, _ fields: LoomRecord, direction: CGFloat, _ now: Double) -> RowSwipe? {
        let lists = LoomSwipeOptionLists(fields), options = lists.options(direction: direction, rightToLeft: e.rightToLeft)
        guard !options.isEmpty else { return nil }
        let size = CGSize(width: max(0, e.frame.width - CGFloat(max(0, fields["trailingInset"]?.asDouble ?? 0))), height: e.frame.height)
        let (layout, icons) = layout(options, direction, size: size, pills: fields["style"]?.asString == "pills")
        let swipe = RowSwipe(e, direction: direction, lists: lists, options: options, layout: layout, time: now)
        swipe.icons = icons
        return swipe
    }

    private func close(_ swipe: RowSwipe, at due: Double) {
        swipe.deadline = due
        clock.schedule(due - clock.now) { [weak self, weak swipe] in
            guard let self, let swipe, swipe.deadline == due else { return }
            swipe.deadline = nil
            if swipe.run.isFilling || swipe.closeAfterUpdate(active: open === swipe) { settle(swipe) }
        }
    }

    private func shut() {
        guard let swipe = open else { return }
        open = nil
        closing.append(swipe)
        if !swipe.run.isFilling { settle(swipe) }
    }

    private func drop(_ swipe: RowSwipe) {
        swipe.stopIcons()
        if open === swipe {
            open = nil
            if case .row = gesture { gesture = nil }
        }
        closing.removeAll { $0 === swipe }
    }

    private func settle(_ swipe: RowSwipe) {
        swipe.deadline = nil
        swipe.close(at: clock.now, animated: !reducesMotion())
        loom_host_redraw()
    }

    private func deliver(_ swipe: RowSwipe, _ option: SwipeOption) {
        guard let e = swipe.element, let delivery = swipe.deliver(option, busy: busy?(e) ?? false) else { return }
        defer { swipe.finishDelivery() }
        switch delivery {
        case .fill: swipe.run.fill(swipe.layout.size.width, at: clock.now, animated: !reducesMotion())
        case .update:
            close(swipe, at: clock.now + LoomSwipeRun.updateTimeout)
        case .close: settle(swipe)
        }
        if let action = e.style.onReveal { perform(action, e, [.string(option.id)]) }
    }

    func title(_ option: SwipeOption, inside: Bool) -> TextBlock {
        let face = type.palette.face(FontSpec(size: inside ? 13 : 11, weight: "medium"))
        return type.line(option.title, face, inside ? type.palette.ink(option.iconColor, "white") : type.palette.ink(option.textColor, "secondary"))
    }

    private func layout(_ options: [SwipeOption], _ direction: CGFloat, size: CGSize, pills: Bool) -> (LoomSwipeLayout, [SwipeIcon?]) {
        let sample = type.line("", type.palette.face(FontSpec(size: 11, weight: "medium")), .clear), titleHeight = CGFloat((sample.ascent + sample.descent).rounded(.up))
        let side = LoomSwipeMetrics.metrics(for: size.height, hasVisualIcons: true, scale: 0.8, titleLineHeight: titleHeight).iconMaxSide
        let icons = options.map { makeIcon?($0, side) }
        let buttons = zip(options, icons).map { option, own -> LoomSwipeLayout.Button in
            let icon = own?.icon ?? (option.icon.isEmpty ? nil : images.size(option.icon).map { LoomSwipeLayout.Icon(size: $0) })
            let title = title(option, inside: icon == nil)
            return LoomSwipeLayout.Button(titleSize: CGSize(width: (title.widths.first ?? 0).rounded(.up), height: (title.ascent + title.descent).rounded(.up)), icon: icon)
        }
        let metrics = LoomSwipeMetrics.fitting(height: size.height, buttons: buttons, pills: pills, titleLineHeight: titleHeight)
        return (LoomSwipeLayout(metrics: metrics, buttons: buttons, direction: direction, size: size, scale: 2), icons)
    }
}

#if LOOM_PORTABLE && !os(Android)
extension RowSwipes {
    func refusals(dx: Double, dy: Double, precise: Bool) -> (late: Bool, leading: Bool, trailing: Bool) {
        guard precise, abs(dx) > abs(dy), gesture == nil else { return (false, false, false) }
        return (!mayBeginRow(dx: dx, dy: dy), allows?(1) == false, allows?(-1) == false)
    }

    func holds(_ row: LoomRustSwipe) -> Bool { !(row.needsIcons && makeIcon != nil) && known(row)?.element?.parent != nil }

    func playIcons() { ([open] + closing).forEach { $0?.playIcons() } }

    func forgetRust() { ([open] + closing).forEach { $0?.rustId = 0 } }

    func given(id: (Element) -> Int?) -> [LoomRustSwipe] {
        (closing + [open]).compactMap { swipe in
            guard let swipe, let e = swipe.element else { return nil }
            if swipe.rustId == 0 { swipe.rustId = id(e) ?? 0 }
            guard swipe.rustId != 0 else { return nil }
            var row = LoomRustSwipe(id: swipe.rustId, isOpen: swipe === open, rightToLeft: e.rightToLeft, run: swipe.run, delivered: swipe.delivered, tracking: swipe === open && tracksRow,
                                 pressed: swipe.pressed, aimed: swipe.aimed, deadline: swipe.deadline)
            if swipe.icons.contains(where: { $0 != nil }) {
                row.icons = swipe.icons.map { $0.map { .list([.string($0.name), .double(Double($0.icon.size.width)), .double(Double($0.icon.size.height)), .double(Double($0.icon.offset)), .bool($0.isFlipped)]) } ?? .null }
            }
            return row
        }
    }

    func take(_ rows: [LoomRustSwipe], held: LoomRustSwipe.Held?, root: Element?, element: (Int, Int32) -> Element?) {
        let old = ([open] + closing).compactMap { $0 }
        var active: RowSwipe?, others: [RowSwipe] = []
        for row in rows {
            var found = known(row).flatMap { $0.element?.parent == nil ? nil : $0 }, replays = false
            if found == nil, let e = element(row.id, row.node), let fields = e.swipeFields {
                found = make(e, fields, direction: row.run.direction, clock.now)
                replays = row.isOpen && row.tracking && row.run.samples.count == 2 && found?.icons.contains { $0 != nil } == true
            }
            guard let swipe = found else { continue }
            swipe.rustId = row.id
            if replays {
                swipe.begin()
                swipe.run.samples.add(0, at: row.run.time)
                _ = swipe.run.drag(to: row.run.samples.translation, sampledAt: row.run.time, now: row.run.time, reduceMotion: reducesMotion())
            } else { swipe.take(row) }
            swipe.aimed = row.aimed
            if row.deadline != swipe.deadline {
                swipe.deadline = nil
                if let due = row.deadline { close(swipe, at: due) }
            }
            if row.isOpen { active = swipe } else { others.append(swipe) }
        }
        for swipe in old where swipe !== active && !others.contains(where: { $0 === swipe }) { swipe.stopIcons() }
        closing = others
        if open !== active { open = active }
        if let root {
            for swipe in others + [active].compactMap({ $0 }) where swipe.element?.swipeFields.map({ swipe.lists == LoomSwipeOptionLists($0) }) != true && !sync(swipe, root, clock.now) { drop(swipe) }
        }
        switch held?.kind {
        case .row where active != nil: gesture = .row
        case .drag: gesture = .held(isReveal: true)
        case .view: gesture = .held(isReveal: false)
        case .row, nil:
            switch gesture {
            case .row, .held: gesture = nil
            default: break
            }
        }
    }

    func resume(_ held: LoomRustSwipe.Held, on e: Element) {
        switch held.kind {
        case .row: break
        case .drag: gesture = .drag(LoomSwipeDragSession(width: e.frame.width, samples: held.samples) { e })
        case .view: gesture = .view(e, held.moved)
        }
    }

    func answer(_ call: LoomRustSwipe.Call, on e: Element) {
        if let action = call.isReport ? e.style.onReveal : e.style.onSwipe { perform(action, e, [call.argument]) }
    }

    private func known(_ row: LoomRustSwipe) -> RowSwipe? { ([open] + closing).lazy.compactMap { $0 }.first { $0.rustId == row.id && $0.direction == row.run.direction } }
}
#endif

extension Painter {
    func paint(_ swipe: RowSwipe, under e: Element, on canvas: Canvas, at row: Affine) {
        let header = swipe.layout.header(swipe.motion)
        guard header.surfaceOpacity > 0, let fields = e.swipeFields, let ink = palette.ink(fields["surface"].flatMap { ColorRef($0) }) else { return }
        let inset = CGFloat(fields["surfaceInset"]?.asDouble ?? 3), bounds = CGRect(origin: .zero, size: swipe.layout.size)
        guard bounds.width > 2 * inset, bounds.height > 2 * inset else { return }
        var c = canvas
        c.t = row
        c.alpha *= Double(header.surfaceOpacity)
        c.fill(bounds.insetBy(dx: inset, dy: inset), Radii(fields["surfaceRadius"]?.asDouble ?? 14).clamped(bounds.size), ink)
    }

    func paint(_ swipe: RowSwipe, _ canvas: Canvas) {
        let layout = swipe.layout, header = layout.header(swipe.motion)
        guard header.distance > 0 else { return }
        canvas.clipping(header.strip, Radii()) { strip in
            for index in layout.drawingOrder {
                let frame = layout.buttonFrame(swipe.motion, index, distance: header.distance)
                guard frame.opacity > 0 else { continue }
                let option = swipe.options[index], inside = layout.buttons[index].icon == nil
                let middle = (x: Double(frame.slot.width / 2), y: Double(frame.slot.height / 2)), scale = Double(frame.scale)
                var c = strip
                c.alpha *= Double(frame.opacity)
                c.t = Affine.translation(-middle.x, -middle.y).then(.scale(scale, scale))
                    .then(.translation(middle.x + Double(header.strip.minX + frame.slot.minX), middle.y)).then(strip.t)
                let color = palette.ink(option.color, "accent")
                c.fill(frame.background, Radii(Double(frame.radius)).clamped(frame.background.size), swipe.pressed == index && swipe.aimed ? color.shaded(0.9) : color)
                if let own = swipe.icons[index] {
                    let place = frame.icon.offsetBy(dx: frame.background.minX, dy: frame.background.minY)
                    var turned = c
                    if own.isFlipped { turned.t = Affine.translation(0, -Double(place.midY)).then(.scale(1, -1)).then(.translation(0, Double(place.midY))).then(c.t) }
                    draw(own.name, turned, place, Radii(), mode: "fit", current: palette.ink(option.iconColor, "white"), tint: nil)
                } else if !inside {
                    draw(option.icon, c, frame.icon.offsetBy(dx: frame.background.minX, dy: frame.background.minY), Radii(), mode: "fit",
                         current: palette.ink(option.iconColor, "white"), tint: nil)
                }
                c.alpha *= Double(frame.titleOpacity)
                c.text(swipes.title(option, inside: inside), x: Double(frame.title.minX), y: Double(frame.title.minY), width: Double(frame.title.width), align: .center)
            }
        }
    }
}

import CLoomHost
import Foundation
import LoomCore

final class RowMoves {
    private struct Run {
        let from: CGFloat
        let start: Double
        let duration: Double
        let curve: LoomTimingCurve

        func value(to end: CGFloat, at time: Double) -> CGFloat? {
            duration > 0 && time - start < duration ? end + (from - end) * CGFloat(1 - curve.value(at: max(0, time - start) / duration)) : nil
        }
    }

    private typealias Move = (link: ElementLink, slide: (offset: CGPoint, run: Run)?, fade: Run?, clip: Run?)

    private struct Ghost {
        let picture: FlightPicture
        let frame: CGRect
        let start: Double
        let duration: Double
        var host: ElementLink?
        var curve: LoomCurve?

        func opacity(at time: Double) -> Double {
            let passed = max(0, time - start)
            if let curve { return 1 - min(1, max(0, curve.progress(at: passed))) }
            guard duration > 0 else { return 0 }
            return 1 - min(1, max(0, RowMoves.fade.value(at: passed / duration)))
        }
    }

    private var moves: [ObjectIdentifier: Move] = [:] { didSet { settle() } }
    private var ghosts: [AnyHashable: Ghost] = [:] { didSet { settle() } }
    private var lifts: [ObjectIdentifier: (link: ElementLink, until: Double)] = [:] { didSet { settle() } }
    private var queued: [(Double) -> Void] = [] { didSet { settle() } }
    private var cancelled: Set<ObjectIdentifier> = []
    private(set) var isEmpty = true
    var pictures: [ObjectIdentifier: FlightPicture] = [:]
    fileprivate static let fade = LoomTimingCurve(.named("easeOut"))

    private func settle() { isEmpty = moves.isEmpty && ghosts.isEmpty && lifts.isEmpty && queued.isEmpty }

    var hasLifts: Bool { !lifts.isEmpty }
    func isLifted(_ e: Element) -> Bool { !lifts.isEmpty && lifts[ObjectIdentifier(e)]?.link.element === e }
    func isFading(under host: Element) -> Bool { ghosts.values.contains { $0.host?.element === host } }

    public func fade(_ fades: [LoomListFade], along curve: LoomCurve) {
        let taken = pictures
        pictures = [:]
        queued.append { [unowned self] time in
            for fade in fades {
                for part in fade.leaving {
                    guard let picture = taken[ObjectIdentifier(part.element)] else { continue }
                    ghosts[ObjectIdentifier(part.element)] = Ghost(picture: picture, frame: part.frame, start: time, duration: curve.delay + curve.duration, host: fade.host.link, curve: curve)
                }
                for part in fade.coming where !cancelled.contains(ObjectIdentifier(part)) {
                    add(part, offset: .zero, fades: true, height: nil, duration: curve.duration, curve: "easeOut", at: time)
                }
            }
        }
    }

    func lift(_ parts: [Element], duration: Double) {
        queued.append { [unowned self] time in
            for e in parts { lifts[ObjectIdentifier(e)] = (link: e.link, until: time + duration) }
        }
    }

    func add(_ e: Element, offset: CGPoint?, fades: Bool, height: CGFloat?, duration: Double, curve: String, at time: Double) {
        let id = ObjectIdentifier(e), known = moves[id].flatMap { $0.link.element === e ? $0 : nil }, timing = LoomTimingCurve(LoomTiming.parse(.string(curve)) ?? .named(curve))
        func run(from value: CGFloat, _ curve: LoomTimingCurve) -> Run { Run(from: value, start: time, duration: duration, curve: curve) }
        var slide = known?.slide, fade = known?.fade, clip = known?.clip
        if let offset { slide = max(abs(offset.x), abs(offset.y)) > 0.25 ? (offset, run(from: 1, timing)) : nil }
        if fades { fade = run(from: 0, Self.fade) }
        if let height { clip = run(from: height, timing) }
        moves[id] = slide == nil && fade == nil && clip == nil ? nil : (link: e.link, slide: slide, fade: fade, clip: clip)
    }

    func add(_ picture: FlightPicture, as id: AnyHashable, in frame: CGRect, duration: Double, at time: Double) { ghosts[id] = Ghost(picture: picture, frame: frame, start: time, duration: duration) }
    func ghostOpacity(for id: AnyHashable, at time: Double) -> Double? { ghosts[id]?.opacity(at: time) }
    public func removeGhosts(_ ids: Set<AnyHashable>) {
        if !ghosts.isEmpty { ghosts = ghosts.filter { !ids.contains($0.key) } }
    }

    func cancelEntrance(of element: Element) {
        element.forEachInSubtree { e in
            let id = ObjectIdentifier(e)
            if moves[id]?.link.element === e { moves[id] = nil }
            if !queued.isEmpty { cancelled.insert(id) }
        }
    }

    func removeSettled(at time: Double) {
        if !pictures.isEmpty { pictures = [:] }
        guard !isEmpty else { return }
        if !queued.isEmpty {
            let starting = queued
            queued = []
            starting.forEach { $0(time) }
            cancelled.removeAll(keepingCapacity: true)
        }
        moves = moves.filter { move in move.value.link.element.map { pose(of: $0, at: time) != nil } == true }
        ghosts = ghosts.filter { time - $0.value.start < $0.value.duration }
        lifts = lifts.filter { $0.value.link.element != nil && time < $0.value.until }
    }

    func pose(of e: Element, at time: Double) -> (shift: CGPoint, opacity: Double, height: CGFloat?)? {
        guard !moves.isEmpty, let move = moves[ObjectIdentifier(e)], move.link.element === e else { return nil }
        let shift = move.slide.flatMap { slide in slide.run.value(to: 0, at: time).map { CGPoint(x: slide.offset.x * $0, y: slide.offset.y * $0) } }, opacity = move.fade?.value(to: 1, at: time), height = move.clip?.value(to: e.frame.height, at: time)
        return shift == nil && opacity == nil && height == nil ? nil : (shift ?? .zero, Double(opacity ?? 1), height)
    }

    func paint(on canvas: Canvas, at time: Double, under host: Element? = nil) {
        for ghost in ghosts.values where (ghost.host == nil) == (host == nil) && ghost.host?.element === host {
            _ = canvas.opaque(canvas.alpha * ghost.opacity(at: time)).image(ghost.picture.id, ghost.frame, picture: ghost.frame, Radii(), time: 0, tint: nil)
        }
    }
}

extension Painter {
    func carried(_ e: Element, _ canvas: Canvas, _ draw: (Canvas) -> Void) -> Bool {
        guard carriedRow !== e, let pose = rowMoves.pose(of: e, at: time) else { return false }
        let outer = carriedRow
        carriedRow = e
        defer { carriedRow = outer }
        again(1.0 / 60)
        if pose.opacity < 1, rowMoves.isLifted(e) { canvas.fill(e.frame.offsetBy(dx: pose.shift.x, dy: pose.shift.y), moveBackdrop) }
        let moved = canvas.moved(Double(pose.shift.x), Double(pose.shift.y), opacity: pose.opacity)
        if let height = pose.height { moved.clipping(CGRect(x: e.frame.minX - e.frame.width, y: e.frame.minY, width: e.frame.width * 3, height: height), Radii(), draw) } else { draw(moved) }
        return true
    }
}

extension Screen {
    public func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool) {
        wakeHostedPage()
        let frame = window(row).bounds(CGRect(origin: .zero, size: row.frame.size)), height = painter.rowMoves.pose(of: row, at: clock.now)?.height, shift = rowShift(of: row)
        return (CGRect(x: frame.minX + shift.x, y: frame.minY + shift.y, width: frame.width, height: height ?? frame.height), height != nil)
    }

    public func rowShift(of element: Element) -> CGPoint {
        let moves = painter.rowMoves, now = clock.now
        guard !moves.isEmpty else { return .zero }
        return sequence(first: element, next: \.parent).compactMap { moves.pose(of: $0, at: now)?.shift }.reduce(CGPoint.zero) { CGPoint(x: $0.x + $1.x, y: $0.y + $1.y) }
    }

    public func drawsLayer(of element: Element) -> Bool {
        guard let layer = painter.layers[ObjectIdentifier(element)], layer.element === element else { return false }
        return !LoomSwiftTrial.rustOnly || !layer.parts.contains { $0.document != nil }
    }

    public func movesItself(_ element: Element) -> Bool { movingParts([element]).contains(ObjectIdentifier(element)) }

    public func movingParts(_ parts: [Element]) -> Set<ObjectIdentifier> {
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage { return hostedPage?.movingParts(parts) ?? [] }
        #endif
        return Set(parts.filter(painter.animations.displaces).map(ObjectIdentifier.init))
    }

    public func moveRow(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String) {
        if offset != nil, let scroll = sequence(first: row, next: \.parent).first(where: { $0.kind.isScroll }) { painter.animations.shifts[ObjectIdentifier(scroll)]?.slid = .zero }
        painter.rowMoves.add(row, offset: offset, fades: fades, height: height, duration: duration, curve: curve, at: clock.now)
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage { hostedPage?.slide(row, by: offset, fades: fades, from: height, duration: duration, curve: curve, at: clock.now) }
        #endif
        if !painter.rowMoves.isEmpty { loom_host_redraw() }
    }

    public func ghost(of row: Element) -> AnyObject? {
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage, let ghost = hostedPage?.ghost(of: row) { return ghost }
        #endif
        return FlightPicture.taken(of: row, in: self)
    }

    public func removeGhosts(_ ids: Set<AnyHashable>) {
        painter.rowMoves.removeGhosts(ids)
        #if LOOM_PORTABLE && !os(Android)
        hostedPage?.removeGhosts(ids)
        #endif
    }

    public func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double) {
        #if LOOM_PORTABLE && !os(Android)
        if let ghost = ghost as? RustHostedPage.RowGhost {
            hostedPage?.fade(ghost, as: id, at: frame.origin, duration: duration, start: clock.now)
            loom_host_redraw()
            return
        }
        #endif
        guard let picture = ghost as? FlightPicture else { return }
        painter.rowMoves.add(picture, as: id, in: frame, duration: duration, at: clock.now)
        loom_host_redraw()
    }
}

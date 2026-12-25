import CLoomHost
import Foundation
import LoomCore
#if os(Linux) || os(Windows)
import LoomUI
#endif

final class FlightPicture {
    let id: UInt32
    private let session = loom_image_session()

    private init(_ id: UInt32) { self.id = id }

    #if os(Linux) || os(Windows)
    init?(_ image: LoomPixelImage) {
        id = loom_image_create()
        guard id > 0, PicturePixels.show(image, as: id) else { return nil }
    }
    #endif

    deinit {
        if session == loom_image_session() { loom_image_close(id) }
    }

    static func taken(of e: Element, in screen: Screen, withPadding: Bool = true) -> FlightPicture? {
        guard screen.canCapture(e) else { return nil }
        let picture = FlightPicture(loom_image_create()), painter = screen.painter
        let layer = painter.animated(e).map { painter.pose(e, $0.turn, $0.frame) } ?? painter.layer(e)
        guard picture.id > 0, let back = (withPadding ? e.frameInLayer.then(layer) : layer).inverse else { return nil }
        var canvas = Canvas(t: back)
        (canvas.scale, canvas.frame, canvas.isFlat) = (screen.scale, Affine(), true)
        let bounds = CGRect(origin: .zero, size: withPadding ? e.frame.size : e.layerFrame.size)
        loom_snapshot_begin()
        screen.betweenFrames { _ = painter.glass.capture { painter.draw(e, painter.look(e), canvas, Area(bounds), raised: true) } }
        return loom_snapshot_end(picture.id, 0, 0, Float(bounds.width), Float(bounds.height)) ? picture : nil
    }
}

final class FlightLanding: LoomFlightLandingEntry {
    let record: LoomFlightRecord
    fileprivate weak var screen: Screen?
    fileprivate weak var element: Element?
    fileprivate let end: Double

    fileprivate init(_ record: LoomFlightRecord, on screen: Screen, _ element: Element, until end: Double) {
        (self.record, self.screen, self.element, self.end) = (record, screen, element, end)
    }

    fileprivate var isShown: Bool { element.map { screen?.isShown($0) == true } == true }
}

final class Flights {
    private final class Parked {
        let serial: Int
        let picture: FlightPicture
        let frame: CGRect
        let radii: Radii
        let drop: LoomFlightDrop
        var dropped: Double?

        init(_ record: LoomFlightRecord, _ picture: FlightPicture) {
            let launch = record.launch
            (serial, self.picture, drop) = (record.serial, picture, launch.drop)
            frame = LoomPresentationHostPlan.parkedFrame(snapshotFrame: launch.snapshotFrame, launchFrame: launch.frame)
            radii = Radii(Double(launch.cornerRadius)).clamped(frame.size)
        }
    }

    private final class Poster {
        let picture: FlightPicture
        let crop: CGRect
        weak var screen: Screen?
        weak var element: Element?
        var faded: Double?

        init(_ picture: FlightPicture, over e: Element, on screen: Screen, crop: CGRect) {
            (self.picture, self.crop, self.screen, element) = (picture, crop, screen, e)
        }

        var end: Double? { faded.map { $0 + LoomPresentationHostPlan.standInFadeDuration } }

        func opacity(at time: Double) -> Double {
            faded.map { 1 - Poster.fade.progress(at: time - $0) } ?? 1
        }

        private static let fade = LoomCurve(kind: .timing("easeInOut"), duration: LoomPresentationHostPlan.standInFadeDuration, delay: 0)
    }

    private struct Source {
        let serial: Int
        weak var element: Element?
        var show: () -> Void = {}
    }

    private var registry = LoomFlightRegistry<FlightLanding>()
    private var deadlines: [Int: Double] = [:]
    private var parked: [Parked] = []
    private var concealed: [Source] = []
    private var posters: [Poster] = []
    private var standIns = LoomFlightStandInQueue<Poster, Element>()
    private var nextPoll: Double?
    private weak var lifting: Element?

    var isIdle: Bool { registry.isEmpty && parked.isEmpty && posters.isEmpty }

    var next: Double? {
        isIdle ? nil : (Array(deadlines.values) + registry.landings.map(\.end) + posters.compactMap(\.end) + [nextPoll].compactMap { $0 }).min()
    }

    var held: [FlightPicture] { registry.pending.compactMap { $0.picture as? FlightPicture } }
    var crops: [CGRect] { posters.map(\.crop) }

    func isPending(_ id: String) -> Bool { registry.isPending(id, in: self) }
    func isLanding(_ id: String) -> Bool { registry.isLanding(id, in: self) }

    func launch(_ launch: LoomFlightLaunch, picture: FlightPicture?, conceals source: Element?, from screen: Screen, shows show: (() -> Void)? = nil) {
        let documents = screen.top.documents.filter { $0.document.hasFlightTargets }
        let record = registry.launch(launch, picture: picture, in: self, known: documents.flatMap { LoomFlightWeakElement.targets(of: launch.id, in: $0.runtime.root) })
        if launch.parks, let picture { parked.append(Parked(record, picture)) }
        if let source { concealed.append(Source(serial: record.serial, element: source)) }
        if let show { concealed.append(Source(serial: record.serial, show: show)) }
        deadlines[record.serial] = screen.clock.now + launch.wait
        loom_host_redraw()
    }

    func cancel(_ id: String, animated: Bool, at time: Double) {
        for record in registry.pending where record.isFlight(id, in: self) { drop(record, at: animated ? time : nil) }
        for landing in registry.landings where landing.record.isFlight(id, in: self) { land(landing) }
    }

    func step(at time: Double) {
        guard !isIdle else { return }
        for record in registry.pending where deadlines[record.serial].map({ $0 <= time }) == true { drop(record, at: time) }
        for landing in registry.landings where landing.end <= time { land(landing) }
        posters.removeAll { poster in poster.element == nil || poster.end.map { $0 <= time } == true }
        if nextPoll.map({ $0 <= time }) == true {
            nextPoll = nil
            standIns.pollFired()
            checkStandIns(at: time)
        }
    }

    private func drop(_ record: LoomFlightRecord, at time: Double?) {
        take(record)
        if let time {
            parked.first { $0.serial == record.serial }?.dropped = time
        } else {
            unpark(record)
        }
        reveal(record)
        loom_host_redraw()
    }

    private func take(_ record: LoomFlightRecord) {
        registry.take(record)
        deadlines[record.serial] = nil
    }

    private func unpark(_ record: LoomFlightRecord) { parked.removeAll { $0.serial == record.serial } }

    private func land(_ landing: FlightLanding) {
        guard registry.finish(landing) else { return }
        if !registry.landings.contains(where: { $0.record === landing.record }) { reveal(landing.record) }
        loom_host_redraw()
    }

    func end() {
        for record in registry.pending { take(record) }
        for landing in registry.landings { registry.finish(landing) }
        concealed.forEach { $0.show() }
        (parked, concealed, posters) = ([], [], [])
        (standIns, nextPoll) = (LoomFlightStandInQueue(), nil)
    }

    func end(in closed: Screen) {
        let documents = closed.documents
        for landing in registry.landings where documents.contains(where: { $0 === landing.screen }) { land(landing) }
    }

    private func reveal(_ record: LoomFlightRecord) {
        concealed.forEach { if $0.serial == record.serial { $0.show() } }
        concealed.removeAll { $0.serial == record.serial }
    }

    func update(_ screen: Screen) -> Bool {
        guard screen.document.hasFlightTargets else { return false }
        for landing in registry.landings where landing.screen === screen && !landing.isShown { land(landing) }
        guard !registry.pending.isEmpty else { return false }
        let visible = screen.visibleRect
        var caught = false
        for record in registry.pending {
            let spots = LoomFlightArrival.spots(for: record, in: screen.runtime.root, visible: visible, isRendered: screen.isShown, frame: \.layoutFrameInRoot)
            guard !spots.isEmpty, land(record, at: spots, on: screen) else { continue }
            caught = true
        }
        return caught
    }

    private func land(_ record: LoomFlightRecord, at spots: [LoomFlightArrival.Spot], on screen: Screen) -> Bool {
        guard let back = screen.placement.inverse else { return false }
        take(record)
        unpark(record)
        let arrival = LoomFlightArrival(of: record, at: spots, since: screen.clock.advanced, rect: back.bounds, point: back.apply)
        for spot in spots { registry.add(FlightLanding(record, on: screen, spot.element, until: arrival.since + spot.target.hold)) }
        for (index, spot) in spots.enumerated() {
            if let handler = spot.element.flightHandler {
                var landing = arrival.landing(at: index, of: record)
                landing["since"] = .double(screen.clock.mediaOffset + arrival.since)
                screen.runtime.perform(action: handler.action, on: handler.element, arguments: [.record(landing)])
            }
            if spot.target.standsIn, let picture = record.picture as? FlightPicture {
                standIn(picture, inside: spot, of: arrival, on: screen, until: arrival.standInEnd(at: spot, of: record))
            }
        }
        checkStandIns(at: arrival.since)
        return true
    }

    private func standIn(_ picture: FlightPicture, inside spot: LoomFlightArrival.Spot, of arrival: LoomFlightArrival, on screen: Screen, until: Double) {
        func shown(_ e: Element) -> CGRect { screen.layer(e).bounds(CGRect(origin: .zero, size: e.layerFrame.size)) }
        let placed = spot.frame.origin, origin = shown(spot.element).origin
        spot.element.forEachDescendant { child in
            guard child.kind == .image, screen.images.standsIn(for: child.style.image, child.layerFrame.size),
                  let crop = arrival.crop(shown(child).offsetBy(dx: placed.x - origin.x, dy: placed.y - origin.y)) else { return }
            posters.removeAll { $0.element === child }
            let poster = Poster(picture, over: child, on: screen, crop: crop)
            posters.append(poster)
            standIns.add(poster, over: child, until: until)
        }
    }

    private func checkStandIns(at time: Double) {
        let pass = standIns.check(at: time, covers: { poster, e in poster.screen?.isShown(e) == true }, isDrawn: { [posters] e in
            posters.first { $0.element === e }?.screen?.images.hasVisiblePixels(e.style.image, e.layerFrame.size) == true
        })
        for poster in pass.fading { poster.faded = time }
        posters.removeAll { poster in pass.dropped.contains { $0 === poster } }
        if pass.schedulesNext { nextPoll = time + LoomPresentationHostPlan.standInPollInterval }
    }

    func cover(_ e: Element, _ c: Canvas, _ rect: CGRect, _ radii: Radii, in painter: Painter) {
        guard let poster = posters.first(where: { $0.element === e }) else { return }
        let crop = poster.crop, size = CGSize(width: rect.width / crop.width, height: rect.height / crop.height)
        let whole = CGRect(x: rect.minX - crop.minX * size.width, y: rect.minY - crop.minY * size.height, width: size.width, height: size.height)
        _ = c.opaque(c.alpha * poster.opacity(at: painter.time)).image(poster.picture.id, rect, picture: whole, radii, time: 0, tint: nil)
        if poster.faded != nil { painter.again(1.0 / 60) }
    }

    func picture(named name: String) -> HostPicture? {
        (registry.record(named: name)?.picture as? FlightPicture).map { HostPicture(id: $0.id) }
    }

    func holdsBack(_ e: Element) -> Bool {
        concealed.contains { $0.element === e } || lifting !== e && registry.landings.contains { $0.element === e }
    }

    func paint(on canvas: Canvas, in window: Screen) {
        guard !isIdle else { return }
        let painter = window.painter, time = painter.time
        parked.removeAll { parked in parked.dropped.map { time - $0 >= parked.drop.span } == true }
        for parked in parked { paint(parked, on: canvas, at: time) }
        if parked.contains(where: { $0.dropped != nil }) { painter.again(1.0 / 60) }
        for landing in registry.landings {
            guard let screen = landing.screen, screen.isDrawn(with: window), let element = landing.element, landing.isShown else {
                land(landing)
                continue
            }
            var surroundings = canvas
            surroundings.t = screen.surroundings(of: element).then(screen.placement)
            lifting = element
            screen.painter.lift(element, on: surroundings, Area(CGRect(origin: .zero, size: window.size)), isStretched: screen.stretches(element))
            lifting = nil
            screen.painter.wake.map(painter.again)
            screen.painter.paced.map(painter.pace)
        }
    }

    private func paint(_ parked: Parked, on canvas: Canvas, at time: Double) {
        let look = parked.dropped.map { parked.drop.look(at: time - $0) } ?? (opacity: 1, scale: 1), frame = parked.frame
        var canvas = canvas
        canvas.alpha *= look.opacity
        let x = Double(frame.midX), y = Double(frame.midY)
        canvas.t = Affine.translation(-x, -y).then(.scale(look.scale, look.scale)).then(.translation(x, y)).then(canvas.t)
        _ = canvas.image(parked.picture.id, frame, picture: frame, parked.radii, time: 0, tint: nil)
    }
}

extension Images {
    func standsIn(for name: String, _ size: CGSize) -> Bool { !name.isEmpty && (host?(name, size) != nil || kind(name) == .hosted) }

    func hasVisiblePixels(_ name: String, _ size: CGSize) -> Bool { (host?(name, size)?.id ?? picture(name)).map(loom_image_visible) == true }
}

extension Screen {
    var documents: [Screen] { [self] + shownDocuments.values.flatMap(\.documents) }

    var visibleRect: CGRect {
        let own = CGRect(origin: .zero, size: size)
        guard let (parent, host) = hosting else { return own }
        let shown = LoomElementReach(host, in: parent.visibleRect) { parent.window($0).bounds(CGRect(origin: .zero, size: $0.frame.size)) }.visibleFrame
        guard !shown.isNull, let back = placement.inverse else { return .null }
        return own.intersection(back.bounds(parent.placement.bounds(shown)))
    }

    func canCapture(_ e: Element) -> Bool { !protects(around: e) && !protects(inside: e) }

    private func protects(around e: Element) -> Bool {
        isHeldFromCapture() || sequence(first: e, next: \.parent).contains { $0.style.preventsCapture } || hosting.map { $0.parent.protects(around: $0.element) } == true
    }

    private func protects(inside e: Element) -> Bool {
        e.style.preventsCapture || child(in: e).map { $0.protects(inside: $0.runtime.root) } == true || e.children.contains(where: protects(inside:))
    }

    fileprivate func stretches(_ e: Element) -> Bool {
        if let x = e.parent { return painter.look(x).hasMatrix || stretches(x) }
        return hosting.map { $0.parent.painter.look($0.element).hasMatrix || $0.parent.stretches($0.element) } == true
    }

    private func child(in e: Element) -> Screen? { e.kind == .media ? shownDocuments[Painter.source(e)] : nil }

    func betweenFrames(holdingRaised: Bool = false, holdingContent: Bool = false, _ draw: () -> Void) {
        painter.betweenFrames(holdingRaised: holdingRaised, holdingContent: holdingContent, embed: { [unowned self] name, element, canvas, rect, radii in
            if let child = raised[name] {
                paint(child, in: rect, radii, on: canvas, betweenFrames: true)
                return true
            }
            if let child = lifted[name] {
                child.betweenFrames(holdingRaised: raised.values.contains { $0.screen === child }) { child.painter.paintLifted(in: rect, radii, on: canvas) }
                return true
            }
            guard let child = child(in: element) else { return false }
            canvas.clipping(rect, radii) { inner in
                var inner = inner
                inner.t = Affine.translation(Double(rect.minX), Double(rect.minY)).then(canvas.t)
                let root: Element = child.runtime.root, look = child.painter.look(root), bounds = CGRect(origin: .zero, size: rect.size)
                inner.fill(bounds, child.paintsBackground ? child.background : .clear)
                if !look.hidden { child.betweenFrames(holdingRaised: raised.values.contains { $0.screen === child }, holdingContent: lifted.values.contains { $0 === child }) { child.painter.draw(root, look, inner, inner.t.area(bounds)) } }
            }
            return true
        }, draw)
    }

    func isFlightPending(_ id: String) -> Bool { top.flights?.isPending(id) == true }

    func isFlightLanding(_ id: String) -> Bool { top.flights?.isLanding(id) == true }

    func cancelFlight(_ id: String, animated: Bool) { top.flights?.cancel(id, animated: animated, at: clock.now) }

    @discardableResult
    func launchFlight(_ id: String, snapshotFrame: CGRect? = nil, anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1,
                      drop: LoomFlightDrop = .fade, conceals: Bool = false) -> Bool {
        guard isInWindow, let source = LoomFlightLaunch.source(of: id, in: runtime.root, isRendered: isShown) else { return false }
        let local = source.layoutFrameInRoot
        guard local.width > 0, local.height > 0 else { return false }
        cancelFlight(id, animated: false)
        guard !reducesMotion else { return false }
        let launch = LoomFlightLaunch(id: id, frame: placement.bounds(local), cornerRadius: source.style.cornerRadius, snapshotFrame: snapshotFrame.map(placement.bounds),
                                      anchors: anchors.mapValues(placement.apply), parks: parks, timeout: timeout, drop: drop)
        guard launch.isVisible else { return false }
        top.openFlights().launch(launch, picture: .taken(of: source, in: self), conceals: conceals ? source : nil, from: self)
        return true
    }

    func launchFlight(_ arguments: [Value]) -> Bool {
        guard let id = arguments.first?.asString else { return false }
        let options = arguments.count > 1 ? arguments[1].fields ?? [:] : [:]
        return launchFlight(id, parks: options["parks"]?.isTruthy == true, timeout: options["timeout"]?.asFiniteDouble ?? 1, conceals: options["conceals"]?.isTruthy == true)
    }
}

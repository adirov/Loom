import CLoomHost
import Foundation
import LoomCore
#if LOOM_PORTABLE
@_spi(LoomDesktop) import LoomUI
#endif

public final class FlightPicture {
    public let id: UInt32
    private let session = loom_image_session()

    init(_ id: UInt32) { self.id = id }

    #if LOOM_PORTABLE
    init?(_ image: LoomPixelImage) {
        id = loom_image_create()
        guard id > 0, PicturePixels.show(image, as: id) else { return nil }
    }
    #endif

    deinit { if session == loom_image_session() { loom_image_close(id) } }

    public static func taken(of e: Element, in screen: Screen, withPadding: Bool = true) -> FlightPicture? {
        guard screen.canCapture(e) else { return nil }
        let picture = FlightPicture(loom_image_create()), painter = screen.painter
        let layer = painter.animated(e).map { painter.pose(e, $0.turn, $0.frame) } ?? painter.layer(e), shift = painter.rowMoves.pose(of: e, at: painter.time)?.shift ?? .zero
        guard picture.id > 0, let back = (withPadding ? e.frameInLayer.then(layer) : layer).then(.translation(Double(shift.x), Double(shift.y))).inverse else { return nil }
        var canvas = Canvas(t: back)
        (canvas.scale, canvas.frame, canvas.isFlat) = (screen.scale, Affine(), true)
        let bounds = CGRect(origin: .zero, size: withPadding ? e.frame.size : e.layerFrame.size)
        loom_snapshot_begin()
        screen.betweenFrames(documentOnly: true) { _ = painter.glass.capture { painter.draw(e, painter.look(e), canvas, Area(bounds), raised: true) } }
        return loom_snapshot_end(picture.id, 0, 0, Float(bounds.width), Float(bounds.height)) ? picture : nil
    }
}

final class FlightLanding: LoomFlightLandingEntry {
    let record: LoomFlightRecord
    fileprivate weak var screen: Screen?, element: Element?
    fileprivate let end: Double

    fileprivate init(_ record: LoomFlightRecord, on screen: Screen, _ element: Element, until end: Double) { (self.record, self.screen, self.element, self.end) = (record, screen, element, end) }

    fileprivate var isShown: Bool { element.map { screen?.isShown($0) == true } == true }
}

public final class Flights {
    private final class Parked {
        let serial: Int, picture: FlightPicture, drop: LoomFlightDrop
        let frame: CGRect, radii: Radii
        var dropped: Double?

        init(_ record: LoomFlightRecord, _ picture: FlightPicture) {
            let launch = record.launch
            (serial, self.picture, drop) = (record.serial, picture, launch.drop)
            frame = LoomPresentationHostPlan.parkedFrame(snapshotFrame: launch.snapshotFrame, launchFrame: launch.frame)
            radii = Radii(Double(launch.cornerRadius)).clamped(frame.size)
        }
    }

    private final class Poster {
        let picture: FlightPicture, crop: CGRect
        weak var screen: Screen?, element: Element?
        var faded: Double?

        init(_ picture: FlightPicture, over e: Element, on screen: Screen, crop: CGRect) { (self.picture, self.crop, self.screen, element) = (picture, crop, screen, e) }

        var end: Double? { faded.map { $0 + LoomPresentationHostPlan.standInFadeDuration } }
        func opacity(at time: Double) -> Double { faded.map { 1 - Poster.fade.progress(at: time - $0) } ?? 1 }

        private static let fade = LoomCurve(kind: .timing("easeInOut"), duration: LoomPresentationHostPlan.standInFadeDuration, delay: 0)
    }

    private var registry = LoomFlightRegistry<FlightLanding>()
    private var parked: [Parked] = [], posters: [Poster] = []
    private var standIns = LoomFlightStandInQueue<Poster, Element>()
    private var nextPoll: Double?

    var isIdle: Bool { registry.isEmpty && parked.isEmpty && posters.isEmpty }
    var next: Double? { isIdle ? nil : [registry.pending.map(\.deadline).min(), registry.landings.map(\.end).min(), posters.compactMap(\.end).min(), nextPoll].compactMap { $0 }.min() }
    var concealed: [Element] { registry.pending.compactMap(\.concealedElement) + registry.landings.compactMap(\.record.concealedElement) }
    func airborne(in screen: Screen) -> [Element] { registry.landings.compactMap { $0.screen === screen ? $0.element : nil } }
    var held: [FlightPicture] { registry.pending.compactMap { $0.picture as? FlightPicture } }
    var crops: [CGRect] { posters.map(\.crop) }

    func isPending(_ id: String) -> Bool { registry.isPending(id, in: self) }
    func isLanding(_ id: String) -> Bool { registry.isLanding(id, in: self) }

    @discardableResult func launch(_ launch: LoomFlightLaunch, picture: FlightPicture?, capture: Element? = nil, conceals source: Element?, from screen: Screen) -> LoomFlightRecord {
        cancelPending(launch.id, at: nil)
        let record = registry.launch(launch, picture: picture, in: self, known: [], concealedElement: source, at: screen.top.clock.now)
        for screen in screen.top.documents where screen.document.hasFlightTargets {
            if let page = screen.runtime.pageSession { record.rememberTargets(in: page) }
        }
        launch.conceals?.isHidden = true
        if source != nil && !screen.top.drawing { _ = screen.hostedPage?.conceal(in: screen, flights: self, onLaunch: true) }
        if launch.parks, let picture { parked.append(Parked(record, picture)) }
        if picture == nil, let capture, screen.top.drawing {
            record.capture = { [weak screen, weak capture] in
                guard let screen, let capture, screen.isInWindow, screen.isShown(capture) else { return nil }
                return FlightPicture.taken(of: capture, in: screen)
            }
        }
        notifyChanged()
        RenderWindows.holding(screen.top).perform { loom_host_redraw() }
        return record
    }

    func cancelPending(_ id: String, at time: Double?) {
        for record in registry.pending where record.isFlight(id, in: self) { drop(record, at: time) }
    }

    func cancel(_ id: String, animated: Bool, at time: Double) {
        cancelPending(id, at: animated ? time : nil)
        for landing in registry.landings where landing.record.isFlight(id, in: self) { land(landing) }
    }

    func step(at time: Double) {
        guard !isIdle else { return }
        for record in registry.pending where record.deadline <= time { drop(record, at: time) }
        for landing in registry.landings where landing.end <= time { land(landing) }
        posters.removeAll { poster in poster.element == nil || poster.end.map { $0 <= time } == true }
        if nextPoll.map({ $0 <= time }) == true {
            nextPoll = nil
            standIns.pollFired()
            checkStandIns(at: time)
        }
    }

    private func drop(_ record: LoomFlightRecord, at time: Double?) {
        take(record, dropping: time)
        finish(record)
    }

    private func take(_ record: LoomFlightRecord, dropping time: Double? = nil) {
        registry.take(record)
        record.capture = nil
        if let time { parked.first { $0.serial == record.serial }?.dropped = time } else { parked.removeAll { $0.serial == record.serial } }
    }

    private func land(_ landing: FlightLanding) { if registry.finish(landing) { finish(landing.record) } }

    private func finish(_ record: LoomFlightRecord) {
        registry.revealed(by: record)?.isHidden = false
        notifyChanged()
        loom_host_redraw()
    }

    public func end() {
        let records = registry.removeAll()
        for record in records { registry.revealed(by: record)?.isHidden = false }
        (parked, posters, standIns, nextPoll) = ([], [], LoomFlightStandInQueue(), nil)
        if !records.isEmpty { notifyChanged() }
    }

    public func end(in closed: Screen) {
        let documents = closed.documents
        for landing in registry.landings where documents.contains(where: { $0 === landing.screen }) { land(landing) }
    }

    private func notifyChanged() {
        #if LOOM_PORTABLE
        LoomFlights.notifyChanged()
        #endif
    }

    func update(_ screen: Screen) -> Bool {
        guard screen.document.hasFlightTargets else { return false }
        for landing in registry.landings where landing.screen === screen && !landing.isShown { land(landing) }
        guard !registry.pending.isEmpty, let back = screen.restingPlacement.inverse, let page = screen.runtime.pageSession else { return false }
        var caught = false
        let since = screen.clock.advanced
        for record in registry.pending {
            let result = record.deliver(to: page, since: since, mediaOffset: screen.clock.mediaOffset, visible: screen.restingRect, rect: back.bounds, point: back.apply)
            guard let result else { continue }
            if case .pending = result { continue }
            guard case let .landed(targets) = result else { drop(record, at: result.isExpired ? since : nil); continue }
            caught = true
            take(record)
            var ends: [UInt64: Double] = [:]
            for (id, hold) in targets {
                guard let (element, _) = page.flightPart("flightRoute", .int(Int(truncatingIfNeeded: id)), in: screen.runtime.root) else { continue }
                registry.add(FlightLanding(record, on: screen, element, until: since + hold))
                screen.painter.rowMoves.cancelEntrance(of: element)
                screen.cancelHostedRowEntrance(of: element)
                ends[id] = record.standInEnd(since: since, hold: hold)
            }
            guard !ends.isEmpty else { finish(record); continue }
            if let picture = record.picture as? FlightPicture,
               var reply = page.handle?.observe([.string("flightCovers"), .list(targets.map { .int(Int(truncatingIfNeeded: $0.0)) }), .string("mount")]) {
                while let id = reply.integer(8), let name = reply.text(), let crop = reply.rect(), let child = reply.flightMount(in: screen.runtime.root) {
                    guard let end = ends[id], screen.images.standsIn(for: name, child.layerFrame.size) else { continue }
                    posters.removeAll { $0.element === child }
                    let poster = Poster(picture, over: child, on: screen, crop: crop)
                    posters.append(poster)
                    standIns.add(poster, over: child, until: end)
                }
                checkStandIns(at: since)
            }
            notifyChanged()
        }
        return caught
    }

    private func checkStandIns(at time: Double) {
        let pass = standIns.check(at: time, covers: { poster, e in poster.screen?.isShown(e) == true }, isDrawn: { [posters] e in
            posters.first { $0.element === e }?.screen?.images.hasVisiblePixels(e.style.image, e.layerFrame.size) == true
        })
        for poster in pass.fading { poster.faded = time }
        posters.removeAll { poster in pass.dropped.contains { $0 === poster } }
        if pass.schedulesNext { nextPoll = time + LoomPresentationHostPlan.standInPollInterval }
    }

    func covers(_ screen: Screen, path: (Element) -> Value?) -> [Value] {
        posters.compactMap { poster in
            guard poster.screen === screen, let way = poster.element.flatMap(path) else { return nil }
            let r = poster.crop
            return .list([way, .int(Int(poster.picture.id)), .double(r.minX), .double(r.minY), .double(r.width), .double(r.height), .double(poster.opacity(at: screen.clock.advanced))])
        }
    }

    func picture(named name: String) -> HostPicture? { (registry.record(named: name)?.picture as? FlightPicture).map { HostPicture(id: $0.id) } }

    func holdsBack(_ e: Element) -> Bool { registry.holdsConcealed(e) || registry.landings.contains { $0.element === e } }

    func paint(on canvas: Canvas, in window: Screen) {
        guard !isIdle else { return }
        let painter = window.painter, time = painter.time
        for record in registry.pending where record.capture != nil {
            (record.picture, record.capture) = (record.capture?(), nil)
            if record.launch.parks, let picture = record.picture as? FlightPicture { parked.append(Parked(record, picture)) }
        }
        parked.removeAll { parked in parked.dropped.map { time - $0 >= parked.drop.span } == true }
        for parked in parked { paint(parked, on: canvas, at: time) }
        if parked.contains(where: { $0.dropped != nil }) || posters.contains(where: { $0.faded != nil }) { painter.again(1.0 / 60) }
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

    var totalSlide: CGPoint {
        sequence(first: self, next: \.parent).reduce(into: CGPoint.zero) { $0 = CGPoint(x: $0.x + $1.slid.x, y: $0.y + $1.slid.y) }
    }

    fileprivate var restingPlacement: Affine {
        let slide = totalSlide
        return slide == .zero ? placement : placement.then(.translation(-Double(slide.x), -Double(slide.y)))
    }

    fileprivate var restingRect: CGRect {
        guard totalSlide != .zero, let back = restingPlacement.inverse else { return visibleRect }
        return CGRect(origin: .zero, size: size).intersection(back.bounds(CGRect(origin: .zero, size: top.size)))
    }

    func canCapture(_ e: Element) -> Bool { !protects(around: e, subtree: true) && shownDocuments.values.allSatisfy { $0.canCapture($0.runtime.root) } }

    func wakeForPicture() {
        for screen in documents where screen.drawsRustPage && screen.hostedPage?.hasLeavingViews != true { screen.wakeHostedPage() }
    }

    func captureAllowed(_ e: Element, subtree: Bool) -> Bool? {
        guard permitsCapture, !painter.showsGuarded, !e.style.preventsCapture, !runtime.hasPendingChanges else { return nil }
        return (runtime.pageSession ?? session.engine.hostedSession)?.handle?.observe([.string("captureAllowed"), .string(e.style.id), .bool(subtree)])?.firstFlag
    }

    func protects(around e: Element, subtree: Bool = false, upTo stage: Screen? = nil) -> Bool {
        guard captureAllowed(e, subtree: subtree) == true else { return true }
        return hosting.map { $0.parent !== stage && $0.parent.protects(around: $0.element, upTo: stage) } == true
    }

    func leavingOutProtected<T>(_ draw: () -> T) -> T {
        let painters = documents.map(\.painter)
        painters.forEach { $0.leavesOutProtected = true }
        defer { painters.forEach { $0.leavesOutProtected = false } }
        return draw()
    }

    func documents(in e: Element) -> [Screen] {
        guard e.kind == .media else { return [] }
        return shownDocument(Painter.source(e)).map { [$0] } ?? painter.layers[ObjectIdentifier(e)]?.parts.compactMap { $0.document.flatMap { inLayers[$0.name] } } ?? []
    }

    public func betweenFrames(holdingRaised: Bool = false, holdingContent: Bool = false, documentOnly: Bool = false, _ draw: () -> Void) {
        painter.betweenFrames(holdingRaised: holdingRaised, holdingContent: holdingContent, documentOnly: documentOnly, embed: { [unowned self] name, element, canvas, rect, radii, _ in
            if let child = raised[name] {
                paint(child, in: rect, radii, on: canvas, betweenFrames: true)
                return true
            }
            if let child = lifted[name] {
                child.betweenFrames(holdingRaised: raised.values.contains { $0.screen === child }) { child.painter.paintLifted(on: canvas) }
                return true
            }
            guard let child = shownDocument(name) else { return false }
            withChildCanvas(in: rect, radii, on: canvas, inLayer: inLayers[name] != nil) { inner in
                let root: Element = child.runtime.root, look = child.painter.look(root), bounds = CGRect(origin: .zero, size: rect.size)
                inner.fill(bounds, child.paintsBackground ? child.background : .clear)
                child.painter.hold(on: inner)
                if !look.hidden { child.betweenFrames(holdingRaised: raised.values.contains { $0.screen === child }, holdingContent: lifted.values.contains { $0 === child }) { child.painter.draw(root, look, inner, inner.t.area(bounds)) } }
            }
            return true
        }, draw)
    }

    func isFlightPending(_ id: String) -> Bool { top.flights?.isPending(id) == true }
    func isFlightLanding(_ id: String) -> Bool { top.flights?.isLanding(id) == true }
    func cancelFlight(_ id: String, animated: Bool) { top.flights?.cancel(id, animated: animated, at: clock.now) }

    @discardableResult
    public func launchFlight(_ id: String, snapshotFrame: CGRect? = nil, anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1,
                      drop: LoomFlightDrop = .fade, conceals: Bool = false) -> Bool {
        guard isInWindow, let (source, local) = runtime.pageSession?.flightPart("flightSource", .string(id), in: runtime.root) else { return false }
        cancelFlight(id, animated: false)
        guard !reducesMotion else { return false }
        let launch = LoomFlightLaunch(id: id, frame: placement.bounds(local), cornerRadius: source.style.cornerRadius, snapshotFrame: snapshotFrame.map(placement.bounds),
                                      anchors: anchors.mapValues(placement.apply), parks: parks, timeout: timeout, drop: drop)
        guard launch.isVisible else { return false }
        top.openFlights().launch(launch, picture: .taken(of: source, in: self), capture: source, conceals: conceals ? source : nil, from: self)
        return true
    }

    public func launchFlight(_ arguments: [Value]) -> Bool {
        guard let id = arguments.first?.asString else { return false }
        let options = arguments.count > 1 ? arguments[1].fields ?? [:] : [:]
        return launchFlight(id, parks: options["parks"]?.isTruthy == true, timeout: options["timeout"]?.asFiniteDouble ?? 1, conceals: options["conceals"]?.isTruthy == true)
    }
}

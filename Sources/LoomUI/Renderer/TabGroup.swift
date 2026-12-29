import CLoomHost
import Foundation
import LoomCore
#if os(Linux) || os(Android) || os(Windows)
import LoomUI

extension Screen {
    var stillsTabs: Bool { hostingView == nil ? reducesMotion : LoomTabGroup.reduceMotion() }
    var tabTime: Double { hostingView == nil ? clock.now : LoomTabGroup.now() }
    var tabEventTime: Double { hostingView == nil ? clock.now : LoomTabGroup.eventTime() }
}
#else
extension Screen {
    var stillsTabs: Bool { reducesMotion }
    var tabTime: Double { clock.now }
    var tabEventTime: Double { clock.now }
}
#endif

extension TabGroupPoses.Pose: Blended {
    func blended(_ to: TabGroupPoses.Pose, _ t: Double) -> TabGroupPoses.Pose {
        TabGroupPoses.Pose(offset: CGFloat(Double(offset).blended(Double(to.offset), t)), scale: CGFloat(Double(scale).blended(Double(to.scale), t)))
    }

    func affine(_ e: Element, _ frame: CGRect) -> Affine {
        let anchor = e.style.transformAnchor, x = Double(frame.minX + frame.width * anchor.x), y = Double(frame.minY + frame.height * anchor.y)
        return Affine.translation(-x, -y).then(.scale(Double(scale), Double(scale))).then(.translation(x + Double(offset), y))
    }
}

extension CGRect: Blended {
    func blended(_ to: CGRect, _ t: Double) -> CGRect { CGRect(origin: origin.blended(to.origin, t), size: size.blended(to.size, t)) }
}

private extension LoomSegmentsTransition {
    var curve: LoomCurve? {
        switch self {
        case .immediate: return nil
        case let .spring(duration): return LoomSlideMotion.curve(over: duration)
        case let .easeOut(duration): return LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0)
        }
    }
}

final class TabGroup: LoomTabGroupSession {
    static var holdHand: (Bool) -> Void = { RenderWindows.current.hold(cursor: $0 ? UInt32(LOOM_CURSOR_CLOSED_HAND) : nil) }

    #if os(Linux) || os(Android) || os(Windows)
    static var lensEnabled: () -> Bool = { LoomTabGroup.lensEnabled() }
    #else
    static var lensEnabled: () -> Bool = { true }
    #endif

    private weak var screen: Screen?
    private(set) var icons: [Element] = []
    private var itemKeys = Set<ObjectIdentifier>()
    private var moves: [ObjectIdentifier: Track<TabGroupPoses.Pose>] = [:]
    private var place = Track(CGRect.zero)
    private var pill = Track(1.0)
    private var plate = Track(0.0)
    private var pickupFrame = CGRect.zero
    private var pickupPlate = Track(0.0)
    private var lens: TabLens?
    private var pickupLens: TabLens?
    private var isStill = false
    var magnification: CGFloat = 1
    var keepsIcons = false

    deinit {
        if isReordering { Self.holdHand(false) }
    }

    var isEmpty: Bool { items.isEmpty }
    var hasLens: Bool { state.hasGlassLens }
    var showsLens: Bool { pill.target > 0 }
    var bar: CGRect { CGRect(origin: CGPoint(x: -origin.x, y: -origin.y), size: state.contents.size) }
    var isHeld: Bool { gesture != nil }
    private var freshLens: TabLens { TabLens(followsTabs: container !== group) }

    override var runtime: LoomRustSession? { screen?.runtime }
    override var pixelScale: CGFloat { screen?.painter.scale ?? 2 }
    override var rightToLeft: Bool { screen?.rightToLeft == true }
    override var reducesMotion: Bool { screen?.stillsTabs == true }
    override var wantsLens: Bool { screen?.painter.glass.enabled == true && Self.lensEnabled() }
    override var now: TimeInterval { screen?.tabTime ?? 0 }
    override func isBusy(_ e: Element) -> Bool { screen?.isBusy(e) == true }
    override func shownOffset(of e: Element) -> CGFloat { moves[ObjectIdentifier(e)]?.value(at: screen?.clock.now ?? 0).offset ?? 0 }

    override func makeLens(_ wanted: Bool) -> Lens {
        lens = wanted ? freshLens : nil
        return wanted ? .glass : .flat
    }

    func sync(_ screen: Screen) {
        self.screen = screen
        if pickup != nil, !isReordering, pickupPlate.value(at: screen.clock.now) == 0 { dropPickup() }
        sync()
        if isStill != reducesMotion {
            isStill.toggle()
            displayChanged()
        }
        icons = lens == nil || inks == nil ? [] : LoomTabGroupElements.icons(id, in: items)
    }

    override func perform(_ step: Step) {
        guard let screen else { return }
        let time = screen.clock.now
        switch step {
        case .holds, .lifts: break
        case .leaves: itemKeys.removeAll()
        case .attaches:
            let keys = Set(state.contents.keys)
            if keys != itemKeys {
                itemKeys = keys
                moves = moves.filter { keys.contains($0.key) }
            }
        case let .grabs(grabs): Self.holdHand(grabs)
        case let .poses(index, pose, transition, shown):
            let id = ObjectIdentifier(items[index])
            if let shown { moves[id] = Track(TabGroupPoses.Pose(offset: shown, scale: pose.scale)) }
            _ = moves[id, default: Track(TabGroupPoses.Pose())].aim(pose, transition.curve, at: time)
        case let .marks(look, transition):
            let fade = transition.duration > 0 ? LoomSegmentsTransition.easeOut(transition.duration).curve : nil
            _ = place.aim(look.frame, transition.curve, at: time)
            lens?.aim(look.frame, progress: look.isLifted ? 1 : 0, animated: transition.duration > 0, at: time)
            _ = pill.aim(Double(lens == nil ? look.pill : look.lens), fade, at: time)
            _ = plate.aim(Double(look.plate), fade, at: time)
        case let .stretches(stretch, spring):
            if let bar = stretched?.bar { screen.painter.stretch(bar, stretch ?? .identity, spring) }
        case let .glows(point):
            if let bar = stretched?.bar { screen.painter.glow(bar, at: point) }
        case let .carries(frame):
            if lens != nil, pickupLens == nil { pickupLens = freshLens }
            (pickupFrame, pickupPlate) = (frame, Track(1))
            pickupLens?.aim(frame, progress: 1, animated: false, at: time)
        case let .lands(frame, transition):
            _ = pickupPlate.aim(0, transition.curve, at: time)
            pickupLens?.aim(frame, progress: 0, animated: true, at: time)
        case .drops: pickupLens = nil
        case let .reports(name, arguments):
            _ = screen.runtime.handle(name, arguments)
            if name == "tabReorder" {
                screen.layOut()
                sync(screen)
            }
        }
    }

    func pose(of e: Element, at time: Double) -> (pose: TabGroupPoses.Pose, moves: Bool)? {
        let grown = magnification != 1 && itemKeys.contains(ObjectIdentifier(e)) ? magnification : 1
        guard let move = moves[ObjectIdentifier(e)] else { return grown == 1 ? nil : (TabGroupPoses.Pose(scale: grown), false) }
        let pose = move.value(at: time), runs = move.moves(at: time)
        if !runs, pose == TabGroupPoses.Pose() { moves[ObjectIdentifier(e)] = nil }
        return (TabGroupPoses.Pose(offset: pose.offset, scale: pose.scale * grown), runs)
    }

    func look(at time: Double) -> TabLens.Look? { lens?.look(at: time) }
    func pickedLook(at time: Double) -> TabLens.Look? { pickup == nil ? nil : pickupLens?.look(at: time) }
    func holdsBack(_ e: Element) -> Bool { keepsIcons && icons.contains { $0 === e } }

    func marker(at time: Double) -> Marker {
        let plates = [(place.value(at: time), place.target.height / 2, plate.value(at: time)), (pickupFrame, 28, pickup == nil ? 0 : pickupPlate.value(at: time))]
        let moves = [place.moves(at: time), pill.moves(at: time), plate.moves(at: time), pickup != nil && pickupPlate.moves(at: time)].contains(true)
        return Marker(frame: place.value(at: time), pill: pill.value(at: time), plates: plates, moves: moves)
    }

    struct Marker {
        let frame: CGRect
        let pill: Double
        let plates: [(frame: CGRect, radius: CGFloat, opacity: Double)]
        let moves: Bool
    }
}

extension Painter {
    func drawMarker(_ tabs: TabGroup, _ c: Canvas) {
        guard !tabs.isEmpty else { return }
        let marker = tabs.marker(at: time), text = palette.ink(.token("text"), "text"), card = palette.ink(.token("card"), "card")
        if marker.moves { again(1.0 / 60) }
        drawPill(marker.frame, .smooth(marker.plates[0].radius, marker.frame.size), opacity: marker.pill, c)
        for plate in marker.plates where plate.opacity > 0 {
            let radii = Radii.smooth(plate.radius, plate.frame.size)
            let draw = { (c: Canvas) in
                c.shaded(dx: 0, dy: 2, radius: 10, Ink(0, 0, 0, 0.2)) {
                    c.fill(plate.frame, radii, card.opaque(0.85))
                    c.fill(plate.frame, radii, nil, border: 0.5, borderInk: text.opaque(0.1))
                }
                return true
            }
            let faded = c.moved(0, 0, opacity: plate.opacity)
            if plate.opacity == 1 || !faded.faded(draw) { _ = draw(faded) }
        }
    }
}

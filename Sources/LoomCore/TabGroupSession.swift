import Foundation

open class LoomTabGroupSession {
    public enum Lens { case flat, native, glass }

    public enum Step: Equatable {
        case attaches
        case leaves
        case holds(Bool)
        case grabs(Bool)
        case poses(Int, TabGroupPoses.Pose, LoomSegmentsTransition, from: CGFloat?)
        case marks(TabGroupPill, LoomSegmentsTransition)
        case stretches(LoomGlassStretch?, LoomGlassPressSpringParameters?)
        case glows(CGPoint?)
        case lifts(Int)
        case carries(CGRect)
        case lands(CGRect, LoomSegmentsTransition)
        case drops
        case reports(String, [Value])
    }

    public let id: String
    public let inks: (neutral: String, selected: String)?
    public private(set) weak var group: Element?
    public private(set) weak var container: Element?
    public private(set) var items: [Element] = []
    public private(set) var pickup: Element?
    public private(set) var stretched: (bar: Element, by: LoomGlassStretch)?
    public private(set) var state: LoomTabGroupState
    private let stateName: String
    private let overlap: CGFloat
    private var poses = TabGroupPoses()
    private var lensKind = Lens.flat
    private var lensWanted: Bool?
    private var carried = CGRect.zero

    public init?(_ document: Document) {
        guard let id = document.meta["tabGroup"]?.asString, !id.isEmpty else { return nil }
        self.id = id
        stateName = document.meta["tabGroupState"]?.asString ?? "tabGroup"
        overlap = CGFloat(document.meta["tabGroupOverlap"]?.asDouble ?? 0)
        inks = document.meta["tabGroupInk"]?.asString.flatMap { neutral in document.meta["tabGroupSelectedInk"]?.asString.map { (neutral, $0) } }
        state = LoomTabGroupState(elastic: document.meta["tabGroupElasticSelection"] == .bool(true))
    }

    open var runtime: LoomRustSession? { nil }
    open var pixelScale: CGFloat { 2 }
    open var rightToLeft: Bool { false }
    open var reducesMotion: Bool { false }
    open var wantsLens: Bool { false }
    open var stretchesBar: Bool { true }
    open var now: TimeInterval { LoomHostClock.now }

    open func isBusy(_ e: Element) -> Bool { runtime?.hasBusy == true && e.isInBusySubtree }

    open func shownOffset(of e: Element) -> CGFloat { pose(of: e).offset }

    open func makeLens(_ wanted: Bool) -> Lens { .flat }

    open func still(_ changes: () -> Void) { changes() }

    open func perform(_ step: Step) {}

    public var count: Int { state.count }
    public var selectedIndex: Int { state.selectedIndex }
    public var gesture: LoomTabGroupGesture? { state.gesture }
    public var isReordering: Bool { state.reorderGesture != nil }
    public var isLifted: Bool { state.isLifted(reduceMotion: reducesMotion) }

    public var origin: CGPoint {
        guard let group, let container, container !== group else { return .zero }
        let outer = LoomFocusTraversal.absoluteFrame(group), inner = LoomFocusTraversal.absoluteFrame(container)
        return CGPoint(x: inner.minX - outer.minX, y: inner.minY - outer.minY)
    }

    public func pose(of e: Element) -> TabGroupPoses.Pose { poses[ObjectIdentifier(e)] }

    private var settings: LoomTabGroupState.Settings { LoomTabGroupState.Settings(runtime?.value(of: stateName) ?? .null) }
    private var layout: LoomTabGroupLayout { LoomTabGroupLayout(size: state.contents.size, count: count, scale: pixelScale, rightToLeft: rightToLeft, overlap: overlap) }
    private var settling: LoomSegmentsTransition { .settlingTabs(reduceMotion: reducesMotion) }
    private var centers: [(item: ObjectIdentifier, center: CGFloat)] { items.map { (ObjectIdentifier($0), rest($0).midX) } }

    private func rest(_ e: Element) -> CGRect {
        guard let container else { return e.frame }
        let outer = LoomFocusTraversal.absoluteFrame(container)
        return LoomFocusTraversal.absoluteFrame(e).offsetBy(dx: -outer.minX, dy: -outer.minY)
    }

    private func shownCenter(_ index: Int) -> CGFloat { rest(items[index]).midX + origin.x + shownOffset(of: items[index]) }

    private func local(_ p: CGPoint) -> CGPoint {
        let frame = group.map(LoomFocusTraversal.absoluteFrame) ?? .zero
        return CGPoint(x: p.x - frame.minX, y: p.y - frame.minY)
    }

    public func sync() {
        guard let root = runtime?.root else { return }
        guard let found = LoomTabGroupElements(id, in: root) else { return leave() }
        if found.group.style.disabled || isBusy(found.group) { cancelSelection(animated: false) }
        let settings = self.settings
        let contents = LoomTabGroupState.Contents(size: LoomFocusTraversal.absoluteFrame(found.group).size, keys: found.items.map(ObjectIdentifier.init), ids: found.items.map(\.style.id))
        let change = state.change(to: settings, contents, groupChanged: group !== found.group)
        if change.cancels { cancelSelection(animated: false) }
        (group, container, items) = (found.group, found.container, found.items)
        state.apply(settings, contents)
        if change.rebuilds { poses.keep(contents.keys) }
        perform(.attaches)
        if settings.hidden { return }
        let lensChanged = followLens()
        let refresh = state.refresh(after: change, lensChanged: lensChanged, pickedUp: pickup != nil) { !poses.isPlaced(centers, pixelScale: pixelScale) }
        if refresh.placesItems { placeItems(.immediate) }
        switch refresh.selection {
        case .jumps: select(animated: false)
        case .slides: select(animated: true)
        case let .follows(reordering): mark(reordering ? settling : .immediate)
        }
    }

    private func leave() {
        guard group != nil || !items.isEmpty || stretched != nil else { return }
        cancelSelection(animated: false)
        items = []
        state.removeItems()
        (group, container) = (nil, nil)
        perform(.leaves)
    }

    public func displayChanged() {
        guard group != nil else { return }
        cancelSelection(animated: false)
        select(animated: false)
    }

    public func detach() {
        finish(.immediate)
        dropPickup()
        lensWanted = nil
        poses.reset()
    }

    public func hits(_ p: CGPoint) -> Bool {
        guard let group, !group.style.disabled, !isBusy(group), !settings.hidden, !items.isEmpty else { return false }
        let p = local(p), size = state.contents.size, radius = min(size.width, size.height) / 2
        return hypot(p.x - min(max(p.x, radius), size.width - radius), p.y - min(max(p.y, radius), size.height - radius)) <= radius
    }

    public func press(at p: CGPoint, timestamp: TimeInterval) -> Bool {
        guard hits(p) else { return false }
        beginSelection(at: local(p), timestamp: timestamp)
        return gesture != nil
    }

    public func drag(to p: CGPoint, timestamp: TimeInterval) -> Bool {
        guard gesture != nil else { return false }
        updateSelection(at: local(p), timestamp: timestamp)
        return true
    }

    public func release(at p: CGPoint) -> Bool {
        guard gesture != nil else { return false }
        endSelection(at: local(p))
        return true
    }

    public func beginSelection(at point: CGPoint, timestamp: TimeInterval) {
        _ = followLens()
        let layout = self.layout
        guard !settings.hidden, let index = state.item(at: point, in: layout, shownCenter: shownCenter) else { return }
        if gesture != nil { finish(.immediate) }
        dropPickup()
        let rest = rest(items[index]).midX + origin.x, center = state.allowsReordering ? shownCenter(index) : layout.itemFrames[index].midX
        state.press(index, at: point, center: center, resting: rest + pose(of: items[index]).offset, timestamp: timestamp, in: layout)
        if gesture?.heldPosition != nil { pose(index, offset: center - rest, .immediate) }
        perform(.holds(true))
        select(animated: true)
        if state.stretches, gesture != nil, !reducesMotion { stretch(to: point, state.barLift) } else { relax(animated: false) }
    }

    public func updateSelection(at touch: CGPoint, timestamp: TimeInterval) {
        guard gesture != nil else { return }
        let point = state.followed(touch)
        if state.stretches {
            if reducesMotion { relax(animated: false) } else { stretch(to: point, state.barPull, follows: state.barFollows(at: timestamp)) }
        }
        switch state.drag(to: point, timestamp: timestamp, in: layout) {
        case .none: break
        case .still: if state.stretches { mark(.immediate) }
        case let .selects(moved): if moved || state.stretches { select(animated: false) }
        case let .reorders(started):
            if started { pickUp() }
            guard let source = state.reorderGesture?.sourceIndex else { return }
            placeItems(settling)
            mark(source == selectedIndex ? .immediate : settling)
        }
    }

    private func pickUp() {
        relax(animated: !reducesMotion)
        perform(.grabs(true))
        select(animated: false)
        guard let source = state.reorderGesture?.sourceIndex, !reducesMotion else { return }
        pickup = items[source]
        perform(.lifts(source))
    }

    public func endSelection(at point: CGPoint) {
        guard let pressed = gesture else { return }
        if pressed.reordersTabs { return drop(at: point) }
        if pressed.isDragging { updateSelection(at: point, timestamp: now) }
        let released = gesture ?? pressed
        finish(settling)
        let choice = state.choose(released)
        select(animated: true, previews: false)
        switch choice {
        case let .repeated(index): perform(.reports("tabRepeat", [.int(index)]))
        case let .selected(index): perform(.reports("tabSelect", [.int(index), .bool(pressed.isDragging)]))
        }
        preview(animated: true)
    }

    private func drop(at point: CGPoint) {
        guard layout.keepsReorder(at: point) else { return _ = cancelSelection() }
        let shown = Dictionary(items.indices.map { (items[$0].style.id, shownCenter($0)) }, uniquingKeysWith: { $1 })
        _ = state.drag(to: point, timestamp: now, in: layout)
        guard let drag = state.reorderGesture else { return }
        let id = items[drag.sourceIndex].style.id
        state.reorder(drag)
        still {
            finish(settling, placesItems: false)
            if drag.sourceIndex != drag.destination {
                perform(.reports("tabReorder", [.int(drag.sourceIndex), .int(drag.destination)]))
                if pickup != nil, let index = items.firstIndex(where: { $0.style.id == id }), items[index] !== pickup {
                    pickup = items[index]
                    perform(.lifts(index))
                }
            }
            placeItems(settling, from: shown)
            mark(settling)
        }
    }

    @discardableResult
    public func cancelSelection(animated: Bool = true) -> Bool {
        guard let gesture else {
            if !animated { relax(animated: false) }
            if !animated, pickup != nil {
                dropPickup()
                mark(.immediate)
            }
            return false
        }
        let transition = animated ? settling : .immediate
        finish(transition)
        if gesture.reordersTabs { mark(transition) } else { select(animated: animated) }
        return true
    }

    private func finish(_ transition: LoomSegmentsTransition, placesItems: Bool = true) {
        let ended = state.endGesture()
        relax(animated: ended != nil && transition.duration > 0)
        guard let ended else { return }
        if placesItems, ended.reordersTabs || ended.heldPosition != nil { placeItems(transition) }
        if ended.reordersTabs {
            perform(.grabs(false))
            if pickup != nil, transition.duration > 0 { perform(.lands(TabGroupPill.dropped(carried), transition)) } else { dropPickup() }
        }
        perform(.holds(false))
    }

    public func dropPickup() {
        guard pickup != nil else { return }
        pickup = nil
        perform(.drops)
    }

    private func followLens() -> Bool {
        let wanted = wantsLens
        guard wanted != lensWanted else { return false }
        lensWanted = wanted
        finish(.immediate)
        dropPickup()
        lensKind = makeLens(wanted)
        state.hasGlassLens = lensKind == .glass
        for index in items.indices { pose(index, scale: 1, .immediate) }
        return true
    }

    private func stretch(to point: CGPoint, _ spring: LoomGlassPressSpringParameters?, follows: Bool = true) {
        guard stretchesBar, let group, let stretch = state.barStretch(to: point) else { return }
        if follows {
            stretched = (group, stretch)
            perform(.stretches(stretch, spring))
        }
        if state.hasGlassLens { perform(.glows(point)) }
    }

    private func relax(animated: Bool) {
        guard let bar = stretched?.bar else { return }
        if state.hasGlassLens { perform(.glows(nil)) }
        perform(.stretches(nil, animated ? state.barDrop : nil))
        stretched = animated ? (bar, .identity) : nil
    }

    private func select(animated: Bool, previews: Bool = true) {
        let lensChanged = followLens(), still = reducesMotion, animated = animated && !still && !lensChanged
        for index in items.indices { pose(index, scale: state.itemScale(index, nativeLens: lensKind != .flat, reduceMotion: still), .selectingTab(animated: animated)) }
        mark(.selectingTab(animated: animated))
        if previews { preview(animated: animated) }
    }

    private func preview(animated: Bool) {
        if let index = state.updatePreview() { perform(.reports("tabPreview", [.int(index), .bool(animated)])) }
    }

    private func placeItems(_ transition: LoomSegmentsTransition, from shown: [String: CGFloat] = [:]) {
        let layout = self.layout, origin = origin.x, dragged = state.reorderGesture?.sourceIndex
        for (index, e) in items.enumerated() {
            let rest = rest(e), center = rest.midX + origin, offset = state.itemCenter(index, width: rest.width, in: layout) - center
            pose(index, offset: offset, index == dragged ? .immediate : transition, from: shown[e.style.id].map { $0 - center })
            if index == dragged, pickup != nil {
                carried = LoomTabGroupLayout.lifted(rest.offsetBy(dx: offset + e.style.offsetX, dy: e.style.offsetY), nativeLens: lensKind == .native)
                perform(.carries(carried))
            }
        }
        poses.place(centers, pixelScale: pixelScale)
    }

    private func pose(_ index: Int, offset: CGFloat? = nil, scale: CGFloat? = nil, _ transition: LoomSegmentsTransition, from shown: CGFloat? = nil) {
        guard poses.set(ObjectIdentifier(items[index]), offset: offset, scale: scale) || shown != nil else { return }
        perform(.poses(index, pose(of: items[index]), transition, from: shown))
    }

    private func mark(_ transition: LoomSegmentsTransition) {
        guard group != nil else { return }
        let pill = state.pill(in: layout, nativeLens: lensKind != .flat, reduceMotion: reducesMotion, origin: origin, press: stretched?.by) { (rest(items[$0]), pose(of: items[$0]).offset) }
        perform(.marks(pill, transition))
    }
}

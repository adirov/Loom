import Foundation
import LoomBridge
import LoomCore
import LoomGeometry

public final class LoomNativeSlotRegistry {
    enum Receipt { case pending, ready }
    func receipt(for element: Element) -> Receipt { host(of: element) == nil ? .pending : .ready }

    private final class Slot {
        let element: Element
        var control: LoomNativeControl?
        var host: LoomHost?
        var frame = CGRect.zero
        private(set) var isAdopted = false
        var updated: (stamp: LoomHostedStamp, frame: CGRect)?
        private var playing: Bool? = false
        var visibleSince = 0.0
        var isPlaying: Bool { playing == true }

        init(_ element: Element) { self.element = element }

        func adopt(_ control: LoomNativeControl) { (self.control, isAdopted, playing) = (control, true, nil) }

        func takesUpdate(_ theme: LoomTheme) -> Bool {
            let stamp = LoomHostedStamp(style: element.styleStamp, theme: theme.identity, size: frame.size)
            let refresh = LoomHostedRefresh(isStale: updated?.stamp != stamp, resizeOnly: false)
            guard refresh.updates(place: element.kind == .media ? frame : nil, last: updated?.frame) else { return false }
            updated = (stamp, frame)
            return true
        }

        func takePlayback(from previous: Slot) {
            guard previous.control === control else { return previous.setPlaying(false) }
            (playing, previous.playing) = (previous.playing, false)
        }

        func setPlaying(_ value: Bool) {
            guard playing != value else { return }
            playing = value
            (control as? LoomNativePlaybackControl)?.setPlayable(value)
        }
    }

    private weak var parent: LoomHost?
    private let factory: LoomNativeControlFactory
    private let attach: (LoomHost, LoomHost) -> Void
    private let onChange: (Element, Value) -> Void
    var onPlaybackEvent: ((Element, Value) -> Void)?
    var onPlace: ((_ element: Element, _ control: LoomNativeControl, _ frame: CGRect, _ created: Bool) -> Void)?
    var animates = false
    private var slots: [ObjectIdentifier: Slot] = [:]
    private var owners: [ObjectIdentifier: Slot] = [:]
    private var adopted: [String: LoomNativeControl] = [:]
    private var retired: [Slot] = []

    public init(host: LoomHost, factory: @escaping LoomNativeControlFactory,
                attach: @escaping (_ parent: LoomHost, _ child: LoomHost) -> Void,
                onChange: @escaping (Element, Value) -> Void) {
        parent = host
        self.factory = factory
        self.attach = attach
        self.onChange = onChange
    }

    deinit {
        for slot in owners.values { detach(slot) }
    }

    func retireAll() { (retired, slots, adopted) = (retired + slots.values, [:], [:]) }
    func removeRetired() { while !retired.isEmpty { detach(retired.removeLast()) } }

    @discardableResult
    public func mount(_ element: Element, frame: CGRect, theme: LoomTheme, animated: Bool = false) -> LoomNativeControl? {
        guard let parent else { return nil }
        let id = ObjectIdentifier(element)
        let existing = slots[id], known = existing?.host
        let slot = existing ?? Slot(element)
        slot.frame = frame
        if existing == nil {
            slots[id] = slot
            if let control = adopted.removeValue(forKey: element.style.id) {
                slot.adopt(control)
            } else {
                slot.control = factory(element) { [weak self, weak slot] value in
                    guard let self, let slot, self.slots[id] === slot else { return }
                    self.onChange(slot.element, value)
                }
            }
            if slot.control == nil, slots[id] === slot { slots.removeValue(forKey: id) }
        }
        guard let control = slot.control, synchronizeHost(of: slot, id: id, in: parent) else { return nil }
        let updates = slot.takesUpdate(theme)
        if updates { control.update(element, theme: theme, animated: existing != nil && (animated || animates)) }
        return !updates || synchronizeHost(of: slot, id: id, in: parent) ? place(slot, id: id, created: slot.host !== known) : nil
    }

    func isPlaced(_ element: Element, at frame: CGRect) -> Bool { slots[ObjectIdentifier(element)].map { $0.frame == frame } ?? true }

    func move(_ element: Element, to frame: CGRect) {
        let id = ObjectIdentifier(element)
        guard let slot = slots[id], slot.frame != frame else { return }
        slot.frame = frame
        _ = place(slot, id: id, created: false)
    }

    private func place(_ slot: Slot, id: ObjectIdentifier, created: Bool) -> LoomNativeControl? {
        guard let control = slot.control, let host = slot.host else { return nil }
        let requested = slot.frame
        let placement = control.frame(for: requested)
        guard slots[id] === slot, slot.host === host, control.mountHost === host else { return nil }
        guard slot.frame == requested else { return control }
        if let framed = control as? LoomHostFramedControl {
            framed.slotChanged(placement)
        } else if host.frame != placement {
            if let onPlace { onPlace(slot.element, control, placement, created) } else { host.frame = placement }
        }
        return slots[id] === slot && slot.host === host && control.mountHost === host ? control : nil
    }

    private func synchronizeHost(of slot: Slot, id: ObjectIdentifier, in parent: LoomHost) -> Bool {
        guard slots[id] === slot, let control = slot.control else { return false }
        if slot.host !== control.mountHost {
            detach(slot)
            guard slots[id] === slot else { return false }
            if slot.host == nil {
                let host = control.mountHost
                let key = ObjectIdentifier(host)
                slot.host = host
                if let previous = owners.updateValue(slot, forKey: key) {
                    previous.host = nil
                    slot.takePlayback(from: previous)
                    guard slot.host === host else { return false }
                }
                if let onPlaybackEvent, let player = control as? LoomMediaPlaybackControl {
                    player.onPlaybackEvent = { [weak slot] event in
                        guard let slot, let host = slot.host, slot.control?.mountHost === host else { return }
                        onPlaybackEvent(slot.element, event)
                    }
                    guard slot.host === host else { return false }
                }
                attach(parent, host)
                if owners[key] == nil { remove(host) }
            }
        }
        return slots[id] === slot && slot.host === control.mountHost
    }

    func syncPlayback(_ playable: (Element, LoomHost, LoomNativePlaybackControl) -> Bool,
                      admits: (LoomHost, inout Double) -> Bool) -> Bool {
        var waits = false
        for slot in owners.values {
            guard let player = slot.control as? LoomNativePlaybackControl,
                  let host = slot.host, player.mountHost === host else { continue }
            let plays = playable(slot.element, host, player)
            if !plays { slot.visibleSince = 0 }
            if plays, !slot.isPlaying, !admits(host, &slot.visibleSince) { waits = true; continue }
            slot.setPlaying(plays)
        }
        return waits
    }

    func clipsToScrollViewport(_ element: Element) -> Bool { slots[ObjectIdentifier(element)]?.control?.clipsToScrollViewport == true }

    public func host(of element: Element) -> LoomHost? { slots[ObjectIdentifier(element)]?.host }
    public func hosts(within container: Element) -> [LoomHost] {
        owners.values.compactMap { LoomShakeMotion.isDescendant($0.element, of: container) ? $0.host : nil }
    }
    func element(of host: LoomHost) -> Element? { owners[ObjectIdentifier(host)]?.element }

    func focusTarget(of element: Element) -> LoomFocusTarget? {
        guard let slot = slots[ObjectIdentifier(element)], let host = slot.host,
              let input = slot.control as? LoomFocusProvider, input.mountHost === host else { return nil }
        return input.focusTarget
    }

    func forgetUpdates() { slots.values.forEach { $0.updated = nil } }

    public func control(of element: Element) -> LoomNativeControl? { slots[ObjectIdentifier(element)]?.control }

    public func adopt(_ control: LoomNativeControl, forElementId id: String, _ element: Element?) {
        adopted[id] = control
        guard let element, let slot = slots[ObjectIdentifier(element)] else { return }
        guard slot.control !== control else { return adopted[id] = nil }
        unmount(element)
    }

    public func unmount(_ element: Element) { unmount(element, later: false) }

    func unmount(_ element: Element, later: Bool) {
        guard let slot = slots.removeValue(forKey: ObjectIdentifier(element)) else { return }
        if later { retired.append(slot) } else { detach(slot) }
    }

    public func release(_ element: Element) -> LoomHost? {
        guard let slot = slots.removeValue(forKey: ObjectIdentifier(element)), let host = slot.host else { return nil }
        slot.host = nil
        owners.removeValue(forKey: ObjectIdentifier(host))
        return host
    }

    func wasAdopted(_ element: Element) -> Bool { slots[ObjectIdentifier(element)]?.isAdopted == true }

    func retire(_ element: Element) -> LoomHost? {
        slots[ObjectIdentifier(element)]?.setPlaying(false)
        return release(element)
    }

    func hitPolicy(for host: LoomHost) -> LoomNativeHitPolicy { owners[ObjectIdentifier(host)]?.control?.hitPolicy ?? .view }

    private func remove(_ host: LoomHost) {
        let holder = (host as? LoomPlatformView)?.superview
        if let owner = holder as? LoomView ?? (holder as? LoomPresentationHost)?.owner, owner !== parent { return }
        host.removeFromSuperview()
    }

    private func detach(_ slot: Slot) {
        guard let host = slot.host else { return }
        slot.host = nil
        owners.removeValue(forKey: ObjectIdentifier(host))
        remove(host)
        if slot.host == nil { slot.setPlaying(false) }
    }
}

struct LoomPageSlots {
    struct CubeFace {
        let container: UInt64, index: Int, frame: CGRect, state: LoomCubeState
    }
    struct Mount {
        let rank: Int, element: Element, ancestors: [Element], scrolls: [(Element, ArraySlice<Int>)]
        let pin: UInt64, flags: UInt8, level: Float, pathOpacity: Double?, pose: LoomTransform3D?, slide: CGPoint?, cube: CubeFace?
    }
    private weak var source: LoomBridgeObject?
    private var cursor = 0, fields: [UInt64: Int] = [:]
    private(set) var mounts: [UInt64: Mount] = [:]
    var elements: [Element] { mounts.values.sorted { $0.rank < $1.rank }.map(\.element) }

    func media(on page: UInt64, _ visit: (UInt64, Element) -> Void) {
        guard source?.id == page, cursor != 0 else { return }
        for (id, mount) in mounts where mount.element.kind == .media { visit(id, mount.element) }
    }

    mutating func invalidate() { cursor = 0 }
    mutating func update(_ page: LoomBridgeObject, _ kinds: [Value], _ document: Document, _ children: [String: LoomChildDocument], controls: Bool = false, presented: [(key: Int, element: Element)] = [], follows: (Element) -> Bool, remove: (Element) -> Void) -> Bool? {
        let same = page === source
        guard var data = page.observe([.string("mediaSlots"), .list(kinds), .int(same ? cursor : 0), .bool(controls), .list(presented.map { .int($0.key) })]),
              let next = data.integer(8), let count = data.count(), let released = data.count() else { return nil }
        if same, next == cursor, count == 0, released == 0, data.isAtEnd { return false }
        if !same || released == Int(UInt32.max) {
            if !same { for mount in mounts.values { remove(mount.element) }; mounts.removeAll() }
            fields.removeAll()
        } else {
            for _ in 0..<released {
                guard let key = data.integer(8) else { return nil }
                if let old = mounts.removeValue(forKey: key) { remove(old.element) }
                fields[key] = nil
            }
        }
        var stale = released == Int(UInt32.max) ? Set(mounts.keys) : []
        for _ in 0..<count {
            guard let length = data.count(), var r = data.slice(length), let rank = r.count(), let kind = r.byte().flatMap(NodeKind.init(rawValue:)), let id = r.integer(8) else { return nil }
            stale.remove(id)
            if kind == .textField && !controls { guard r.isAtEnd else { return nil }; fields[id] = rank; continue }
            guard let index = r.count(), document.nodes.indices.contains(index), document.nodes[index].kind == kind,
                  let pin = r.integer(8), let frame = r.rect(), let opacity = r.double(), let flags = r.byte(), let own = r.counts(), let clips = r.count() else { return nil }
            var chain: [Element] = [], scrolls: [(Element, ArraySlice<Int>)] = [], style = Style()
            for _ in 0..<clips {
                guard let tag = r.byte() else { return nil }
                if tag == 3 {
                    guard let at = r.count(), presented.indices.contains(at) else { return nil }
                    chain.append(presented[at].element); continue
                }
                guard tag <= 5, let depth = r.count(), depth <= own.count, let rect = r.rect(), let radius = r.double(), let corners = r.value(), let path = r.value() else { return nil }
                let clip = Element.slotAncestor(tag == 0 ? .zstack : tag == 2 ? .scroll : .hscroll, rect, corners: corners, path: path, radius: radius, clips: tag != 1 || chain.contains { $0.kind == .scroll }, hidden: tag == 5)
                scrolls.append((clip, own[depth...])); chain.append(clip)
            }
            if opacity != 1 { chain.insert(.slotAncestor(.zstack, .zero, corners: .null, radius: 0, clips: false, opacity: opacity), at: 0) }
            for (e, above) in zip(chain, chain.dropFirst()) { e.adoptSlot(e.frame, under: above) }
            var pose: LoomTransform3D?
            if flags & 4 != 0 {
                guard let motion = r.rect() else { return nil }
                pose = .identity.translatedBy(x: motion.origin.x, y: motion.origin.y, z: 0).scaledBy(x: motion.size.width, y: motion.size.height, z: 1)
            }
            if flags & 32 != 0 {
                guard let matrix = LoomTransform3D(loom: .list((0..<16).compactMap { _ in r.double().map(Value.double) })) else { return nil }
                pose = pose?.concatenating(matrix) ?? matrix
            }
            var slide: CGPoint?, cube: CubeFace?
            if flags & 64 != 0 { guard let x = r.double(), let y = r.double() else { return nil }; slide = CGPoint(x: x, y: y) }
            var pathOpacity: Double?
            if flags & 128 != 0 {
                guard let fade = r.double(), let scale = r.double() else { return nil }
                pathOpacity = fade
                style.apply(.scale, .double(scale))
            }
            guard let still = r.double(), let level = r.double(), let locals = r.values(), let size = r.count(), var props = r.slice(size),
                  let leaf = props.readLeaf(into: &style, keepsRounding: true), leaf.kind == kind else { return nil }
            if !r.isAtEnd {
                guard let container = r.integer(8), let side = r.count(), let bounds = r.rect(), let state = r.value().flatMap(LoomCubeState.init), r.isAtEnd else { return nil }
                cube = CubeFace(container: container, index: side, frame: bounds, state: state)
            }
            if document.hasScrollPaths { style.apply(.scrollPath, .null) }
            if flags & 16 != 0 { style.disabled = true }
            var former = mounts[id]?.element
            if kind == .media, let old = former, old.style.image != style.image, children[old.style.image] != nil || children[style.image] != nil {
                remove(old)
                former = nil
            }
            style.opacity = former.map(follows) == true ? level : still
            let e = Element.hostedTarget(former, node: Int32(index), props: document.nodes[index].props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: kind)
            e.adoptSlot(frame, under: chain.first); scrolls.append((e, own[...]))
            mounts[id] = Mount(rank: rank, element: e, ancestors: chain, scrolls: scrolls, pin: pin, flags: flags, level: Float(level), pathOpacity: pathOpacity, pose: pose, slide: slide, cube: cube)
        }
        guard data.isAtEnd else { return nil }
        for id in stale { if let old = mounts.removeValue(forKey: id) { remove(old.element) } }
        source = page; cursor = Int(truncatingIfNeeded: next)
        return true
    }

    func order(_ field: (UInt64) -> Element?) -> [ObjectIdentifier: Int]? {
        guard !mounts.isEmpty else { return nil }
        var ranks = Dictionary(uniqueKeysWithValues: mounts.values.map { (ObjectIdentifier($0.element), $0.rank) })
        for (key, rank) in fields { if let e = field(key) { ranks[ObjectIdentifier(e)] = rank } }
        return ranks
    }
}

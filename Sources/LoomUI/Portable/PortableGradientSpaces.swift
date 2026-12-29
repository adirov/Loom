#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public final class LoomSurfaceGradientSpaces: LoomGradientSpaceStore {
    private final class Slot: LoomGradientSpaceLayer {
        weak var element: Element?
        var laid: CGRect?
        var version = 0
        var extent: (top: CGFloat, height: CGFloat)?
        private(set) var colors: [LoomColor]?

        init(_ element: Element) { self.element = element }

        func gradientExtent(in root: Void) -> (top: CGFloat, height: CGFloat)? { extent }
        func showGradientColors(_ colors: [LoomColor]?) { self.colors = colors }
    }

    private let spaces = LoomGradientSpaces<Slot>()
    private var slots: [ObjectIdentifier: Slot] = [:]
    private var room = 32
    private var version = 0

    package var revision: (version: Int, count: Int) { (version, spaces.count) }
    package var registrations: [(name: String, offset: CGFloat, generation: Int)] {
        spaces.registrations
    }
    package func color(in name: String) -> ((CGFloat) -> LoomColor)? { spaces.color(in: name) }

    public func colors(of element: Element, gradient: Value, top: CGFloat, height: CGFloat) -> [LoomColor]? {
        guard case let .record(g) = gradient, let name = g["space"]?.asString, !name.isEmpty else { return nil }
        let slot = slot(element), laid = Self.laid(element)
        if slot.laid != laid || slot.version != version {
            (slot.laid, slot.version, slot.extent) = (laid, version, (top, height))
        }
        spaces.bind(slot, space: name, samples: LoomGradientSampling.samples(g), sampleAt: LoomGradientSampling.sampleAt(g))
        spaces.resample(slot, in: ())
        return slot.colors
    }

    func set(_ name: String, offset: CGFloat, color: @escaping (CGFloat) -> LoomColor) {
        version &+= 1
        spaces.set(name, offset: offset, color: color)
    }

    func move(_ name: String, offset: CGFloat) -> Bool {
        guard spaces.move(name, offset: offset) else { return false }
        version &+= 1
        return true
    }

    func remove(_ name: String) -> Bool { spaces.remove(name) }

    var count: Int { slots.count }

    private func slot(_ element: Element) -> Slot {
        let id = ObjectIdentifier(element)
        if let known = slots[id], known.element === element { return known }
        if let gone = slots[id] { _ = spaces.unbind(gone) }
        if slots.count >= room { prune() }
        let made = Slot(element)
        slots[id] = made
        return made
    }

    private static func laid(_ element: Element) -> CGRect {
        var frame = element.frame, next = element.layoutParent
        while let parent = next {
            frame = frame.offsetBy(dx: parent.frame.minX, dy: parent.frame.minY)
            next = parent.layoutParent
        }
        return frame
    }

    private func prune() {
        for (id, slot) in slots where slot.element == nil {
            _ = spaces.unbind(slot)
            slots[id] = nil
        }
        room = max(32, slots.count * 2)
    }
}

extension LoomView {
    var gradientSpaceStore: LoomGradientSpaceStore { gradientSpaces }
    func gradientSpaceDidChange(_ name: String) { LoomHostMotion.requestFrame(in: window) }
}
#endif

import Foundation
import LoomCore

struct LoomPlainViews {
    static let largestTree = 64

    private static let lastGeneration: UInt16 = 1 << 12
    private var hosted: UInt64
    private var generation: UInt16 = 1

    init(hosting kinds: Set<NodeKind>) {
        hosted = Self.bits(kinds)
    }

    mutating func host(_ kinds: Set<NodeKind>) {
        hosted = Self.bits(kinds)
        generation = generation >= Self.lastGeneration ? 1 : generation + 1
    }

    @inline(__always) func hosts(_ kind: NodeKind) -> Bool {
        hosted & UInt64(1) << kind.rawValue != 0
    }

    func isPlain(_ e: Element) -> Bool {
        let known = e.cullPlain
        if known >> 1 == generation { return known & 1 == 1 }
        var budget = Self.largestTree
        let plain = drawsInFrame(e, &budget)
        e.cullPlain = generation << 1 | (plain ? 1 : 0)
        return plain
    }

    private func drawsInFrame(_ e: Element, _ budget: inout Int) -> Bool {
        budget -= 1
        let kind = e.kind
        if budget < 0 || kind == .textField || kind.isScroll || kind == .list || kind == .hlist || kind == .particles || hosts(kind) || !e.style.drawsInFrame { return false }
        let children = e.children
        var i = 0
        while i < children.count {
            if !drawsInFrame(children[i], &budget) { return false }
            i += 1
        }
        return true
    }

    private static func bits(_ kinds: Set<NodeKind>) -> UInt64 {
        kinds.reduce(0) { $0 | UInt64(1) << $1.rawValue }
    }
}

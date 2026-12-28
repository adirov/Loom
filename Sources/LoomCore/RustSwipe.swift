import CLoomBridge
import Foundation
import LoomBridge

package struct LoomRustSwipe {
    package enum Kind: Int { case row, drag, view }

    package struct Held {
        package let kind: Kind, id: Int, node: Int32, moved: CGFloat
        package let samples: LoomSwipeSamples

        init?(_ value: Value) {
            guard case let .list(items) = value, items.count == 5, case let .int(code) = items[0], let kind = Kind(rawValue: code), case let .int(id) = items[1],
                  case let .int(node) = items[2], case let .double(moved) = items[3], let samples = LoomSwipeSamples(items[4]) else { return nil }
            (self.kind, self.id, self.node, self.moved, self.samples) = (kind, id, Int32(truncatingIfNeeded: node), CGFloat(moved), samples)
        }
    }

    package struct Call {
        package let id: Int, node: Int32, argument: Value

        package init?(_ value: Value) {
            guard case let .list(items) = value, items.count == 3, case let .int(id) = items[0], case let .int(node) = items[1] else { return nil }
            (self.id, self.node) = (id, Int32(truncatingIfNeeded: node))
            if case let .list(report) = items[2] { argument = LoomSwipeSamples.report(report) } else { argument = items[2] }
        }

        package var isReport: Bool { argument.asInt == nil }
    }

    package var id: Int
    package let node: Int32, isOpen: Bool, rightToLeft: Bool, run: LoomSwipeRun, delivered: Bool, tracking: Bool, pressed: Int?, aimed: Bool, deadline: Double?, needsIcons: Bool
    package var icons: [Value] = []

    package init(id: Int, isOpen: Bool, rightToLeft: Bool, run: LoomSwipeRun, delivered: Bool, tracking: Bool, pressed: Int?, aimed: Bool, deadline: Double?) {
        (self.id, node, self.isOpen, self.rightToLeft, self.run) = (id, 0, isOpen, rightToLeft, run)
        (self.delivered, self.tracking, self.pressed, self.aimed, self.deadline, needsIcons) = (delivered, tracking, pressed, aimed, deadline, false)
    }

    init?(_ value: Value) {
        guard case let .list(items) = value, items.count == 15, case let .int(id) = items[0], case let .int(node) = items[1], case let .double(direction) = items[4],
              case let .double(time) = items[5], case let .int(motion) = items[6], case let .int(pressed) = items[10], let samples = LoomSwipeSamples(items[13]),
              let object = try? LoomBridgeObject(LoomBridgeAnswer(id: UInt64(bitPattern: Int64(motion)), length: 0, state: LOOM_BRIDGE_DONE)) else { return nil }
        (self.id, self.node, isOpen, rightToLeft) = (id, Int32(truncatingIfNeeded: node), items[2].isTruthy, items[3].isTruthy)
        run = LoomSwipeRun(direction: CGFloat(direction), time: time, motion: LoomSwipeMotion(object), awaitsUpdate: items[7].isTruthy, samples: samples)
        (delivered, tracking, self.pressed, aimed, deadline) = (items[8].isTruthy, items[9].isTruthy, pressed < 0 ? nil : pressed, items[11].isTruthy, items[12].asDouble)
        needsIcons = items[14].isTruthy
    }

    package static func read(_ values: [Value]) -> (rows: [LoomRustSwipe], held: Held?, calls: [Call])? {
        guard values.count == 3, case let .list(rows) = values[0], case let .list(calls) = values[2] else { return nil }
        return (rows.compactMap { LoomRustSwipe($0) }, Held(values[1]), calls.compactMap { Call($0) })
    }

    package var value: Value {
        .list([.int(id), .int(0), .bool(isOpen), .bool(rightToLeft), .double(Double(run.direction)), .double(run.time), .int(Int(bitPattern: UInt(run.motion.object?.id ?? 0))),
               .bool(run.awaitsUpdate), .bool(delivered), .bool(tracking), .int(pressed ?? -1), .bool(aimed), deadline.map { .double($0) } ?? .null, run.samples.value, .list(icons)])
    }
}

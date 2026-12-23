#if DEBUG || LOOM_BENCH || LOOM_PORTABLE
import Foundation
import LoomGeometry

struct GPUIRoundedBox: Equatable {
    private static let maximumCommands = 16
    private static let tolerance = 1e-4
    private static let bend = 1 - 0.5522847498
    private static let ways: [SIMD2<Double>] = [SIMD2(1, 0), SIMD2(0, 1), SIMD2(-1, 0), SIMD2(0, -1)]

    var sides: SIMD4<Double>
    var radii: SIMD4<Double>

    var rect: CGRect { CGRect(x: sides.x, y: sides.y, width: sides.z, height: sides.w) }

    init(sides: SIMD4<Double>, radii: SIMD4<Double>) {
        self.sides = sides
        self.radii = radii
    }

    init?(_ outline: GPUIOutline) {
        let commands = outline.commands, box = outline.box, shortest = Double(min(box.width, box.height))
        guard commands.count <= Self.maximumCommands, shortest > 0, commands.first?.verb == .move, commands.last?.verb == .close else { return nil }
        self.init(sides: SIMD4(Double(box.minX), Double(box.minY), Double(box.width), Double(box.height)), radii: .zero)
        for command in commands where command.verb == .cubic {
            let isRight = command.first.x + command.second.x > box.minX + box.maxX, isLow = command.first.y + command.second.y > box.minY + box.maxY
            let index = isLow ? isRight ? 2 : 3 : isRight ? 1 : 0, corner = corner(index)
            radii[index] = max(abs(Double(command.third.x) - corner.x), abs(Double(command.third.y) - corner.y))
        }
        let start = commands[0].first, gaps = [start.y - box.minY, box.maxX - start.x, box.maxY - start.y, start.x - box.minX]
        guard radii.max() <= shortest / 2 + Self.tolerance, let side = gaps.firstIndex(where: { Double($0) <= Self.tolerance }) else { return nil }
        let drawn = Self.steps(Array(commands[1 ..< commands.count - 1]), from: start), own = Self.steps(self.commands(after: side), from: start)
        guard drawn.count == own.count, zip(drawn, own).allSatisfy(Self.agree) else { return nil }
    }

    static func morph(_ outlines: [GPUIOutline]) -> [GPUIRoundedBox]? {
        let boxes = outlines.compactMap { GPUIRoundedBox($0) }
        guard boxes.count == outlines.count else { return nil }
        for index in boxes.indices.dropFirst() {
            let first = outlines[index - 1], last = outlines[index], from = boxes[index - 1], to = boxes[index]
            guard first.matches(last), let half = GPUIRoundedBox(first.mixed(with: last, by: 0.5)),
                  isSmall(half.sides - (from.sides + to.sides) / 2), isSmall(half.radii - (from.radii + to.radii) / 2) else { return nil }
        }
        return boxes
    }

    func radii(scale: CGFloat, flipped: Bool) -> GPUIRadii {
        let shown = SIMD4<Float>(pointwiseMax(radii, .zero) * Double(scale))
        return flipped ? GPUIRadii(topLeft: shown.x, topRight: shown.y, bottomRight: shown.z, bottomLeft: shown.w)
            : GPUIRadii(topLeft: shown.w, topRight: shown.z, bottomRight: shown.y, bottomLeft: shown.x)
    }

    private static func isSmall<Gap: SIMD>(_ gap: Gap) -> Bool where Gap.Scalar == Double { gap.max() <= tolerance && gap.min() >= -tolerance }

    private static func meet(_ a: CGPoint, _ b: CGPoint) -> Bool { isSmall(SIMD2(Double(a.x - b.x), Double(a.y - b.y))) }

    private static func agree(_ a: GPUIPathCommand, _ b: GPUIPathCommand) -> Bool {
        a.verb == b.verb && meet(a.first, b.first) && meet(a.second, b.second) && meet(a.third, b.third)
    }

    private static func steps(_ commands: [GPUIPathCommand], from start: CGPoint) -> [GPUIPathCommand] {
        var place = start
        return (commands + [.init(verb: .line, first: start)]).filter { command in
            defer { place = command.verb == .cubic ? command.third : command.first }
            return command.verb != .line || !meet(command.first, place)
        }
    }

    private func corner(_ index: Int) -> SIMD2<Double> {
        SIMD2(sides.x + (index == 1 || index == 2 ? sides.z : 0), sides.y + (index > 1 ? sides.w : 0))
    }

    private func commands(after side: Int) -> [GPUIPathCommand] {
        (side + 1 ... side + 4).flatMap { turn -> [GPUIPathCommand] in
            let index = turn % 4, corner = corner(index), entry = Self.ways[(index + 3) % 4] * -radii[index], exit = Self.ways[index] * radii[index]
            func point(_ reach: SIMD2<Double>) -> CGPoint { CGPoint(x: corner.x + reach.x, y: corner.y + reach.y) }
            guard radii[index] > 0 else { return [.init(verb: .line, first: point(.zero))] }
            return [.init(verb: .line, first: point(entry)),
                    .init(verb: .cubic, first: point(entry * Self.bend), second: point(exit * Self.bend), third: point(exit))]
        }
    }
}

extension CGRect {
    func isNear(_ other: CGRect) -> Bool {
        abs(minX - other.minX) < 1e-6 && abs(minY - other.minY) < 1e-6 && abs(maxX - other.maxX) < 1e-6 && abs(maxY - other.maxY) < 1e-6
    }
}

extension GPUIMirrorSpace {
    static func keepsRound(_ transform: CGAffineTransform) -> Bool {
        isAligned(transform) && GPUIShapeClip.keepsRound(horizontal: transform.a, vertical: transform.d)
    }

    func placed(_ box: GPUIRoundedBox) -> (rect: CGRect, radii: GPUIRadii) { (rect(box.rect), box.radii(scale: scale, flipped: flipped)) }
}
#endif

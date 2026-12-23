import LoomCore
import XCTest
@testable import LoomUI

final class GPUIRoundedBoxTests: XCTestCase {
    private let bubble = GPUIRoundedBox(sides: SIMD4(10, 20, 200, 60), radii: SIMD4(18, 12, 4, 6))

    private func move(_ x: Double, _ y: Double) -> GPUIPathCommand { .init(verb: .move, first: CGPoint(x: x, y: y)) }
    private func line(_ x: Double, _ y: Double) -> GPUIPathCommand { .init(verb: .line, first: CGPoint(x: x, y: y)) }

    private func turn(_ from: SIMD2<Double>, around corner: SIMD2<Double>, to end: SIMD2<Double>, bend: Double = 0.5522847498) -> GPUIPathCommand {
        let first = from + (corner - from) * bend, second = end + (corner - end) * bend
        return .init(verb: .cubic, first: CGPoint(x: first.x, y: first.y), second: CGPoint(x: second.x, y: second.y), third: CGPoint(x: end.x, y: end.y))
    }

    private func layerPath(_ box: GPUIRoundedBox, bend: Double = 0.5522847498) -> [GPUIPathCommand] {
        let low = SIMD2(box.sides.x, box.sides.y), high = low + SIMD2(box.sides.z, box.sides.w), r = box.radii
        var path = [move(low.x + r.x, low.y)]
        func corner(_ entry: SIMD2<Double>, _ corner: SIMD2<Double>, _ exit: SIMD2<Double>) {
            path.append(line(entry.x, entry.y))
            guard entry != corner else { return }
            path += [line(entry.x, entry.y), turn(entry, around: corner, to: exit, bend: bend)]
        }
        corner(SIMD2(high.x - r.y, low.y), SIMD2(high.x, low.y), SIMD2(high.x, low.y + r.y))
        corner(SIMD2(high.x, high.y - r.z), high, SIMD2(high.x - r.z, high.y))
        corner(SIMD2(low.x + r.w, high.y), SIMD2(low.x, high.y), SIMD2(low.x, high.y - r.w))
        corner(SIMD2(low.x, low.y + r.x), low, SIMD2(low.x + r.x, low.y))
        return path + [.init(verb: .close)]
    }

    private func graphicsPath(_ low: SIMD2<Double>, _ high: SIMD2<Double>, _ radius: SIMD2<Double>) -> [GPUIPathCommand] {
        let (x, y) = (radius.x, radius.y)
        return [move(high.x, (low.y + high.y) / 2),
                line(high.x, high.y - y), turn(SIMD2(high.x, high.y - y), around: high, to: SIMD2(high.x - x, high.y)),
                line(low.x + x, high.y), turn(SIMD2(low.x + x, high.y), around: SIMD2(low.x, high.y), to: SIMD2(low.x, high.y - y)),
                line(low.x, low.y + y), turn(SIMD2(low.x, low.y + y), around: low, to: SIMD2(low.x + x, low.y)),
                line(high.x - x, low.y), turn(SIMD2(high.x - x, low.y), around: SIMD2(high.x, low.y), to: SIMD2(high.x, low.y + y)), .init(verb: .close)]
    }

    private func read(_ commands: [GPUIPathCommand]) -> GPUIRoundedBox? { GPUIRoundedBox(GPUIOutline(commands)) }

    private func assertNear(_ box: GPUIRoundedBox?, _ expected: GPUIRoundedBox, line: UInt = #line) {
        guard let box else { return XCTFail("not a box", line: line) }
        for index in 0 ..< 4 {
            XCTAssertEqual(box.sides[index], expected.sides[index], accuracy: 1e-9, line: line)
            XCTAssertEqual(box.radii[index], expected.radii[index], accuracy: 1e-9, line: line)
        }
    }

    func testEachCornerHasItsOwnRadius() {
        for radii in [SIMD4(18, 12, 4, 6), SIMD4(18, 18, 18, 18), SIMD4(0, 18, 0, 4), SIMD4(18, 18, 0, 0), SIMD4(0, 0, 0, 7), SIMD4(30, 30, 30, 30), .zero] as [SIMD4<Double>] {
            let box = GPUIRoundedBox(sides: bubble.sides, radii: radii)
            assertNear(read(layerPath(box)), box)
        }
        XCTAssertEqual(read(layerPath(bubble))?.rect, CGRect(x: 10, y: 20, width: 200, height: 60))
    }

    func testAPathMayStartAnywhereOnASide() {
        let low = SIMD2(10.0, 20), high = SIMD2(210.0, 80)
        assertNear(read(graphicsPath(low, high, SIMD2(18, 18))), GPUIRoundedBox(sides: bubble.sides, radii: .init(repeating: 18)))
        assertNear(read(graphicsPath(low, SIMD2(70, 80), SIMD2(30, 30))), GPUIRoundedBox(sides: SIMD4(10, 20, 60, 60), radii: .init(repeating: 30)))
        let corners = [(10.0, 20.0), (210, 20), (210, 80), (10, 80)]
        for first in 0 ..< 4 {
            let path = (0 ..< 4).map { corners[(first + $0) % 4] }
            assertNear(read([move(path[0].0, path[0].1)] + path.dropFirst().map(line) + [.init(verb: .close)]), GPUIRoundedBox(sides: bubble.sides, radii: .zero))
        }
    }

    func testRoundingErrorsDoNotMatter() {
        var count = 0
        func moved(_ point: CGPoint) -> CGPoint {
            count += 1
            return CGPoint(x: point.x + CGFloat(count % 5 - 2) * 2e-14, y: point.y + CGFloat(count % 3 - 1) * 3e-14)
        }
        let path = layerPath(bubble).map { GPUIPathCommand(verb: $0.verb, first: moved($0.first), second: moved($0.second), third: moved($0.third)) }
        XCTAssertNotEqual(path, layerPath(bubble))
        assertNear(read(path), bubble)
    }

    func testOtherShapesAreNotBoxes() {
        let path = layerPath(bubble), low = SIMD2(10.0, 20), high = SIMD2(210.0, 80)
        var bumped = path, cut = path, turned = path, doubled = path
        bumped.insert(line(100, 14), at: 2)
        cut[3] = line(210, 32)
        turned[3] = .init(verb: .quadratic, first: CGPoint(x: 210, y: 20), second: CGPoint(x: 210, y: 32))
        doubled.insert(path[3], at: 4)
        let others: [[GPUIPathCommand]] = [
            bumped, cut, turned, doubled, layerPath(bubble, bend: 0.7), layerPath(GPUIRoundedBox(sides: bubble.sides, radii: SIMD4(40, 4, 4, 4))),
            graphicsPath(low, high, SIMD2(20, 10)), graphicsPath(low, high, SIMD2(100, 30)), Array(path.dropLast()), Array(path.dropFirst()), path + path,
            [move(10, 20), line(210, 20), line(50, 20), line(210, 20), line(210, 80), line(10, 80), .init(verb: .close)],
            [move(10, 20), line(210, 20), line(210, 80), .init(verb: .close)], [move(10, 20), line(210, 20), .init(verb: .close)], [],
        ]
        for other in others { XCTAssertNil(read(other), "\(other)") }
    }

    func testAMorphKeepsItsCornersApart() throws {
        let other = GPUIRoundedBox(sides: SIMD4(0, 20, 100, 90), radii: SIMD4(4, 18, 18, 30)), outlines = [bubble, other].map { GPUIOutline(layerPath($0)) }
        let boxes = try XCTUnwrap(GPUIRoundedBox.morph([outlines[0], outlines[1], outlines[0]]))
        XCTAssertEqual(boxes.count, 3)
        for (box, expected) in zip(boxes, [bubble, other, bubble]) { assertNear(box, expected) }
        assertNear(GPUIRoundedBox(outlines[0].mixed(with: outlines[1], by: 0.3)),
                   GPUIRoundedBox(sides: bubble.sides + (other.sides - bubble.sides) * 0.3, radii: bubble.radii + (other.radii - bubble.radii) * 0.3))
    }

    func testAMorphThatPassesOtherShapesIsRefused() {
        let square = [move(10, 20), line(210, 20), line(210, 80), line(10, 80), .init(verb: .close)]
        let turned = [move(210, 20), line(210, 80), line(10, 80), line(10, 20), .init(verb: .close)]
        XCTAssertNotNil(GPUIRoundedBox.morph([square, square].map(GPUIOutline.init)))
        XCTAssertNil(GPUIRoundedBox.morph([square, turned].map(GPUIOutline.init)))
        XCTAssertNil(GPUIRoundedBox.morph([square, layerPath(bubble)].map(GPUIOutline.init)))
        let oval = graphicsPath(SIMD2(10, 20), SIMD2(210, 80), SIMD2(20, 10))
        XCTAssertNil(GPUIRoundedBox.morph([oval, oval].map(GPUIOutline.init)))
    }

    func testCornersAreNamedAsTheyAreSeen() {
        XCTAssertEqual(bubble.radii(scale: 2, flipped: true), GPUIRadii(topLeft: 36, topRight: 24, bottomRight: 8, bottomLeft: 12))
        XCTAssertEqual(bubble.radii(scale: 1, flipped: false), GPUIRadii(topLeft: 6, topRight: 4, bottomRight: 12, bottomLeft: 18))
        XCTAssertEqual(GPUIRoundedBox(sides: bubble.sides, radii: SIMD4(-1, 2, 0, 0)).radii(scale: 1, flipped: true), GPUIRadii(topRight: 2))
        var space = GPUIMirrorSpace(clip: .infinite)
        space.local = CGAffineTransform(a: 0.5, b: 0, c: 0, d: -0.5, tx: 3, ty: 100)
        space.flipped = false
        let shown = space.placed(bubble)
        XCTAssertEqual(shown.rect, CGRect(x: 8, y: 60, width: 100, height: 30))
        XCTAssertEqual(shown.radii, GPUIRadii(topLeft: 3, topRight: 2, bottomRight: 6, bottomLeft: 9))
    }
}

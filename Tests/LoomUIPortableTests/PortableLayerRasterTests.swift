#if LOOM_PORTABLE && !canImport(CoreGraphics)
import Foundation
import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableLayerRasterTests: XCTestCase {
    private struct Dice {
        var state: UInt64

        mutating func next(_ count: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(count))
        }

        mutating func length(_ low: Int, _ high: Int) -> CGFloat { CGFloat(low * 60 + next((high - low) * 60)) / CGFloat([1, 2, 3, 7][next(4)] * 60).rounded() }
        mutating func color() -> LoomColor { LoomColor(red: part(), green: part(), blue: part(), alpha: next(2) == 0 ? 1 : part()) }
        private mutating func part() -> CGFloat { CGFloat(next(256)) / 255 }
    }

    private let turned = LoomTransform(a: 1, b: 1e-300, c: 1e-300, d: 1, tx: 0, ty: 0)

    private func picture(_ dice: inout Dice, _ width: Int, _ height: Int) throws -> LoomPixelImage {
        let bytes = (0 ..< width * height).flatMap { _ -> [UInt8] in
            let alpha = dice.next(3) == 0 ? dice.next(256) : 255
            return [UInt8(dice.next(alpha + 1)), UInt8(dice.next(alpha + 1)), UInt8(dice.next(alpha + 1)), UInt8(alpha)]
        }
        return try XCTUnwrap(LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: bytes))
    }

    private func pixels(_ layer: SimpleLayer, _ area: CGRect = CGRect(x: -3, y: -3, width: 80, height: 70), scale: CGFloat) throws -> [UInt8] {
        try XCTUnwrap(LoomLayerRaster.flattened(layer, area: area, scale: scale)).image.pixels
    }

    private func assertEachPixelAgrees(_ layer: SimpleLayer, _ name: String, line: UInt = #line) throws {
        for scale in [1, 1.5, 2] as [CGFloat] {
            layer.setAffineTransform(.identity)
            let shown = try pixels(layer, scale: scale)
            layer.setAffineTransform(turned)
            XCTAssertEqual(shown, try pixels(layer, scale: scale), "\(name) at \(scale)", line: line)
            XCTAssertTrue(shown.contains { $0 > 0 }, name, line: line)
        }
    }

    private func filled(_ frame: CGRect) -> SimpleLayer {
        let layer = SimpleLayer(frame: frame)
        layer.backgroundColor = LoomColor(red: 0.2, green: 0.6, blue: 1, alpha: 0.7)
        return layer
    }

    func testRunsOfPixelsAgreeWithPixelsDrawnOneByOne() throws {
        let corners: [CACornerMask] = [.all, .layerMinXMinYCorner, [.layerMaxXMinYCorner, .layerMinXMaxYCorner], [.layerMinXMinYCorner, .layerMinXMaxYCorner], []]
        for (index, mask) in corners.enumerated() {
            for radius in [0, 7.3, 30] as [CGFloat] {
                let card = filled(CGRect(x: 1.25, y: 2, width: 61.5, height: 47.2))
                (card.cornerRadius, card.maskedCorners) = (radius, mask)
                try assertEachPixelAgrees(card, "fill \(index) \(radius)")
                (card.borderWidth, card.borderColor) = (2.4, LoomColor(red: 1, green: 0.5, blue: 0, alpha: 0.8))
                try assertEachPixelAgrees(card, "border \(index) \(radius)")
                card.masksToBounds = true
                card.addSublayer(filled(CGRect(x: -4, y: 9.5, width: 40, height: 60)))
                try assertEachPixelAgrees(card, "clip \(index) \(radius)")
            }
        }
    }

    func testGradientsOfEveryDirectionAgreeWithPixelsDrawnOneByOne() throws {
        let ends: [(CGPoint, CGPoint)] = [(CGPoint(x: 0.5, y: 0), CGPoint(x: 0.5, y: 1)), (CGPoint(x: 0, y: 0.5), CGPoint(x: 1, y: 0.5)), (CGPoint(x: 0.1, y: 0), CGPoint(x: 1, y: 0.7)), (CGPoint(x: 0.5, y: 0.5), CGPoint(x: 0.5, y: 0.5))]
        for type in [LoomGradientLayer.Kind.axial, .radial, .conic] {
            for (start, end) in ends {
                for radius in [0, 11] as [CGFloat] {
                    let layer = LoomGradientLayer(frame: CGRect(x: 0.4, y: 1, width: 64, height: 50.3))
                    layer.colors = [LoomColor(red: 1, green: 0, blue: 0), LoomColor(red: 0, green: 1, blue: 0.3, alpha: 0.4), LoomColor(red: 0, green: 0.2, blue: 1)]
                    (layer.type, layer.startPoint, layer.endPoint, layer.cornerRadius) = (type, start, end, radius)
                    try assertEachPixelAgrees(layer, "\(type) \(start) \(end) \(radius)")
                }
            }
        }
    }

    func testPicturesAgreeWithPixelsDrawnOneByOne() throws {
        var dice = Dice(state: 5)
        for frame in [CGRect(x: 2, y: 3, width: 24, height: 20), CGRect(x: 2.5, y: 3.25, width: 24, height: 20), CGRect(x: 0, y: 1, width: 60, height: 13), CGRect(x: 4, y: 4, width: 9.5, height: 55)] {
            for (filter, tint, radius) in [(LoomLayerFilter.linear, nil, 0), (.nearest, nil, 0), (.linear, dice.color(), 6), (.linear, nil, 6)] as [(LoomLayerFilter, LoomColor?, CGFloat)] {
                let layer = SimpleLayer(frame: frame)
                (layer.contents, layer.contentsTint, layer.cornerRadius) = (try picture(&dice, 24, 20), tint, radius)
                (layer.magnificationFilter, layer.minificationFilter) = (filter, filter)
                try assertEachPixelAgrees(layer, "\(frame) \(filter) \(radius)")
            }
        }
    }

    func testWhatIsHalfClearShowsWhatIsBelowIt() throws {
        let below = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 12, height: 4)), color = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 4, height: 4)), image = SimpleLayer(frame: CGRect(x: 4, y: 0, width: 4, height: 4))
        below.backgroundColor = LoomColor(red: 0, green: 0, blue: 1)
        color.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 0.6)
        image.contents = LoomPixelImage(width: 4, height: 4, bytesPerRow: 16, pixels: (0 ..< 16).flatMap { _ in [0, 100, 0, 200] as [UInt8] })
        below.addSublayer(color)
        below.addSublayer(image)
        let shown = try pixels(below, CGRect(x: 0, y: 0, width: 12, height: 4), scale: 1)
        XCTAssertEqual([1, 5, 9].map { Array(shown[$0 * 4 ..< $0 * 4 + 4]) }, [[102, 0, 153, 255], [55, 100, 0, 255], [255, 0, 0, 255]])
    }

    func testAStretchedPictureIsMixedAndATintReplacesItsColors() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 4, height: 4))
        let area = CGRect(x: 0, y: 0, width: 4, height: 4)
        layer.contents = LoomPixelImage(width: 2, height: 4, bytesPerRow: 8, pixels: (0 ..< 32).map { $0 % 8 < 4 || $0 % 4 == 3 ? 255 : 55 })
        let across = try pixels(layer, area, scale: 1)
        XCTAssertEqual((0 ..< 4).map { across[16 + $0 * 4] }, [255, 230, 80, 55])
        layer.contents = LoomPixelImage(width: 4, height: 2, bytesPerRow: 16, pixels: (0 ..< 32).map { $0 < 16 || $0 % 4 == 3 ? 255 : 55 })
        let down = try pixels(layer, area, scale: 1)
        XCTAssertEqual((0 ..< 4).map { down[$0 * 16 + 4] }, [255, 230, 80, 55])
        layer.contentsTint = LoomColor(red: 1, green: 0, blue: 0)
        XCTAssertEqual(try pixels(layer, area, scale: 1), (0 ..< 16).flatMap { _ in [0, 0, 255, 255] as [UInt8] })
        layer.contents = LoomPixelImage(width: 4, height: 4, bytesPerRow: 16, pixels: [UInt8](repeating: 255, count: 64))
        XCTAssertEqual(try pixels(layer, area, scale: 1), (0 ..< 16).flatMap { _ in [0, 0, 255, 255] as [UInt8] })
    }

    func testAConicGradientTurnsAroundItsCenter() throws {
        let layer = LoomGradientLayer(frame: CGRect(x: 0, y: 0, width: 21, height: 21))
        layer.colors = [LoomColor(red: 1, green: 0, blue: 0), LoomColor(red: 0, green: 1, blue: 0)]
        (layer.type, layer.startPoint, layer.endPoint) = (.conic, CGPoint(x: 0.5, y: 0.5), CGPoint(x: 1, y: 0.5))
        let shown = try pixels(layer, CGRect(x: 0, y: 0, width: 21, height: 21), scale: 1)
        for (x, y, green) in [(20, 11, 0.0), (10, 20, 0.25), (0, 10, 0.5), (10, 0, 0.75), (20, 9, 1)] {
            XCTAssertEqual(CGFloat(shown[(y * 21 + x) * 4 + 1]), green * 255, accuracy: 6, "\(x) \(y)")
        }
    }

    func testARoundLayerCutsItsPictureAndItsSublayers() throws {
        let bounds = CGRect(x: 0, y: 0, width: 20, height: 20), photo = SimpleLayer(frame: bounds), group = SimpleLayer(frame: bounds)
        photo.contents = LoomPixelImage(width: 20, height: 20, bytesPerRow: 80, pixels: [UInt8](repeating: 255, count: 1600))
        let child = SimpleLayer(frame: bounds)
        child.backgroundColor = LoomColor(red: 1, green: 1, blue: 1)
        group.addSublayer(child)
        for layer in [photo, group] {
            (layer.cornerRadius, layer.masksToBounds) = (10, true)
            let shown = try pixels(layer, bounds, scale: 1)
            for index in 0 ..< 400 {
                let distance = hypot(CGFloat(index % 20) - 9.5, CGFloat(index / 20) - 9.5) - 10
                XCTAssertEqual(CGFloat(shown[index * 4 + 3]), max(0, min(1, 0.5 - distance)) * 255, accuracy: 0.6, "\(index)")
            }
        }
    }

    func testATurnedLayerIsSoftAlongEachOfItsSides() throws {
        let layer = SimpleLayer(frame: CGRect(x: 10, y: 10, width: 30, height: 20))
        layer.backgroundColor = LoomColor(red: 1, green: 0, blue: 0)
        layer.setAffineTransform(LoomTransform(a: 0.8, b: 0.6, c: -0.6, d: 0.8, tx: 0, ty: 0))
        let shown = try pixels(layer, CGRect(x: 0, y: 0, width: 50, height: 40), scale: 1)
        for y in 0 ..< 40 {
            for x in 0 ..< 50 {
                let across = CGFloat(x) + 0.5 - 25, down = CGFloat(y) + 0.5 - 20
                let past = max(abs(0.8 * across + 0.6 * down) - 15, 0), under = max(abs(0.8 * down - 0.6 * across) - 10, 0)
                let inside = min(max(abs(0.8 * across + 0.6 * down) - 15, abs(0.8 * down - 0.6 * across) - 10), 0)
                let expected = max(0, min(1, 0.5 - hypot(past, under) - inside)) * 255
                XCTAssertEqual(CGFloat(shown[(y * 50 + x) * 4 + 3]), expected, accuracy: 0.6, "\(x) \(y)")
            }
        }
    }

    func testALayerThatEndsBetweenPixelsStaysInsideThePicture() throws {
        for part in [0.2, 5.0 / 3, 8.0 / 11, 12.0 / 7] as [CGFloat] {
            let canvas = try XCTUnwrap(LoomLayerCanvas(covering: CGRect(x: -3, y: -3, width: 10, height: 10)))
            let covered = canvas.covered(CGRect(x: -3 + part, y: -3 + part, width: 50, height: 50))
            XCTAssertEqual([covered.columns.upperBound, covered.rows.upperBound], [7, 7])
            let layer = filled(CGRect(x: -3 + part, y: -3 + part, width: 50, height: 50))
            let shown = try pixels(layer, CGRect(x: -3, y: -3, width: 10, height: 10), scale: 1)
            XCTAssertEqual(shown.count, 400)
            XCTAssertEqual((0 ..< 10).map { shown[$0 * 40 + 39] }.last, 179)
        }
    }

    private func plain(_ polygons: [[CGPoint]], evenOdd: Bool, width: Int, height: Int) -> [Float] {
        var result = [Float](repeating: 0, count: width * height)
        for row in 0 ..< height {
            for step in 0 ..< 8 {
                let y = CGFloat(row) + (CGFloat(step) + 0.5) / 8
                var crossings: [(x: CGFloat, way: Int)] = []
                for polygon in polygons {
                    for (first, second) in zip(polygon, polygon.dropFirst() + polygon.prefix(1)) where first.y != second.y {
                        let (a, b) = first.y < second.y ? (first, second) : (second, first)
                        if a.y <= y, y < b.y { crossings.append((a.x + (y - a.y) * ((b.x - a.x) / (b.y - a.y)), first.y < second.y ? 1 : -1)) }
                    }
                }
                crossings.sort { $0.x < $1.x }
                var winding = 0
                for index in crossings.indices.dropLast() {
                    winding += crossings[index].way
                    guard evenOdd ? winding & 1 != 0 : winding != 0 else { continue }
                    let from = max(0, crossings[index].x), to = min(CGFloat(width), crossings[index + 1].x)
                    for column in 0 ..< width {
                        let part = min(to, CGFloat(column + 1)) - max(from, CGFloat(column))
                        if to > from, part > 0 { result[row * width + column] += Float(part) / 8 }
                    }
                }
            }
        }
        return result.map { min(1, $0) }
    }

    private func spread(_ coverage: LoomLayerCoverage, left: Int, width: Int, height: Int) -> [Float] {
        var result = [Float](repeating: 0, count: width * height)
        for row in coverage.rows {
            for index in coverage.runs(in: row) {
                for column in coverage.runs[index].columns { result[(row - coverage.top) * width + column - left] = coverage.runs[index].value }
            }
        }
        return result
    }

    func testALayerWithHardEdgesCoversWholePixels() throws {
        let layer = SimpleLayer(frame: CGRect(x: 4.4, y: 6.3, width: 20, height: 10))
        layer.backgroundColor = .white
        for (edges, isHard) in [(layer.edgeAntialiasingMask, false), ([], true)] as [(SimpleLayer.EdgeMask, Bool)] {
            layer.edgeAntialiasingMask = edges
            for scale in [1, 1.25, 1.5, 2, 3.75] as [CGFloat] { XCTAssertEqual(Set(try pixels(SimpleLayer(layer: layer), scale: scale)) == [0, 255], isHard, "\(scale)x") }
        }
    }

    func testCoverageOfShapesAgreesWithASampleOfEveryPixel() {
        var dice = Dice(state: 11)
        let box = [CGPoint(x: 2, y: 1), CGPoint(x: 30.5, y: 1), CGPoint(x: 30.5, y: 17), CGPoint(x: 2, y: 17)]
        let hole = [CGPoint(x: 8.25, y: 4.3), CGPoint(x: 8.25, y: 12), CGPoint(x: 20, y: 12), CGPoint(x: 20, y: 4.3)]
        var cases = [[box], [box, hole], [box, Array(hole.reversed())], [box, box], [[CGPoint(x: -9, y: -4), CGPoint(x: 60, y: 11), CGPoint(x: -9, y: 40)]], [hole, box.map { CGPoint(x: $0.x, y: $0.y + 21) }]]
        for _ in 0 ..< 60 {
            cases.append((0 ... dice.next(4)).map { _ in (0 ... 2 + dice.next(5)).map { _ in CGPoint(x: dice.length(-6, 46), y: dice.length(-6, 46)) } })
        }
        for (number, polygons) in cases.enumerated() {
            for evenOdd in [false, true] {
                let expected = plain(polygons, evenOdd: evenOdd, width: 40, height: 40)
                let coverage = LoomLayerRaster.coverage(of: polygons, evenOdd: evenOdd, in: (0 ..< 40, 0 ..< 40))
                XCTAssertEqual(spread(coverage, left: 0, width: 40, height: 40), expected, "case \(number) \(evenOdd)")
                let moved = polygons.map { $0.map { CGPoint(x: $0.x - 64, y: $0.y + 128) } }
                let shifted = LoomLayerRaster.coverage(of: moved, evenOdd: evenOdd, in: (-64 ..< -24, 128 ..< 168))
                for (a, b) in zip(spread(shifted, left: -64, width: 40, height: 40), expected) { XCTAssertEqual(a, b, accuracy: 0.0001) }
            }
        }
        XCTAssertEqual(LoomLayerRaster.coverage(of: [box], evenOdd: false, in: (0 ..< 40, 0 ..< 40)).runs.count, 32)
    }

    func testCoverageJoinsRunsAndMultipliesByAnother() {
        var first = LoomLayerCoverage(top: 3), second = LoomLayerCoverage(top: 4)
        first.add(0 ..< 4, 0.5)
        first.add(4 ..< 6, 0.5)
        first.add(6 ..< 9, 0)
        first.add(9 ..< 12, 1)
        first.endRow()
        first.repeatRow()
        first.add(12 ..< 14, 1)
        first.endRow()
        XCTAssertEqual(first.rows, 3 ..< 6)
        XCTAssertEqual(first.runs.map(\.columns), [0 ..< 6, 9 ..< 12, 0 ..< 6, 9 ..< 12, 12 ..< 14])
        for part in [2 ..< 5, 5 ..< 10, 11 ..< 20] { second.add(part, 0.5) }
        second.endRow()
        let both = first.masked(by: second)
        XCTAssertEqual(both.rows, 3 ..< 6)
        XCTAssertEqual([3, 4, 5, 6].map { both.runs(in: $0).count }, [0, 3, 0, 0])
        XCTAssertEqual(both.runs.map(\.columns), [2 ..< 6, 9 ..< 10, 11 ..< 12].map { $0 })
        XCTAssertEqual(both.runs.map(\.value), [0.25, 0.5, 0.5])
        XCTAssertEqual(first.masked(by: nil).runs.count, 5)
    }
}
#endif

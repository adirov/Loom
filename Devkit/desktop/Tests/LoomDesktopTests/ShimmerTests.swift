@testable import LoomRenderer
import LoomCore
import XCTest

final class ShimmerTests: XCTestCase {
    private func palette() throws -> Palette { try Palette(file: nil, name: "Day") }

    private func shimmer(_ fields: [String: Value], _ size: CGSize = CGSize(width: 100, height: 40)) throws -> Shimmer? {
        Shimmer(.record(LoomRecord(["type": "shimmer", "colors": .list(["#dddddd", "#ffffff"])].merging(fields) { $1 })), try palette(), size)
    }

    func testColorsAndOptionsAreRead() throws {
        let day = try palette(), two = try XCTUnwrap(try shimmer([:])), three = try XCTUnwrap(try shimmer(["colors": .list(["#dddddd", "#ffffff", "#ff0000"]), "outside": "#0000ff"]))
        XCTAssertEqual([two.base, two.shine, two.fill], [Ink(rgb: 0xdddddd), Ink(rgb: 0xffffff), Ink(rgb: 0xdddddd)])
        XCTAssertFalse(two.cutout)
        XCTAssertEqual(three.fill, Ink(rgb: 0xff0000))
        XCTAssertEqual(three.outside, Ink(rgb: 0x0000ff))
        XCTAssertNil(try shimmer(["colors": .list(["#dddddd"])]))
        XCTAssertNil(try shimmer(["type": "radial"]))
        XCTAssertNil(Shimmer(.null, day, .zero))
    }

    func testBlocksWithinOneAreaSeeTheSameBand() throws {
        let area = Value.list([.int(300), .int(100)])
        let left = try XCTUnwrap(try shimmer(["band": .int(50), "within": area])), right = try XCTUnwrap(try shimmer(["band": .int(50), "within": area, "at": .list([.int(180), .int(20)])]))
        let a = try XCTUnwrap(left.band(at: 1.4)), b = try XCTUnwrap(right.band(at: 1.4))
        XCTAssertEqual(a.minX - 180, b.minX, accuracy: 1e-9)
        XCTAssertEqual(b.minY, -20)
        XCTAssertEqual(a.size, CGSize(width: 50, height: 100))
        XCTAssertEqual(try XCTUnwrap(left.band(at: 1)).maxX, 0)
    }

    func testFramesAreAskedForWhileABandMovesOnScreen() throws {
        func frame(_ options: String = "", _ modifiers: String = "", at time: Double) throws -> [Double?] {
            let light = "Rect().gradient(type: \"shimmer\", colors: [\"#dddddd\", \"#ffffff\"]\(options)).frame(width: 60, height: 60)\(modifiers)"
            let stage = try PaintStage("ZStack { \(light) }.frame(width: 200, height: 200)", CGSize(width: 200, height: 200), paper: .clear)
            return [stage.frame(time), stage.painter.paced]
        }
        XCTAssertEqual(try frame(at: 1.2), [nil, 1.0 / 60], "it moves for ever, at its own pace")
        XCTAssertEqual(try frame(", static: true", at: 1.2), [nil, 1.0 / 60])
        XCTAssertEqual(try frame(", static: true", at: 2), [1, nil], "a resting one asks for its next start")
        XCTAssertEqual(try frame("", ".offset(x: 135)", at: 1.2), [nil, nil])
    }

    func testTheHostMovesTheBandWithoutTheScreen() throws {
        let light = "Rect().gradient(type: \"shimmer\", colors: [\"#dddddd\", \"#ff0000\"], band: 40", whole = ".frame(width: 100, height: 40)"
        hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
        for mark in [
            "\(light))\(whole)", "\(light), vertical: true)\(whole)", "\(light), static: true)\(whole)", "\(light), outside: \"#0000ff\").cornerRadius(12)\(whole)",
            "ZStack { \(light))\(whole) }.cornerRadius(12).clip()",
            "ScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 20); \(light)).cornerRadius(8)\(whole) } }\(whole)"
        ] {
            RenderWindows.parts = [:]
            let stage = try PaintStage(mark, CGSize(width: 100, height: 40), paper: .clear), before = try stage.shot(1.5)
            XCTAssertEqual([stage.painter.wake, stage.painter.paced], [nil, nil], mark)
            let step = try XCTUnwrap(RenderWindows.parts.values.first?.max { $0.key < $1.key }?.value, mark)
            let moved = try paintedData(stage.size) { _ in XCTAssertEqual(step(0.3) ?? -1, mark.contains("static") ? 1.2 : 1.0 / 60, accuracy: 1e-9, mark) }
            XCTAssertNotEqual(moved, before, mark)
            XCTAssertEqual(moved, try stage.shot(1.8), mark)
        }
    }

    private func shot(_ options: [String: Value] = [:], radius: Double = 0, at time: Double) throws -> Data {
        let size = CGSize(width: 100, height: 40)
        let shimmer = try XCTUnwrap(try shimmer(["colors": .list(["#dddddd", "#ff0000"]), "band": .int(40)].merging(options) { $1 }, size))
        return try paintedData(size) { _ in
            let canvas = Canvas(), bounds = CGRect(origin: .zero, size: size)
            canvas.fill(bounds, Ink(1, 1, 1))
            shimmer.paint(canvas, bounds, Radii(radius), at: time)
        }
    }

    func testTheBandCrossesTheBaseAndOutsideCoversTheCorners() throws {
        let bare = try shot(at: 1), middle = try shot(at: 1.5)
        XCTAssertNotEqual(bare, middle)
        XCTAssertEqual(middle, try shot(at: 3))
        XCTAssertEqual(bare, try shot(["static": .bool(true)], at: 2))
        XCTAssertNotEqual(middle, try shot(["vertical": .bool(true)], at: 1.5))
        XCTAssertNotEqual(middle, try shot(["colors": .list(["#dddddd", "#ff0000", "#0000ff"])], at: 1.5))
        XCTAssertNotEqual(middle, try shot(["within": .list([.int(100), .int(20)])], at: 1.5))
        XCTAssertNotEqual(middle, try shot(radius: 12, at: 1.5))
        XCTAssertNotEqual(middle, try shot(["outside": "#ffffff"], radius: 12, at: 1.5))
        XCTAssertEqual(middle, try shot(["outside": "clear"], radius: 12, at: 1.5))
    }
}

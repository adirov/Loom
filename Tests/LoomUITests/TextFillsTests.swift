import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextFillsTests: XCTestCase {
    private struct Dice {
        var state: UInt64
        mutating func next() -> CGFloat {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return CGFloat(state >> 33) / CGFloat(UInt64(1) << 31)
        }
        mutating func next(_ range: ClosedRange<CGFloat>) -> CGFloat { range.lowerBound + next() * (range.upperBound - range.lowerBound) }
        mutating func color() -> CGColor { CGColor(srgbRed: next(), green: next(), blue: next(), alpha: next() < 0.2 ? 1 : next(0.03...0.97)) }
    }

    private func pixels(_ width: Int, _ height: Int, _ paint: (CGContext) -> Void) throws -> Data {
        let context = try XCTUnwrap(LoomRasterSpace.context(width: width, height: height))
        paint(context)
        return try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
    }

    func testFillsOnAnEmptyCanvasHaveThePixelsOfPlainFills() throws {
        var dice = Dice(state: 11)
        var solid = 0
        for round in 0..<(ProcessInfo.processInfo.environment["LOOM_FILL_ROUNDS"].flatMap(Int.init) ?? 400) {
            let scale: CGFloat = [1, 2, 1.5, 2.5][round % 4]
            let whole = round % 3 == 0
            let shift = CGPoint(x: whole ? 0 : dice.next(-3...3), y: whole ? 0 : dice.next(-3...3))
            let fills = (0..<(1 + Int(dice.next() * 7))).map { _ -> (rect: CGRect, radius: CGFloat, color: CGColor) in
                var rect = CGRect(x: dice.next(-8...120), y: dice.next(-8...80), width: dice.next(1...130), height: dice.next(1...70))
                if whole { rect = rect.integral }
                return (rect, dice.next() < 0.3 ? rect.height / 2 : min(dice.next(0...10), min(rect.width, rect.height) / 2), dice.color())
            }
            func paint(_ context: CGContext, _ tool: LoomTextFills) {
                context.translateBy(x: 0, y: 220)
                context.scaleBy(x: scale, y: -scale)
                context.translateBy(x: shift.x, y: shift.y)
                for fill in fills where fill.radius * 2 <= fill.rect.width {
                    let inner = fill.rect.applying(context.ctm).insetBy(dx: fill.radius * scale, dy: 0)
                    if inner.minX.rounded(.up) < inner.maxX.rounded(.down), inner.minY.rounded(.up) < inner.maxY.rounded(.down) { solid += 1 }
                    context.setFillColor(fill.color)
                    tool.roundedRect(fill.rect, radius: fill.radius, in: context)
                }
            }
            let plain = try pixels(320, 220) { paint($0, LoomTextFills()) }
            XCTAssertEqual(try pixels(320, 220) { paint($0, LoomTextFills(onEmptyCanvas: true)) }, plain, "round \(round)")
        }
        XCTAssertGreaterThan(solid, 1000)
    }

    func testAFillOverAnEarlierOneBlendsWithIt() throws {
        let red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 0.5), blue = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 0.5)
        for noted in [false, true] {
            let data = try pixels(64, 64) { context in
                let fills = LoomTextFills(onEmptyCanvas: true)
                let below = CGRect(x: 8, y: 8, width: 48, height: 48)
                context.setFillColor(red)
                if noted { fills.note(below); context.fill(below) } else { fills.roundedRect(below, radius: 4, in: context) }
                context.setFillColor(blue)
                fills.roundedRect(CGRect(x: 16, y: 16, width: 32, height: 32), radius: 4, in: context)
            }
            let pixel = Array(data[(32 * 256 + 32 * 4)..<(32 * 256 + 32 * 4 + 4)])
            XCTAssertGreaterThan(pixel[0], 100)
            XCTAssertGreaterThan(pixel[2], 40, "the red below still shows")
            XCTAssertGreaterThan(pixel[3], 180)
            XCTAssertEqual(data[16 * 256 + 16 * 4], 0, "the rounded corner leaves the earlier fill alone")
            XCTAssertGreaterThan(data[32 * 256 + 16 * 4], 100)
        }
    }

    func testTooManyFillsFallBackToPlainOnes() throws {
        func paint(_ context: CGContext, _ tool: LoomTextFills) {
            for i in 0..<(LoomTextFills.trackedLimit + 40) {
                context.setFillColor(CGColor(srgbRed: 0.1, green: 0.6, blue: 0.9, alpha: 0.3))
                tool.roundedRect(CGRect(x: CGFloat(i % 20) * 15, y: CGFloat(i / 20) * 20, width: 19, height: 17), radius: 4, in: context)
            }
        }
        XCTAssertEqual(try pixels(320, 220) { paint($0, LoomTextFills(onEmptyCanvas: true)) }, try pixels(320, 220) { paint($0, LoomTextFills()) })
    }

    func testRichTextLooksTheSameOnAnEmptyCanvas() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            Text(spans: [["text": "Plain "], ["text": "inline code", "code": true], ["text": " and "], ["text": "a mark that wraps to the next line", "background": "#ffcc0060"], ["text": "\\n"],
                ["text": "let x = 1\\nlet y = ", "mono": true, "quote": ["id": "c", "color": "#2481cc", "tertiary": "#2481cc", "code": true, "header": "swift"]],
                ["text": "f(x)", "code": true, "background": "#ff000030", "quote": ["id": "c", "color": "#2481cc", "tertiary": "#2481cc", "code": true, "header": "swift"]],
                ["text": "\\nquoted "], ["text": "words", "background": "#00aa5540", "quote": ["id": "q", "color": "#cc5500"]]]).font(size: 13).frame(width: 190).id("t")
        }
        """
        let view = try rendered(source, width: 200, height: 260, trust: .app)
        let box = try XCTUnwrap(view.textBox(XCTUnwrap(view.element(id: "t"))))
        XCTAssertGreaterThanOrEqual(box.quotes.count, 1)
        XCTAssertGreaterThanOrEqual(box.backgrounds.count, 3)
        for scale in [1, 2, 2.5] as [CGFloat] {
            func draw(_ empty: Bool, selection: Bool = false) throws -> Data {
                try pixels(600, 700) { context in
                    context.translateBy(x: 0, y: 700)
                    context.scaleBy(x: scale, y: -scale)
                    context.translateBy(x: 6, y: 5)
                    box.draw(in: context, color: .black, height: box.size.height, backingScale: scale,
                             selection: selection ? (NSRange(location: 2, length: 40), CGColor(srgbRed: 0, green: 0.4, blue: 1, alpha: 0.4)) : nil, isolated: true, onEmptyCanvas: empty)
                }
            }
            let plain = try draw(false)
            XCTAssertTrue(plain.contains { $0 != 0 })
            XCTAssertEqual(try draw(true), plain, "\(scale)")
            XCTAssertEqual(try draw(true, selection: true), try draw(false, selection: true), "selected \(scale)")
        }
    }
}

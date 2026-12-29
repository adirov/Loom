@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class BlendTests: XCTestCase {
    private func shot(_ body: String, scale: Int = 2) throws -> Data {
        return try pictureData(body, CGSize(width: 60, height: 40), ["--scale", String(scale)])
    }

    private func over(_ base: String, _ top: String) -> String {
        "ZStack { Rect().fill(\"\(base)\").frame(width: 60, height: 40)\n\(top) }.frame(width: 60, height: 40)"
    }

    func testUnsupportedBlendSkipsTheCanvasCaptureBody() throws {
        let root = try XCTUnwrap(LoomTestPage(document: LoomCompiler.compile("Rect()")).root)
        let blend = try XCTUnwrap(Blend("multiply"))
        let size = CGSize(width: 40, height: 40)
        _ = try paintedData(size) { _ in
            var blendCalls = 0
            var fadeCalls = 0
            let canvas = Canvas(alpha: 0.5, supportsBlendCapture: false)
            XCTAssertFalse(canvas.mixed(root, blend) { _ in
                blendCalls += 1
                return true
            })
            XCTAssertTrue(canvas.faded { inner in
                fadeCalls += 1
                inner.fill(CGRect(x: 8, y: 8, width: 20, height: 20), Ink(rgb: 0xff0000))
                inner.fill(CGRect(x: 12, y: 12, width: 20, height: 20), Ink(rgb: 0x00ff00))
                return true
            })
            XCTAssertEqual(blendCalls, 0)
            XCTAssertEqual(fadeCalls, 1)
        }
    }

    func testNestedBlendPaintsThePlacedAndClippedContentOnceWithOrWithoutCapture() throws {
        let size = CGSize(width: 60, height: 40)

        func paint(blend: String, opacity: Double, clip: String = ".clip()", x: Int = 5, captureBlend: Bool = false) throws -> Data {
            let document = try LoomCompiler.compile("""
            ZStack {
                ZStack {
                    Media("probe").frame(width: 48, height: 28)\(blend)
                }.frame(width: 30, height: 20).cornerRadius(5)\(clip).offset(x: \(x), y: 3).opacity(\(opacity))\(blend)
            }.frame(width: 60, height: 40)
            """)
            let images = try Images(icons: nil, media: nil)
            let type = Typesetter(palette: try Palette(file: nil, name: "Day"), images: images)
            let session = LoomLayoutSession(document: document, measurer: type)
            let painter = Painter(type: type, images: images, document: document)
            let root = session.layout(in: size)
            var draws = 0
            painter.embed = { _, _, canvas, bounds, _, _ in
                draws += 1
                XCTAssertEqual(canvas.mixing != nil, captureBlend)
                XCTAssertEqual(canvas.alpha, 1)
                XCTAssertEqual(canvas.fade, opacity)
                canvas.fill(bounds, Ink(rgb: 0xff0000))
                canvas.fill(bounds.insetBy(dx: 12, dy: 8), Ink(rgb: 0x00ff00))
                return true
            }
            return try paintedData(size) { _ in
                draws = 0
                _ = painter.paint(root, size: size, background: Ink(rgb: 0x0000ff), on: Canvas(supportsBlendCapture: captureBlend))
                XCTAssertEqual(draws, 1)
            }
        }

        for opacity in [1.0, 0.5] {
            let plain = try paint(blend: "", opacity: opacity)
            XCTAssertEqual(try paint(blend: ".blend(\"multiply\")", opacity: opacity), plain)
            XCTAssertNotEqual(try paint(blend: ".blend(\"multiply\")", opacity: opacity, captureBlend: true), plain)
            XCTAssertNotEqual(try paint(blend: "", opacity: opacity, clip: ""), plain)
            XCTAssertNotEqual(try paint(blend: "", opacity: opacity, x: 0), plain)
        }
        XCTAssertNotEqual(try paint(blend: "", opacity: 1), try paint(blend: "", opacity: 0.5))
    }

    func testNamesOfCoreAnimationMixInDisplayColors() {
        XCTAssertEqual(Blend("multiply")?.linear, true)
        XCTAssertEqual(Blend("multiplyBlendMode")?.linear, false)
        XCTAssertEqual(Blend("multiply")?.mode, Blend("multiplyBlendMode")?.mode)
        XCTAssertEqual(Blend("plusL"), Blend("linearDodgeBlendMode"))
        XCTAssertEqual(Blend("plusD"), Blend("linearBurnBlendMode"))
        for name in ["", "normal", "sourceOver", "plusLBlendMode", "BlendMode"] { XCTAssertNil(Blend(name), name) }
    }

    func testAViewIsMixedWithWhatIsBehindIt() throws {
        let half = "Rect().fill(\"#ff0000\").frame(width: 30, height: 20)"
        let expected = try shot(over("#0000ff", "Rect().fill(\"#ff00ff\").frame(width: 30, height: 20)"))
        XCTAssertEqual(try shot(over("#0000ff", half + ".blend(\"plusL\")")), expected)
        XCTAssertEqual(try shot(over("#0000ff", half + ".blend(\"screen\")")), expected)
        XCTAssertNotEqual(try shot(over("#0000ff", half)), expected)
        XCTAssertEqual(try shot(over("#0000ff", half + ".blend(\"normal\")")), try shot(over("#0000ff", half)))
    }

    func testAViewIsMixedWithItsContent() throws {
        let views = ["Text(\"Mix\").font(20).color(\"#ff0000\")", "Path(\"M0 0 L30 0 L15 20 Z\").fill(\"#ff0000\").frame(width: 30, height: 20)",
                     "ZStack { Circle().fill(\"#ff0000\").frame(width: 20, height: 20) }.frame(width: 30, height: 20)"]
        for view in views {
            let mixed = try shot(over("#0000ff", view + ".blend(\"plusL\")")), solid = view.replacingOccurrences(of: "#ff0000", with: "#ff00ff")
            XCTAssertNotEqual(mixed, try shot(over("#0000ff", view)), view)
            if !view.hasPrefix("Text") { XCTAssertEqual(mixed, try shot(over("#0000ff", solid + ".blend(\"plusL\")")), view) }
            XCTAssertNotEqual(mixed, try shot(over("#0000ff", view + ".opacity(0.5).blend(\"plusL\")")), view)
        }
    }

    func testAViewMixesItsFillAndItsBlendedChildrenTogether() throws {
        let child = "Rect().fill(\"#00ff00\").frame(width: 10, height: 10) Circle().fill(\"#00ff00\").frame(width: 4, height: 4).blend(\"multiply\")"
        let mixed = "ZStack { \(child) }.frame(width: 30, height: 20).background(\"#ff0000\").blend(\"plusL\")"
        let plain = "ZStack { Rect().fill(\"#00ffff\").frame(width: 10, height: 10) }.frame(width: 30, height: 20).background(\"#ff00ff\")"
        XCTAssertEqual(try shot(over("#0000ff", mixed)), try shot(over("#0000ff", plain)))
    }

    func testNestedBlendsWithoutFillsReadTheNearestBackdrop() throws {
        let nested = """
        ZStack {
            Rect().fill("#ffff00").frame(width: 30, height: 20)
            ZStack {
                Rect().fill("#ff0000").frame(width: 16, height: 12)
                Rect().fill("#ffffff").frame(width: 16, height: 12).blend("differenceBlendMode")
            }.frame(width: 16, height: 12).blend("multiply")
        }.frame(width: 30, height: 20).blend("plusL")
        """
        let flat = """
        ZStack {
            Rect().fill("#ffffff").frame(width: 30, height: 20)
            Rect().fill("#00ffff").frame(width: 16, height: 12)
        }.frame(width: 30, height: 20)
        """
        XCTAssertEqual(try shot(over("#0000ff", nested)), try shot(over("#0000ff", flat)))
    }

    private func assertSameClip(_ picture: Data, _ expected: Data, _ message: String) throws {
        guard !loom_glass_supported() else { return XCTAssertEqual(picture, expected, message) }
        let (picture, expected) = (try XCTUnwrap(TestPNG.decode(picture)).rgba, try XCTUnwrap(TestPNG.decode(expected)).rgba)
        XCTAssertEqual(picture.count, expected.count, message)
        XCTAssertLessThanOrEqual(zip(picture, expected).reduce(0) { max($0, abs(Int($1.0) - Int($1.1))) }, 20, message)
    }

    func testRoundedClipsApplyOnceInsideAndAroundABlend() throws {
        let layers = """
        ZStack {
            Rect().fill("#ff0000").frame(width: 60, height: 40)
            Rect().fill("#ffff00").frame(width: 60, height: 40).blend("screenBlendMode")
        }
        """
        let clip = ".frame(width: 30, height: 20).cornerRadius(10).clip()"
        let inside = "\(layers)\(clip).blend(\"plusL\")"
        let outside = "ZStack { \(layers).frame(width: 60, height: 40).blend(\"plusL\") }\(clip)"
        let flat = "Rect().fill(\"#ffffff\").frame(width: 30, height: 20).cornerRadius(10)"
        for scale in [1, 2] {
            let expected = try shot(over("#0000ff", flat), scale: scale)
            for view in [inside, outside] {
                try assertSameClip(try shot(over("#0000ff", view), scale: scale), expected, "\(scale)× \(view)")
            }
        }
    }

    func testAViewAndItsBlendedSiblingShareTheRoundedClip() throws {
        let red = "Rect().fill(\"#ff0000\").frame(width: 60, height: 40)"
        let neutral = "ZStack { Rect().fill(\"#000000\").frame(width: 60, height: 40) }.frame(width: 60, height: 40).blend(\"plusL\")"
        for scale in [1, 2] {
            func clipped(_ sibling: String) throws -> Data {
                try shot(over("#0000ff", "ZStack { \(red) \(sibling) }.frame(width: 30, height: 20).cornerRadius(10).clip()"), scale: scale)
            }
            try assertSameClip(try clipped(neutral), try clipped(""), "\(scale)×")
        }
    }

    func testOpacityOnAParentIsolatesBothBoxAndViewBlends() throws {
        let rect = "Rect().fill(\"#ff0000\").frame(width: 60, height: 40)"
        func wrapped(_ view: String) -> String { "ZStack { \(view) }.frame(width: 60, height: 40)" }
        for source in [rect, wrapped(rect)] {
            let mixed = source + ".blend(\"multiplyBlendMode\")"
            let faded = try shot(over("#0000ff", wrapped(mixed) + ".opacity(0.5)"))
            let own = try shot(over("#0000ff", mixed + ".opacity(0.5)"))
            let parentPixel = try XCTUnwrap(TestPNG.decode(faded)).rgb(15, 15)
            let ownPixel = try XCTUnwrap(TestPNG.decode(own)).rgb(15, 15)
            XCTAssertEqual(parentPixel.r, 128, accuracy: 1)
            XCTAssertEqual(parentPixel.b, 128, accuracy: 1)
            XCTAssertEqual(ownPixel.r, 0)
            XCTAssertEqual(ownPixel.b, 128, accuracy: 1)
            XCTAssertEqual(try shot(over("#0000ff", wrapped(mixed))), try shot(over("#000000", "")))
        }
    }

    func testACutoutLeavesAHoleOfItsShape() throws {
        let empty = try shot(over("#0000ff", ""))
        for name in ["destinationOut", "sourceOut"] {
            func cut(_ color: String, _ blend: String) throws -> Data { try shot(over("#0000ff", "Circle().fill(\"\(color)\").frame(width: 20, height: 20)\(blend)")) }
            let hole = try cut("#ff0000", ".blend(\"\(name)\")")
            let dynamic = "state effect = \"\(name)\"\n" + over("#0000ff", "Circle().fill(\"#ff0000\").frame(width: 20, height: 20).blend(effect)")
            XCTAssertEqual(try shot(dynamic), hole, name)
            XCTAssertNotEqual(hole, empty, name)
            XCTAssertEqual(hole, try cut("#00ff00", ".blend(\"\(name)\")"), name)
            XCTAssertNotEqual(hole, try cut("#ff0000", ""), name)
        }
    }

    func testACutoutInsideAConditionOrALoopCutsTheViewsBelowIt() throws {
        for name in ["destinationOut", "sourceOut", "copy"] {
            let shape = "Circle().fill(\"#ff0000@0.5\").frame(width: 20, height: 20).blend(\"\(name)\")"
            let direct = try shot(over("#0000ff", shape))
            XCTAssertNotEqual(direct, try shot(over("#0000ff", "")), name)
            XCTAssertEqual(try shot(over("#0000ff", "if true { \(shape) }")), direct, name)
            XCTAssertEqual(try shot(over("#0000ff", "for i in [1] { if i > 0 { \(shape) } }")), direct, name)
        }
    }

    func testAHiddenCutoutInsideAGroupChangesNothing() throws {
        func scene(_ cutter: String) -> String { over("#0000ff", "ZStack { Rect().fill(\"#ff0000\").frame(width: 34, height: 20); \(cutter) }.frame(width: 20, height: 20)") }
        let cutter = "Rect().fill(\"#00ff00\").frame(width: 10, height: 10).blend(\"destinationOut\")", plain = try shot(scene(""))
        XCTAssertEqual(try shot(scene("Group { \(cutter) }.hidden(true)")), plain)
        XCTAssertNotEqual(try shot(scene("Group { \(cutter) }")), plain)
    }

    func testACutoutAlsoCutsAmongViewsWithAnOrderOfTheirOwn() throws {
        func scene(_ order: String, _ wrap: (String) -> String) -> String {
            let cutter = wrap("Rect().fill(\"#00ff00\").frame(width: 10, height: 10).blend(\"destinationOut\")")
            return over("#0000ff", "ZStack { Rect().fill(\"#ff0000\").frame(width: 20, height: 20)\(order); \(cutter) }.frame(width: 20, height: 20)")
        }
        let direct = try shot(scene("") { $0 })
        for order in [".zIndex(0)", ".zIndex(-1)"] {
            XCTAssertEqual(try shot(scene(order) { $0 }), direct, order)
            XCTAssertEqual(try shot(scene(order) { "if true { \($0) }" }), direct, order)
        }
        let uncut = try shot(scene(".zIndex(1)") { _ in "" })
        XCTAssertNotEqual(direct, uncut)
        XCTAssertEqual(try shot(scene(".zIndex(1)") { $0 }), uncut)
    }

    func testAMixedViewIsCutByTheCornersOfItsParent() throws {
        func rows(_ heights: [Int], _ blend: String) -> String {
            let rows = heights.map { "Rect().fill(\"#ff0000\").frame(width: 40, height: \($0))\(blend)" }.joined(separator: "\n")
            return over("#0000ff", "VStack(spacing: 0) { \(rows) }.frame(width: 40, height: 30).cornerRadius(15).clip()")
        }
        let rounded = "Rect().fill(\"#ff0000\").frame(width: 40, height: 30).cornerRadius(15) Rect().fill(\"#ff0000\").frame(width: 4, height: 4)"
        let whole = try shot(over("#0000ff", "ZStack { \(rounded) }.frame(width: 40, height: 30).blend(\"plusL\")"))
        for heights in [[30], [12, 18]] { XCTAssertEqual(try shot(rows(heights, ".blend(\"plusL\")")), whole, "\(heights)") }
        XCTAssertNotEqual(try shot(rows([30], "")), whole)
    }

    private func pixels(of picture: Data, count: Int) throws -> [UInt8] {
        try capturedPixels(picture, byteCount: count * 4) { read in
            _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
        }
    }

    private func gap(_ a: Data, _ b: Data) throws -> Int {
        let (a, b) = try (pixels(of: a, count: 120 * 80), pixels(of: b, count: 120 * 80))
        return zip(a, b).map { abs(Int($0) - Int($1)) }.max() ?? 0
    }

    func testEveryKindOfBoxGradientIsMixed() throws {
        for kind in ["linear", "radial", "conic"] {
            let box = "Rect().gradient(type: \"\(kind)\", colors: [\"#ff0000\", \"#ff0000\"]).frame(width: 60, height: 40)"
            for opacity in ["", ".opacity(0.5)"] {
                let solid = "Rect().fill(\"#ff0000\").frame(width: 60, height: 40).blend(\"plusL\")\(opacity)"
                let mixed = try shot(over("#0000ff", "\(box).blend(\"plusL\")\(opacity)"))
                XCTAssertLessThanOrEqual(try gap(mixed, shot(over("#0000ff", solid))), 2, kind + opacity)
                XCTAssertGreaterThan(try gap(mixed, shot(over("#0000ff", box + opacity))), 40, kind + opacity)
            }
        }
    }

    func testATurnedViewIsMixedWithWhatIsBehindIt() throws {
        try XCTSkipUnless(loom_glass_supported())
        let base = "ZStack { Rect().fill(\"#0000ff\").frame(width: 60, height: 40) Rect().fill(\"#00ff00\").frame(width: 60, height: 10) }"
        let views = ["Rect().fill(\"#c00000\").frame(width: 30, height: 30)", "ZStack { Rect().fill(\"#c00000\").frame(width: 30, height: 30) Rect().fill(\"#c0c000\").frame(width: 10, height: 10) }"]
        for view in views {
            for blend in ["plusL", "multiply", "differenceBlendMode"] {
                let upright = try shot("ZStack { \(base) \(view).blend(\"\(blend)\") }")
                XCTAssertGreaterThan(try gap(upright, shot("ZStack { \(base) \(view) }")), 40)
                for turn in [".rotation(90)", ".scale(x: 1, y: -1)", ".transform(matrix: [0, 1, -1, 0, 0, 0])"] {
                    XCTAssertLessThanOrEqual(try gap(shot("ZStack { \(base) \(view)\(turn).blend(\"\(blend)\") }"), upright), 2, blend + turn)
                    XCTAssertLessThanOrEqual(try gap(shot("ZStack { \(base) ZStack { \(view).blend(\"\(blend)\") }\(turn) }"), upright), 2, "a child, " + blend + turn)
                }
            }
        }
    }

    func testBlendsAreMixedInsideThePictureOfAView() throws {
        func layers(_ blend: String) -> String { "ZStack { Rect().fill(\"#0000ff\").frame(width: 40, height: 40) Rect().fill(\"#ff0000\").frame(width: 40, height: 40)\(blend) }" }
        let mixed = "ZStack { Rect().fill(\"#ff00ff\").frame(width: 40, height: 40) }"
        let effect = ".layerEffect(\"identity\", passes: [[\"blur\": [6, 3], \"edge\": \"extend\"]])"
        for (picture, edge) in [(".blur(3)", 10), (effect, 2), (effect + ".scale(x: 1, y: -1)", 2)] {
            let expected = try shot(mixed + picture)
            XCTAssertLessThanOrEqual(try gap(shot(layers(".blend(\"plusL\")") + picture), expected), edge, picture)
            XCTAssertGreaterThan(try gap(shot(layers("") + picture), expected), 100, picture)
        }
    }

    func testAGradientIsMixed() throws {
        let gradient = "Rect().frame(width: 60, height: 40).gradient(colors: [\"#000000\", \"#ff0000\"], angle: 90)"
        let mixed = try shot(over("#0000ff", gradient + ".blend(\"plusL\")"))
        XCTAssertNotEqual(mixed, try shot(over("#0000ff", gradient)))
        XCTAssertNotEqual(mixed, try shot(over("#0000ff", "")))
    }
}

import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class FlatPlanTests: XCTestCase {
    private struct Line: FlatText {
        let string: String
        var size = CGSize(width: 30, height: 10)
    }

    private final class Shaper {
        var refreshed: [String] = []
    }

    private struct Palette: FlatTheme {
        static let tokens = ["accent", "surface", "separator", "text", "red"]
        static let picture = LoomPixelImage.dot()

        static func shade(_ token: String, _ alpha: CGFloat = 1) -> LoomColor {
            LoomColor(red: CGFloat(tokens.firstIndex(of: token) ?? 7) / 8, green: 0, blue: 0, alpha: alpha)
        }

        static func name(_ color: LoomColor) -> String {
            for token in tokens {
                if color == shade(token) { return token }
                if color == shade(token, 0.5) { return token + "/2" }
            }
            return "?"
        }

        func colorOrNil(_ ref: ColorRef?) -> LoomColor? {
            guard case let .token(token)? = ref, Self.tokens.contains(token) else { return nil }
            return Self.shade(token)
        }

        func color(_ ref: ColorRef?, default token: String) -> LoomColor { colorOrNil(ref) ?? Self.shade(token) }
        func resolvedImageScale(fallback: CGFloat) -> CGFloat { fallback + 1 }
        func image(for e: Element, size: CGSize, scale: CGFloat) -> LoomPixelImage? { e.style.image == "missing" ? nil : Self.picture }
        static func faded(_ color: LoomColor, by opacity: CGFloat) -> LoomColor { shade(name(color), opacity) }

        static func drawnCorners(_ s: ElementStyle) -> CGFloat? {
            guard case let .record(corners) = s.corners, corners["curve"]?.text == "drawn" else { return nil }
            return corners["all"]?.asDouble.map { CGFloat($0) }
        }

        static func text(_ e: Element, refreshedBy shaper: Shaper?) -> Line? {
            shaper?.refreshed.append(e.style.text)
            return e.style.text == "unshaped" ? nil : Line(string: e.style.text)
        }

        static func prepared(_ vector: LoomVector) -> CGSize { vector.size }
    }

    private typealias Op = FlatOp<Palette>

    private func plan(_ source: String, scale: CGFloat = 2, factor: CGFloat = 1, shaper: Shaper? = nil, lifts: Bool = false) throws -> FlatDrawing<Palette> {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("HStack(alignment: .top, spacing: 0) { \(source)\n Spacer() }.padding(leading: 11, top: 5)"), trust: .app)
        return try withExtendedLifetime(runtime) {
            _ = runtime.flush()
            LoomHostLayout(measurer: FixedTextMeasurer(image: CGSize(width: 20, height: 20))).placePage(runtime, in: CGSize(width: 200, height: 100))
            let row = try XCTUnwrap(runtime.root.children.first)
            XCTAssertEqual(row.frame.origin, CGPoint(x: 11, y: 5))
            return FlatDrawing(row, theme: Palette(), grid: LoomInterfaceScale(factor: factor, density: scale), shaper: shaper) { lifts && $0.style.image == "avatar" }
        }
    }

    private func number(_ value: CGFloat) -> String { value == value.rounded() ? String(Int(value)) : String(Double(value)) }
    private func frame(_ r: CGRect) -> String { [r.minX, r.minY, r.width, r.height].map(number).joined(separator: " ") }

    private func describe(_ op: Op) -> String {
        switch op {
        case let .fill(r, color, radius, ellipse): return "\(ellipse ? "ellipse" : "fill") \(frame(r)) \(Palette.name(color)) r\(number(radius))"
        case let .drawnFill(r, color, corners): return "drawn \(frame(r)) \(Palette.name(color)) r\(number(corners))"
        case let .stroke(r, color, width, radius): return "stroke \(frame(r)) \(Palette.name(color)) w\(number(width)) r\(number(radius))"
        case let .text(r, line, color, inset, align): return "text \(frame(r)) \(Palette.name(color)) \(line.string) +\(number(inset.leading)) \(align)"
        case let .image(r, _, mode, scale, opacity, radius): return "image \(frame(r)) \(mode) x\(number(scale)) a\(number(opacity)) r\(number(radius))"
        case let .vector(r, _, size, current, tint): return "vector \(frame(r)) \(number(size.width)) \(Palette.name(current)) \(tint.map(Palette.name) ?? "-")"
        case let .translucent(r, opacity, content): return "group \(frame(r)) a\(number(opacity)) [\(content.map(describe).joined(separator: ", "))]"
        }
    }

    private func check(_ source: String, _ expected: [String], line: UInt = #line) throws {
        XCTAssertEqual(try plan(source).ops.map(describe), expected, line: line)
    }

    func testViewsAreDrawnBackToFrontFromTheCornerOfTheRow() throws {
        try check("""
        VStack(alignment: .leading, spacing: 0) {
            Spacer().frame(height: 7)
            ZStack(alignment: .topLeading) {
                Rect().fill(.red).frame(width: 30, height: 20)
                HStack(spacing: 0) {
                    for n in [1, 2] { Rect().fill(.accent).frame(width: 5, height: 5) }
                    if true { Text("a").frame(width: 40, height: 10) }
                }.padding(leading: 3, top: 4).background(.surface)
                Rect().fill(.red).frame(width: 9, height: 9).hidden()
            }
        }
        """, [
            "fill 0 7 30 20 red r0", "fill 0 7 53 14 surface r0", "fill 3 13 5 5 accent r0", "fill 8 13 5 5 accent r0", "text 13 11 40 10 text a +0 start",
        ])
    }

    func testARootIsDrawnFromZeroAndWithoutItsOwnOpacity() throws {
        try check(#"Rect().fill(.red).frame(width: 30, height: 20).border(.accent, 2).opacity(0.5)"#, ["fill 0 0 30 20 red r0", "stroke 0 0 30 20 accent w2 r0"])
        try check(#"Text("a").frame(width: 40, height: 10).opacity(0.5)"#, ["text 0 0 40 10 text a +0 start"])
    }

    func testCirclesAreEllipsesOnlyWhenTheyAreRound() throws {
        try check("Circle().fill(.accent).frame(width: 12, height: 12)", ["ellipse 0 0 12 12 accent r6"])
        try check("Circle().fill(.accent).frame(width: 40, height: 10).border(.red, 2)", ["fill 0 0 40 10 accent r5", "stroke 0 0 40 10 red w2 r5"])
        try check("Rect().fill(.accent).frame(width: 40, height: 10).cornerRadius(99)", ["fill 0 0 40 10 accent r99"])
        try check("Circle().frame(width: 12, height: 12)", [])
    }

    func testABackgroundIsDrawnWithItsOwnCorners() throws {
        try check(#"HStack { }.frame(width: 20, height: 10).background(.surface).cornerRadius(4)"#, ["fill 0 0 20 10 surface r4"])
        try check(#"HStack { }.frame(width: 20, height: 10).background(.surface).cornerRadius(4, curve: "drawn")"#, ["drawn 0 0 20 10 surface r4"])
        try check(#"HStack { }.frame(width: 20, height: 10).cornerRadius(4)"#, [])
    }

    func testBareSearchOmitsSurfaceAndBorder() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("state name = \"\"\n" + #"SearchField("Name", text: $name, chrome: false).border(.red, 1)"#), trust: .app)
        _ = runtime.flush()
        let field = try XCTUnwrap(runtime.root)
        var drawing = FlatDrawing<Palette>()
        drawing.paint(field, field.style, in: CGRect(x: 0, y: 0, width: 40, height: 16), alpha: 1,
                      roundsImage: true, theme: Palette(), grid: LoomInterfaceScale(factor: 1, density: 1),
                      shaper: nil, surface: (Palette.shade("surface"), 6))
        XCTAssertTrue(drawing.ops.isEmpty)
    }

    func testFieldSurfaceUsesTheSameRadiusForFillAndBorder() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("state name = \"\"\n" + #"TextField("Name", text: $name).border(.red, 1)"#), trust: .app)
        _ = runtime.flush()
        let field = try XCTUnwrap(runtime.root)
        var drawing = FlatDrawing<Palette>()
        drawing.paint(field, field.style, in: CGRect(x: 0, y: 0, width: 40, height: 16), alpha: 1,
                      roundsImage: true, theme: Palette(), grid: LoomInterfaceScale(factor: 1, density: 1),
                      shaper: nil, surface: (Palette.shade("surface"), 6))
        XCTAssertEqual(drawing.ops.map(describe), ["fill 0 0 40 16 surface r6", "stroke 0 0 40 16 red w1 r6"])
    }

    func testHairlinesAreOnePixelThick() throws {
        let source = "VStack(spacing: 0) { Divider().padding(leading: 10); HStack(spacing: 0) { Divider().color(.red).frame(height: 8) }; Rect().fill(.red).frame(width: 6, height: 6).border(.accent, 0.5) }.frame(width: 60)"
        func inks(_ scale: CGFloat, _ factor: CGFloat = 1) throws -> [String] {
            try plan(source, scale: scale, factor: factor).ops.compactMap {
                switch $0 {
                case let .fill(r, color, _, _) where Palette.name(color) == "separator": return "\(number(r.minX)) \(number(r.width)) \(number(r.height))"
                case let .fill(r, _, _, _) where r.width < 6: return "\(number(r.width)) \(number(r.height))"
                case let .stroke(_, _, width, _): return number(width)
                default: return nil
                }
            }
        }
        XCTAssertEqual(try inks(1), ["10 50 1", "1 8", "1"])
        XCTAssertEqual(try inks(4, 2), ["10 50 1", "1 8", "0.25"])
    }

    func testAPlainFillFadesItsColor() throws {
        try check("HStack(spacing: 0) { Rect().fill(.red).frame(width: 8, height: 8).opacity(0.5); Circle().fill(.accent).frame(width: 8, height: 8).opacity(0.5); Rect().fill(.red).frame(width: 8, height: 8) }", [
            "fill 0 0 8 8 red/2 r0", "ellipse 8 0 8 8 accent/2 r4", "fill 16 0 8 8 red r0",
        ])
    }

    func testAFadedLeafWithSeveralInksIsDrawnAsOneGroup() throws {
        try check(#"""
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 8, height: 8).border(.accent, 2).opacity(0.5)
            Text("a").frame(width: 40, height: 10).background(.surface).opacity(0.5)
            Text("unshaped").frame(width: 40, height: 10).opacity(0.5)
        }
        """#, [
            "group 0 0 8 8 a0.5 [fill 0 0 8 8 red r0, stroke 0 0 8 8 accent w2 r0]",
            "group 0 8 40 10 a0.5 [fill 0 8 40 10 surface r0, text 0 8 40 10 text a +0 start]",
        ])
    }

    func testPicturesKeepTheirPaddingCornersAndOpacity() throws {
        let clipped = #".frame(width: 20, height: 20).cornerRadius(99).clip()"#
        try check(#"Image("photo")"# + clipped, ["image 0 0 20 20  x3 a1 r0"])
        try check(#"Image("photo").padding(2)"# + clipped, ["image 2 2 16 16  x3 a1 r8"])
        try check(#"HStack(spacing: 0) { Image("photo")"# + clipped + #"; Image("photo").frame(width: 20, height: 20).cornerRadius(6).opacity(0.5); Image("missing").frame(width: 20, height: 20); Image("").frame(width: 20, height: 20) }"#, [
            "image 0 0 20 20  x3 a1 r10", "image 20 0 20 20  x3 a0.5 r0",
        ])
        try check(#"Image("photo").padding(8).frame(width: 10, height: 10)"#, [])
    }

    func testVectorsAreInsetAndTintedOnlyWhenAsked() throws {
        let svg = ##"Svg("<svg viewBox='0 0 24 24'><rect width='24' height='24'/></svg>")"##
        try check(svg + ".frame(width: 24, height: 24)", ["vector 0 0 24 24 24 text -"])
        try check("HStack(spacing: 0) { " + svg + ".padding(2).frame(width: 24, height: 24).color(.red).tint(.accent).opacity(0.5) }", [
            "group 0 0 24 24 a0.5 [vector 2 2 20 20 24 red accent]",
        ])
    }

    func testWhatCoversALiftedPictureIsRaisedAboveIt() throws {
        let plan = try plan(#"""
        ZStack(alignment: .topTrailing) {
            HStack(alignment: .top, spacing: 0) {
                ZStack(alignment: .topLeading) {
                    Rect().fill(.surface).frame(width: 30, height: 30)
                    Image("avatar").frame(width: 20, height: 20).background(.red)
                    Rect().fill(.accent).frame(width: 7.5, height: 6)
                }
                Text("a").frame(width: 40, height: 10)
                Image("avatar").frame(width: 20, height: 20)
                Image("avatar").frame(width: 20, height: 20)
            }.padding(leading: 40)
            Rect().fill(.red).frame(width: 5, height: 5)
        }
        """#, lifts: true)
        XCTAssertEqual(plan.ops.map(describe), ["fill 40 0 30 30 surface r0", "text 70 0 40 10 text a +0 start"])
        XCTAssertEqual(plan.overlays.map { $0.map(describe) }, [["fill 40 0 7.5 6 accent r0"], [], ["fill 145 0 5 5 red r0"]])
        XCTAssertNil(plan.overlay(1, scale: 2))
        let last = try XCTUnwrap(plan.overlay(2, scale: 2))
        XCTAssertEqual(last.box, CGRect(x: 145, y: 0, width: 5, height: 5))
        XCTAssertEqual(last.ops.map(describe), ["fill 0 0 5 5 red r0"])
    }

    func testWhatTouchesARaisedPartIsRaisedWithIt() {
        func fill(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> Op { .fill(CGRect(x: x, y: y, width: w, height: h), Palette.shade("red"), 0, ellipse: false) }
        var plan = FlatDrawing<Palette>()
        plan.append(fill(0, 0, 300, 60))
        plan.lift(CGRect(x: 10, y: 10, width: 40, height: 40))
        plan.append(fill(60, 10, 100, 20))
        plan.append(fill(40, 40, 12, 12))
        plan.append(fill(51, 45, 20, 4))
        plan.append(fill(50, 0, 10, 10))
        plan.lift(CGRect(x: 200, y: 10, width: 40, height: 40))
        plan.append(fill(230, 40, 12, 12))
        plan.append(fill(66, 46, 2, 2))
        XCTAssertEqual(plan.ops.map { frame($0.rect) }, ["0 0 300 60", "60 10 100 20", "50 0 10 10"])
        XCTAssertEqual(plan.overlays.map { $0.map { frame($0.rect) } }, [["40 40 12 12", "51 45 20 4", "66 46 2 2"], ["230 40 12 12"]])
    }

    func testARaisedPictureCoversWholePixelsAroundAllItsParts() throws {
        let plan = try plan(#"""
        ZStack(alignment: .topLeading) {
            Image("avatar").frame(width: 40, height: 40)
            HStack { Rect().fill(.red).frame(width: 4, height: 4) }.padding(leading: 10.25, top: 3.75)
            HStack { Rect().fill(.accent).frame(width: 5, height: 5).border(.red, 1).opacity(0.5) }.padding(leading: 20, top: 9.25)
        }
        """#, lifts: true)
        XCTAssertEqual(plan.ops.count, 0)
        let raised = try XCTUnwrap(plan.overlay(0, scale: 2))
        XCTAssertEqual(raised.box, CGRect(x: 10, y: 3.5, width: 15, height: 11))
        let parts = try XCTUnwrap(plan.overlays.first)
        XCTAssertTrue(parts.allSatisfy { raised.box.contains($0.rect) })
        XCTAssertEqual(raised.ops.map(\.rect), parts.map { $0.rect.offsetBy(dx: -raised.box.minX, dy: -raised.box.minY) })
        guard case let .translucent(group, _, content)? = raised.ops.last else { return XCTFail() }
        XCTAssertEqual(content.map(\.rect), [group, group])
    }

    func testTheShaperOfTheRowSeesEveryText() throws {
        let shaper = Shaper()
        let plan = try plan(#"HStack { Text("a"); Text("b").opacity(0.5); Text("c").hidden(); Rect() }"#, shaper: shaper)
        XCTAssertEqual(shaper.refreshed, ["a", "b"])
        XCTAssertEqual(plan.ops.count, 2)
    }

    func testABitmapIsAsWideAsItsInk() {
        let size = CGSize(width: 300, height: 20)
        func text(_ align: Align, x: CGFloat = 0, width: CGFloat = 200) -> Op {
            .text(CGRect(x: x, y: 0, width: width, height: 20), Line(string: "a"), Palette.shade("text"), Insets(leading: 4), align)
        }
        let fill = Op.fill(CGRect(x: 10, y: 0, width: 30.2, height: 20), Palette.shade("red"), 0, ellipse: false)
        XCTAssertEqual(Op.usedWidth([], size: size), 0)
        XCTAssertEqual(Op.usedWidth([fill], size: size), 41)
        XCTAssertEqual(Op.usedWidth([fill, text(.start, x: 10)], size: size), 46)
        XCTAssertEqual(Op.usedWidth([text(.center)], size: size), 200)
        XCTAssertEqual(Op.usedWidth([text(.end, x: 150)], size: size), 300)
        XCTAssertEqual(Op.usedWidth([.translucent(CGRect(x: 0, y: 0, width: 250, height: 20), 0.5, [text(.start)])], size: size), 36)
    }
}

private extension LoomPixelImage {
    static func dot() -> LoomPixelImage {
        #if canImport(CoreGraphics)
        return CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.makeImage()!
        #else
        return LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 0, 255])!
        #endif
    }
}

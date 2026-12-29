import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeHostTextParityTests: HostTextTestCase {
    private let names = [
        "Alice Cooper",
        "W",
        "Жанна Агузарова",
        "李小龙",
        "مرحبا بالعالم",
        "Émile Zola 👋",
        "Name with trailing space ",
        "A considerably longer profile name that will wrap onto a second line here",
    ]

    private func mount(_ source: String, state: [String: Value]) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: state,
                            frame: NSRect(x: 0, y: 0, width: 900, height: 300), trust: .app, rendersInitially: false)
        view.updateNow()
        return view
    }

    private func raster(_ box: TextBox, size: CGSize, scale: CGFloat) throws -> Data {
        let image = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: size, scale: scale,
                                                      inset: Insets(), align: .start, space: CGColorSpace(name: CGColorSpace.sRGB)!))
        return try XCTUnwrap(image.dataProvider?.data) as Data
    }

    private func compare(_ text: String, size: CGFloat, weight: String, width: CGFloat, lines: Int, center: Bool) throws {
        let font = NSFont.systemFont(ofSize: size, weight: LoomTheme.weight(weight).native)
        let string = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor.black])
        guard let host = TextSystem.shapeAttributedText(string, maxWidth: width, alignment: center ? .center : .natural, lineLimit: lines) else {
            return XCTFail("no host layout for \(text)")
        }
        let id = "parity/\(text)/\(size)/\(width)/\(lines)"
        LoomHostText.shared.register(id, host.withFixedColors())
        let align = center ? ".textAlign(.center)" : ".textAlign(.natural)"
        let view = try mount("""
        state text = ""
        state host = []
        state size = 13
        state width = 100
        state lines = 1
        ZStack(alignment: .topLeading) {
            Text(spans: host).id("host")
            Text(spans: [["text": text]]).font(size: size, weight: .\(weight)).fontDesign(.app).lineLimit(lines)\(align).frame(width: width).id("native")
        }
        """, state: ["text": .string(text), "host": .list([.record(["text": .string(text), "host": .string(id)])]),
                     "size": .double(Double(size)), "width": .double(Double(host.size.width)), "lines": .int(lines)])
        let hostBox = try XCTUnwrap(view.rustPage?.drawnText("host"))
        let native = try XCTUnwrap(view.element(id: "native"))
        let nativeBox = try XCTUnwrap(view.textBox(native))
        let label = "\(text) \(size) \(width) \(lines)"
        XCTAssertEqual(nativeBox.size, host.size, label)
        XCTAssertEqual(native.frame.size, host.size, label)
        XCTAssertEqual(nativeBox.lines.count, host.lines.count, label)
        for (a, b) in zip(nativeBox.lines, host.lines) {
            XCTAssertEqual(CTLineGetStringRange(a).location, CTLineGetStringRange(b).location, label)
        }
        for (a, b) in zip(nativeBox.origins, host.origins) {
            XCTAssertEqual(a.x, b.x, accuracy: 0.001, label)
            XCTAssertEqual(a.y, b.y, accuracy: 0.001, label)
        }
        let measured = LoomTextMeasure.measure(text, font: .record(["size": .double(Double(size)), "weight": .string(weight)]),
                                               maxWidth: .double(Double(width)), lineLimit: .int(lines))
        XCTAssertEqual(measured, [Double(host.size.width), Double(host.size.height), Double(host.lines.count)], label)
        for scale in [CGFloat(1), 2] {
            let a = try raster(nativeBox, size: host.size, scale: scale), b = try raster(hostBox, size: host.size, scale: scale)
            var worst = 0, count = 0, firstAt = -1
            for i in 0..<min(a.count, b.count) where a[i] != b[i] { worst = max(worst, abs(Int(a[i]) - Int(b[i]))); count += 1; if firstAt < 0 { firstAt = i } }
            XCTAssertEqual(count, 0, "\(label) @\(scale)x worst \(worst) first \(firstAt) a \(a[max(0,firstAt)]) b \(b[max(0,firstAt)]) smooth \(nativeBox.smoothFonts(at: scale)) \(hostBox.smoothFonts(at: scale))")
        }
    }

    func testNativeTextMatchesHostShapedTextAcrossProfileSizes() throws {
        for name in names {
            for size in [CGFloat(18), 16.5, 15.25, 14] {
                for (width, lines) in [(CGFloat(1000), 1), (180, 1), (90, 1), (220, 2)] {
                    try compare(name, size: size, weight: "medium", width: width, lines: lines, center: true)
                }
            }
            try compare(name, size: 13, weight: "regular", width: 400, lines: 1, center: false)
            try compare(name, size: 12, weight: "medium", width: 400, lines: 1, center: false)
        }
    }

    func testPillSpanMatchesTheNativeTopicCaptionGeometry() throws {
        for title in ["Hiking club", "منتدى المدينة", "日本語のフォーラム"] {
            let font = NSFont.systemFont(ofSize: 13, weight: .medium)
            let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
            let spacing = floor(lineHeight * 0.12)
            let view = try mount("""
            state title = ""
            ZStack(alignment: .topLeading) {
                Text(spans: [["text": title, "background": "#3366ff33", "pill": true]]).font(size: 13, weight: .medium)
                    .textAlign(.center).padding(leading: 10, trailing: 10, top: 2).id("pill")
            }
            """, state: ["title": .string(title)])
            let element = try XCTUnwrap(view.element(id: "pill"))
            let box = try XCTUnwrap(view.textBox(element))
            let line = try XCTUnwrap(box.lines.first)
            let lineWidth = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line))
            let shapedWidth = ceil(lineWidth)
            XCTAssertEqual(box.backgrounds.count, 1)
            guard case let .pill(rect)? = box.backgroundFigures().first?.figure else { return XCTFail(title) }
            let origin = try XCTUnwrap(box.origins.first)
            XCTAssertEqual(rect.width, shapedWidth + 20, accuracy: 0.001, title)
            XCTAssertEqual(rect.height, lineHeight + 5, title)
            XCTAssertEqual(rect.minX, -10, accuracy: 0.001, title)
            XCTAssertEqual(rect.minY, -2, title)
            XCTAssertEqual(origin.y - rect.minY, lineHeight - 2 * spacing + 2, title)
            XCTAssertEqual(origin.x - rect.minX, CGFloat(CTLineGetPenOffsetForFlush(line, 0.5, Double(shapedWidth + 20))), accuracy: 0.001, title)
            let image = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: element.frame.size, scale: 2,
                                                          inset: Insets(top: 2, leading: 10, bottom: 0, trailing: 10), align: .center,
                                                          space: CGColorSpace(name: CGColorSpace.sRGB)!))
            let data = try XCTUnwrap(image.dataProvider?.data) as Data
            let o = TextLayer.outset
            let corner = (Int(o.height * 2) + 1) * image.bytesPerRow + (Int(o.width * 2) + Int(rect.height)) * 4 + 3
            XCTAssertGreaterThan(data[corner], 0, title)
        }
    }

    func testPillSpanModifierCompilesToAPillRecord() throws {
        let view = try mount("""
        Text { Span("Hiking club").pill(.accent, padding: 6) }.padding(h: 6, top: 2, bottom: 3).id("pill")
        """, state: [:])
        let box = try XCTUnwrap(view.element(id: "pill").flatMap(view.textBox))
        XCTAssertEqual(box.backgrounds.count, 1)
        XCTAssertEqual(box.backgrounds.first?.shape, .pill)
        XCTAssertEqual(box.backgrounds.first?.padding, 6)
    }
}

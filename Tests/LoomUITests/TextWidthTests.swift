#if DEBUG && os(macOS)
import AppKit
@testable import LoomCore
@testable import LoomUI
import XCTest

final class TextWidthTests: RustPageTestCase {
    private let page = """
    state wide = 300
    state ink = "#0000ff"
    state side = 13
    state smooth = true
    state texts = []
    VStack(spacing: 4, alignment: .leading) {
        for text in texts key text {
            HStack { Text(text).font(size: side).color(ink).smoothFonts(smooth).lineLimit(1).grow(1) }.frame(width: wide)
        }
    }
    """
    private let titles = ["Appearance", "Today", "Тема", "Аккаунт", "Уведомления", "Notifications and Sounds of all chats", "Уведомления и звуки всех чатов", "Active Sessions and Devices"]

    private func pixels(_ image: CGImage) -> [UInt32] {
        var result = [UInt32](repeating: 0, count: image.width * image.height)
        result.withUnsafeMutableBytes { bytes in
            let context = CGContext(data: bytes.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4, space: LoomRasterSpace.sRGB,
                                    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
            context.setBlendMode(.copy)
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
        return result
    }

    private func pictures(_ layer: CALayer) -> [ObjectIdentifier: AnyObject] {
        var result: [ObjectIdentifier: AnyObject] = [:]
        if let contents = layer.contents as AnyObject? { result[ObjectIdentifier(contents)] = contents }
        for child in layer.sublayers ?? [] { result.merge(pictures(child)) { $1 } }
        return result
    }

    private func set(_ values: [String: Value], in view: LoomView) {
        for (name, value) in values { view.runtime.set(name, value) }
        view.updateNow()
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    }

    func testCompactPicturesHoldLettersNearTheEdge() throws {
        let texts = ["Александр", "Друзья", "Жизнь", "Любовь", "Тема", "Сегодня", "Уведомления", "Хорошо", "Appearance", "Today", "Videos", "Sounds", "друзья", "jar", "fjord", "العربية لغة"]
        let source = """
        state texts = []
        VStack(spacing: 2, alignment: .leading) {
            for text in texts key text {
                Text(text).font(size: 13).fillWidth()
                Text(text).font(size: 13).smoothFonts().fillWidth()
                Text(text).font(size: 13, weight: "bold").smoothFonts().fillWidth()
                Text { Span(text).italic() }.font(size: 17).fillWidth()
                Text { Span(text).italic() }.font(size: 17).smoothFonts().fillWidth()
                Text(text).font(size: 13).textAlign(.trailing).fillWidth()
                Text(text).font(size: 13).textAlign(.trailing).smoothFonts().fillWidth()
            }
        }.frame(width: 300)
        """
        let view = try loomView(source, width: 300, height: 3000, state: ["texts": .list(texts.map(Value.string))], encoded: true)
        view.updateNow()
        let ink = CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1)
        var row: [String: Int] = [:], compact = 0, wide: [String] = []
        view.runtime.root.forEachDescendant { element in
            guard element.kind == .text, let box = element.textLayout as? TextBox else { return }
            let text = box.string as String, kind = row[text, default: 0], size = element.frame.size
            row[text] = kind + 1
            for scale in [CGFloat(1), 2] {
                let name = "\(text) \(kind) \(scale)x"
                let plan = TextRasterizer.plan(box, color: ink, size: size, scale: scale, inset: Insets(), align: element.style.textAlign, space: LoomRasterSpace.sRGB)
                guard plan.mode != 0 else { wide.append(name); continue }
                compact += 1
                XCTAssertLessThan(plan.size.width, 200, name)
                guard let full = TextRasterizer.draw(box, color: ink, size: size, scale: scale, inset: Insets(), align: element.style.textAlign, space: LoomRasterSpace.sRGB),
                      let small = TextRasterizer.raster(plan, box: box, color: ink, scale: scale) else { return XCTFail(name) }
                let all = pixels(full), part = pixels(small), edge = Int(TextLayer.outset.width * scale)
                let left = plan.mode == 1 ? edge : full.width - edge - small.width, top = (full.height - small.height) / 2
                var wrong = 0
                for y in 0 ..< full.height {
                    for x in 0 ..< full.width {
                        let isInside = (left ..< left + small.width).contains(x) && (top ..< top + small.height).contains(y)
                        if all[y * full.width + x] != (isInside ? part[(y - top) * small.width + x - left] : 0) { wrong += 1 }
                    }
                }
                XCTAssertEqual(wrong, 0, name)
            }
        }
        XCTAssertEqual(row.count, texts.count)
        let upright = wide.filter { name in texts.prefix(12).contains { name.hasPrefix($0) } && ["0 2.0x", "1 2.0x", "2 2.0x"].contains { name.hasSuffix($0) } }
        XCTAssertEqual(upright, [])
        print("compact \(compact), wide \(wide)")
    }

    func testWrappedLinesKeepTheirPictureUntilTheyMove() throws {
        let source = #"""
        VStack(spacing: 6) {
            for i in range(6) key i {
                Text("Row \(i): many words that go over more than one line in this narrow box, and then some more of them").padding(8).fillWidth()
            }
        }.fillWidth().fillHeight()
        """#
        for isRust in pageDisplays {
            _ = try playInEngine(isRust: isRust, source, size: CGSize(width: 331, height: 420)) { hand in
                let layer = try XCTUnwrap(hand.view.rustPage?.shownContent ?? hand.view.layer)
                let window = try XCTUnwrap(hand.view.window)
                let narrow = pictures(layer)
                window.setContentSize(CGSize(width: 340, height: 420))
                RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                let wrapped = pictures(layer)
                XCTAssertEqual(wrapped.keys.filter { narrow[$0] == nil }.count, 6)
                window.setContentSize(CGSize(width: 352, height: 420))
                RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                XCTAssertEqual(Set(pictures(layer).keys), Set(wrapped.keys), "Rust \(isRust)")
            }
        }
    }

    func testWrappedTextPixelsAfterResize() throws {
        let source = #"""
        VStack(spacing: 6, alignment: .leading) {
            Text("Row 0: many words that go over more than one line in this narrow box, and then some more of them").padding(8).fillWidth()
            Text("שלום עולם שלום עולם שלום עולם שלום עולם שלום עולם שלום עולם שלום עולם").fillWidth()
            Text("These words are centred and run across several lines in this column").textAlign(.center).fillWidth()
            Text("These words are aligned with the right edge of this narrow column").textAlign(.trailing).fillWidth()
            Text("These words do not fit on a single line and end with an ellipsis").lineLimit(1).fillWidth()
            Text { Span("Before "); Span("hidden").spoiler(); Span(" after and many more words on another line") }.fillWidth()
        }.fillWidth().fillHeight()
        """#
        var reference: [Data] = []
        for isRust in pageDisplays {
            _ = try playInEngine(isRust: isRust, source, size: CGSize(width: 340, height: 420)) { hand in
                let view = hand.view
                func freezeDust(_ layer: CALayer) {
                    if let dust = layer as? CAEmitterLayer {
                        dust.seed = 7
                        dust.speed = 0
                        dust.timeOffset = 1
                    }
                    layer.sublayers?.forEach(freezeDust)
                }
                for (i, width) in [352, 331, 340, 352].enumerated() {
                    if i == 2 { view.theme = .dark }
                    try XCTUnwrap(view.window).setContentSize(CGSize(width: width, height: 420))
                    set([:], in: view)
                    freezeDust(try XCTUnwrap(view.layer))
                    let data = try snapshot(view)
                    if isRust && hasSwiftDisplay { XCTAssertEqual(data, reference[i], "step \(i)") } else { reference.append(data) }
                }
            }
        }
    }

    private func snapshot(_ view: LoomView) throws -> Data {
        let image = try coreAnimationImage(of: XCTUnwrap(view.layer))
        return Data(bytes: image.bitmapData!, count: image.bytesPerRow * image.pixelsHigh)
    }

    func testWrappedSelectionAndColorMatchAFreshPage() throws {
        let source = #"""
        state ink = "#335588"
        VStack {
            Text("Row 0: many words that go over more than one line in this narrow box, and then some more of them").color(ink).padding(8).fillWidth()
            Text("Select a word and keep it selected when the lines change").selectable().id("selection").fillWidth()
        }.fillWidth().fillHeight()
        """#
        for isRust in pageDisplays {
            func render(from width: CGFloat, ink: String) throws -> Data {
                var data: Data?
                _ = try playInEngine(isRust: isRust, source, size: CGSize(width: width, height: 160), state: ["ink": .string(ink)]) { hand in
                    let view = hand.view
                    view.setTextSelection(try XCTUnwrap(view.element(id: "selection")), NSRange(location: 0, length: 6))
                    try XCTUnwrap(view.window).setContentSize(CGSize(width: 352, height: 160))
                    set(["ink": .string("#009900")], in: view)
                    XCTAssertEqual(view.selectedText, "Select")
                    data = try snapshot(view)
                }
                return try XCTUnwrap(data)
            }
            XCTAssertEqual(try render(from: 340, ink: "#335588"), try render(from: 352, ink: "#009900"))
        }
    }

    func testATextKeepsItsPictureWhileItsWidthChanges() throws {
        for isRust in [false, true] {
            _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 340, height: 300), state: ["texts": .list(titles.map(Value.string))]) { hand in
                let layer = try XCTUnwrap(hand.view.layer)
                set(["ink": .string("#ff0000")], in: hand.view)
                var last = pictures(layer), new = 0
                for step in 1 ... 10 {
                    set(["wide": .int(300 + step)], in: hand.view)
                    let now = pictures(layer)
                    new += now.keys.filter { last[$0] == nil }.count
                    last = now
                }
                XCTAssertEqual(new, 0, isRust ? "Rust" : "Swift")
            }
        }
    }

    func testAKeptPictureGoesWhenTheTextLooksDifferent() throws {
        let start: [String: Value] = ["texts": .list(titles.map(Value.string)), "ink": .string("#ff0000"), "wide": .int(305)]
        let changes: [[String: Value]] = [
            ["ink": .string("#00aa00")], ["side": .int(15)], ["smooth": .bool(false)], ["wide": .int(120)],
            ["texts": .list(titles.reversed().map { .string($0 + " 2") })], ["texts": .list(titles.dropFirst(3).map(Value.string))],
        ]
        for isRust in [false, true] {
            for (index, change) in changes.enumerated() {
                var kept: Data?, fresh: Data?
                _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 340, height: 300), state: ["texts": .list(titles.map(Value.string))]) { hand in
                    set(["ink": .string("#ff0000")], in: hand.view)
                    set(["wide": .int(305)], in: hand.view)
                    set(change, in: hand.view)
                    let image = try coreAnimationImage(of: XCTUnwrap(hand.view.layer))
                    kept = Data(bytes: image.bitmapData!, count: image.bytesPerRow * image.pixelsHigh)
                }
                _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 340, height: 300), state: start.merging(change) { $1 }) { hand in
                    let image = try coreAnimationImage(of: XCTUnwrap(hand.view.layer))
                    fresh = Data(bytes: image.bitmapData!, count: image.bytesPerRow * image.pixelsHigh)
                }
                XCTAssertTrue(kept != nil && kept == fresh, "\(isRust ? "Rust" : "Swift"), change \(index)")
            }
        }
    }
}
#endif

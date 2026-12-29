import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class CounterTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomView {
        let view = try loomView(source, width: 300, height: 200, encoded: true)
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 200), deferred: true)
        view.updateNow()
        return view
    }

    func testWholeTextCountMatchesTheGeneralSplit() {
        for text in ["1,234", "-42", "+7", "12 345", "3.5%", "\u{0663}4", "9"] {
            var general: [CounterBox.Segment] = []
            for ch in text { general.append(CounterBox.Segment(text: String(ch), numeric: ch.wholeNumberValue != nil)) }
            XCTAssertEqual(CounterBox.segments(text, count: text), general, text)
        }
        let shorter = plan("123", "13")
        XCTAssertEqual(shorter.steps, [.keep(0), .keep(2)])
        XCTAssertEqual(shorter.removed, [1])
    }

    private func plan(_ old: String, _ new: String) -> LoomCounterRoll.Plan {
        func glyphs(_ text: String) -> [LoomCounterRoll.Plan.Glyph] {
            CounterBox.segments(text, count: text).map { .init(segment: $0, position: .zero) }
        }
        return .init(from: glyphs(old), leaving: [], to: glyphs(new), animated: false, reversed: false)
    }

    func testSegmentsFollowCount() {
        XCTAssertEqual(CounterBox.segments("128", count: "128").map(\.text), ["1", "2", "8"])
        let partial = CounterBox.segments("12 participants", count: "12")
        XCTAssertEqual(partial.map(\.text), ["1", "2", " participants"])
        XCTAssertEqual(partial.map(\.numeric), [true, true, false])
        XCTAssertEqual(CounterBox.segments("1.2K", count: "1234").map(\.text), ["1.2K"])
        XCTAssertEqual(CounterBox.segments("ab", count: "").map(\.text), ["ab"])
        XCTAssertEqual(CounterBox.numericValue(CounterBox.segments("1:05", count: "1:05")), 105)
        XCTAssertEqual(CounterBox.numericValue(CounterBox.segments("-5", count: "-5")), -5)
        XCTAssertEqual(CounterBox.numericValue(CounterBox.segments("\u{2212}3 km", count: "3")), -3)
        XCTAssertEqual(CounterBox.numericValue(CounterBox.segments("COVID-19", count: "19")), 19)
    }

    func testMatchKeepsPrefixAndSuffixAndAlignsTheRestRight() {
        let grow = plan("99", "100")
        XCTAssertEqual(grow.steps, [.enter(replacing: nil), .enter(replacing: 0), .enter(replacing: 1)])
        XCTAssertTrue(grow.removed.isEmpty)
        let tick = plan("1,234", "1,235")
        XCTAssertEqual(tick.steps, [.keep(0), .keep(1), .keep(2), .keep(3), .enter(replacing: 4)])
        let shrink = plan("1,000", "999")
        XCTAssertEqual(shrink.steps, [.enter(replacing: 2), .enter(replacing: 3), .enter(replacing: 4)])
        XCTAssertEqual(shrink.removed, [0, 1])
        let comma = plan("1,999", "2,000")
        XCTAssertEqual(comma.steps, [.enter(replacing: 0), .keep(1), .enter(replacing: 2), .enter(replacing: 3), .enter(replacing: 4)])
    }

    func testCompilesCounterModifiersAndRejectsModes() throws {
        let doc = try LoomCompiler.compile("state n = 1\nVStack { Text(\"\\(n)\").counter() Text(\"b 1\").counter(count: \"1\", reversed: true) }")
        let rt = LoomTestPage(document: try Document(data: doc.encoded()))
        var texts: [Element] = []
        rt.root.forEachDescendant { if $0.kind == .text { texts.append($0) } }
        XCTAssertEqual(texts.map { $0.style.counter.isEmpty }, [false, false])
        XCTAssertEqual(texts[1].style.counterCount, "1")
        XCTAssertTrue(texts[1].style.counterReversed)
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").counter(\"rolling\")"))
    }

    func testDigitsAreTabularAndPlacedLikeTheWholeLine() throws {
        let view = try makeView("state n = 11\nVStack(alignment: .leading) { Text(\"\\(n)\").counter().id(\"digits\") }")
        let e = try XCTUnwrap(view.element(id: "digits"))
        let box = view.textSystem.counterBox(e)
        XCTAssertEqual(box.key.font.digits, true)
        XCTAssertEqual(box.boxes[0].size.width, box.boxes[1].size.width, accuracy: 0.01)
        XCTAssertEqual(box.offsets[1], box.advances[0], accuracy: 0.01)
        XCTAssertEqual(box.advances[0], box.advances[1], accuracy: 0.01)
        XCTAssertEqual(e.frame.width, box.size.width)
        XCTAssertEqual(view.attachmentLayers(id: "digits").flatMap { [$0] + ($0.sublayers ?? []) }.filter { $0.contents != nil }.count, 2)
        view.runtime.set("n", .int(10))
        view.updateNow()
        let after = view.textSystem.counterBox(try XCTUnwrap(view.element(id: "digits")))
        XCTAssertEqual(after.size.width, box.size.width, accuracy: 0.01)
    }

    func testDigitSwapReusesTheWholeLineMetricsExactly() throws {
        let pairs: [(String, String, String?)] = [
            ("11", "10", nil), ("19", "20", nil), ("1,234", "9,876", nil), ("-42", "-57", nil), ("3.5%", "8.1%", nil),
            ("12 345", "67 890", nil), ("1:05", "4:59", nil), ("$100", "$711", nil), ("0", "1", nil), ("7777", "1111", nil),
            ("12 participants", "47 participants", "12"), ("a 1 b", "a 8 b", "1")
        ]
        for size in [9, 11, 13, 17, 24] {
            for weight in ["regular", "medium", "bold"] {
                for (from, to, count) in pairs {
                    let countText = count.map { c -> String in from == to ? c : String(to.filter(\.isNumber).prefix(c.count)) }
                    let source = "state t = \"\(from)\"\nstate c = \"\(count ?? "")\"\nVStack(alignment: .leading) { Text(t).font(size: \(size), weight: \"\(weight)\").counter(\(count == nil ? "" : "count: c")) }"
                    let view = try makeView(source)
                    let first = view.textSystem.counterBox(try XCTUnwrap(view.elements(where: { $0.kind == .text }, limit: 1).first))
                    view.runtime.set("t", .string(to))
                    if let countText { view.runtime.set("c", .string(countText)) }
                    view.updateNow()
                    let e = try XCTUnwrap(view.elements(where: { $0.kind == .text }, limit: 1).first)
                    e.textLayout = first
                    let swapped = view.textSystem.counterBox(e)
                    XCTAssertFalse(swapped === first, "\(from) -> \(to)")
                    XCTAssertNotNil(CounterBox.digitSwap(first, key: swapped.key, segments: swapped.segments, box: { view.textSystem.box(for: TextKey(text: $0, font: swapped.key.font, lineLimit: 1, align: .start, strike: false, underline: false)) }), "\(from) -> \(to)")
                    e.textLayout = nil
                    let full = view.textSystem.counterBox(e)
                    let label = "\(from) -> \(to) at \(size) \(weight)"
                    XCTAssertEqual(swapped.segments, full.segments, label)
                    XCTAssertEqual(swapped.offsets, full.offsets, label)
                    XCTAssertEqual(swapped.advances, full.advances, label)
                    XCTAssertEqual(swapped.size, full.size, label)
                    XCTAssertEqual(swapped.baseline, full.baseline, label)
                    XCTAssertEqual(swapped.mid, full.mid, label)
                    XCTAssertEqual(swapped.morphHeight, full.morphHeight, label)
                    XCTAssertEqual(swapped.boxes.map(\.size), full.boxes.map(\.size), label)
                    XCTAssertEqual(swapped.key, full.key, label)
                }
            }
        }
    }

    func testDigitSwapRefusesStructuralChanges() {
        func seg(_ t: String) -> [CounterBox.Segment] { CounterBox.segments(t, count: t) }
        let system = TextSystem(theme: .light)
        var font = FontSpec(); font.digits = true
        func full(_ t: String) -> CounterBox {
            let key = CounterBox.Key(text: t, font: font, count: t)
            let boxes = seg(t).map { system.box(for: TextKey(text: $0.text, font: font, lineLimit: 1, align: .start, strike: false, underline: false)) }
            return CounterBox(key: key, segments: seg(t), boxes: boxes, offsets: boxes.map { _ in 0 }, advances: boxes.map { _ in 0 }, size: .zero, baseline: 0, mid: 0, morphHeight: 0)
        }
        let lookup: (String) -> TextBox = { system.box(for: TextKey(text: $0, font: font, lineLimit: 1, align: .start, strike: false, underline: false)) }
        for (a, b) in [("99", "100"), ("1,234", "1.234"), ("12", "12"), ("-4", "+4"), ("1", "a")] {
            XCTAssertNil(CounterBox.digitSwap(full(a), key: CounterBox.Key(text: b, font: font, count: b), segments: seg(b), box: lookup), "\(a) -> \(b)")
        }
        XCTAssertNotNil(CounterBox.digitSwap(full("1,234"), key: CounterBox.Key(text: "1,235", font: font, count: "1,235"), segments: seg("1,235"), box: lookup))
    }

    private func drain(timeout: TimeInterval = 5, until done: () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while !done() && Date() < deadline {
            autoreleasepool {
                CATransaction.begin(); CATransaction.commit(); CATransaction.flush()
                _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
            }
        }
    }

    func testCounterViewIsFreedWhileAnimating() throws {
        weak var weakView: LoomView?
        weak var weakGlyph: CALayer?
        try autoreleasepool {
            let view = try makeView("state n = 9\nVStack { Text(\"\\(n)\").counter().id(\"digits\") }")
            view.runtime.set("n", .int(10))
            view.updateNow()
            weakGlyph = try XCTUnwrap(view.attachmentLayers(id: "digits").flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.contents != nil })
            weakView = view
            windows.forEach { $0.contentView = nil; $0.close() }
            windows = []
        }
        drain { weakView == nil && weakGlyph == nil }
        XCTAssertNil(weakView, "LoomView with a running counter leaked")
        XCTAssertNil(weakGlyph, "counter glyph leaked")
    }

    func testCounterViewIsFreedAfterItsAnimationsEnd() throws {
        weak var weakView: LoomView?
        try autoreleasepool {
            let view = try makeView("state n = 9\nWrap { for i in range(20) { Text(\"\\(n + i)\").counter() Text(\"a\\(n)\").counter(count: \"\\(n)\") } }")
            view.window?.orderFrontRegardless()
            let labels = view.elements(where: { $0.kind == .text }, limit: 41)
            XCTAssertEqual(labels.count, 40)
            let old = labels.map { $0.style.text }
            view.runtime.set("n", .int(10))
            view.updateNow()
            XCTAssertNotEqual(view.elements(where: { $0.kind == .text }, limit: 41).map(\.style.text), old)
            RunLoop.main.run(until: Date().addingTimeInterval(0.6))
            XCTAssertEqual(view.elements(where: { $0.kind == .text }, limit: 41).count, 40)
            weakView = view
            windows.forEach { $0.contentView = nil; $0.close() }
            windows = []
        }
        drain { weakView == nil }
        XCTAssertNil(weakView, "LoomView leaked after counter animations")
    }

    func testWordsBesideACounterKeepTheirPlaceInRightToLeftText() throws {
        for (text, count) in [("5 הודעות", "5"), ("הודעות: 57", "57"), ("Alice ועוד 5 אחרים", "5")] {
            func picture(_ counter: String) throws -> Data {
                let view = try makeView("VStack(alignment: .leading) { Text(\"\(text)\").font(size: 20).monospaced(\"digits\")\(counter) }")
                CATransaction.flush()
                let scale = view.renderer.scale
                let bitmap = try XCTUnwrap(LoomBitmap(width: Int(300 * scale), height: Int(200 * scale), space: CGColorSpaceCreateDeviceRGB()))
                bitmap.context.scaleBy(x: scale, y: scale)
                view.layer?.render(in: bitmap.context)
                return try XCTUnwrap(bitmap.makeImage()?.dataProvider?.data as Data?)
            }
            let plain = try picture("")
            XCTAssertTrue(plain.contains { $0 < 128 })
            XCTAssertTrue(try picture(".counter(count: \"\(count)\")") == plain, "\(text) looks the same with a counter")
        }
    }
}

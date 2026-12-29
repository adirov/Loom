import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class EmojiSource: LoomImageSource {
    var live = 0
    var names: [String] = []
    var sizes: [CGSize] = []
    var latestUpdate: ((CGImage?, Bool) -> Void)?
    func handles(_ name: String) -> Bool { name.hasPrefix("emoji:") }
    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        live += 1
        names.append(name)
        sizes.append(size)
        latestUpdate = update
        let ctx = CGContext(data: nil, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)!
        update(ctx.makeImage(), false)
        return LoomImageRequest(cancel: { [weak self] in self?.live -= 1 })
    }
}

private final class TestInlineMedia: LoomInlineMedia {
    let layer = CALayer()
    let id: String
    let tint: CGColor
    var playable: [Bool] = []
    weak var view: NSView?
    static var live = 0
    init(id: String, tint: CGColor) {
        self.id = id
        self.tint = tint
        TestInlineMedia.live += 1
    }
    deinit { TestInlineMedia.live -= 1 }
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
    func hosted(in view: NSView?) { self.view = view }
}

private final class MediaSource: LoomImageSource {
    var made: [TestInlineMedia] = []
    var names: [String] = []
    var asked: [String] = []
    func handles(_ name: String) -> Bool { name.hasPrefix("emoji:") }
    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        names.append(name)
        return nil
    }
    func inlineMedia(_ id: String, size: CGSize, tint: CGColor) -> LoomInlineMedia? {
        asked.append(id)
        guard id.hasPrefix("lottie:") else { return nil }
        let media = TestInlineMedia(id: id, tint: tint)
        made.append(media)
        return media
    }
}

final class InlineEmojiTests: XCTestCase {
    func render(_ source: String, images: LoomImageSource) throws -> (LoomView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 200), images: images, rendersInitially: false)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    private final class DeferredImages: LoomImageSource {
        var updates: [(CGImage?, Bool) -> Void] = []

        func handles(_ name: String) -> Bool { name.hasPrefix("emoji:") }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
            updates.append(update)
            return nil
        }
    }

    func testEmbeddedRangesMatchIndependentLookupsAcrossRunsAndLines() throws {
        let text = NSMutableAttributedString()
        var ranges: [NSRange] = []
        for (index, fragment) in ["ABC", "⭐", "⭐", "⭐", "בג", "e\u{301}", " 👩‍👩‍👧‍👧 ", "中文", "A long run", "⭐", "end"].enumerated() {
            let location = text.length
            let font = NSFont.systemFont(ofSize: index < 5 ? 14 : 16)
            text.append(NSAttributedString(string: fragment, attributes: [.font: font]))
            ranges.append(NSRange(location: location, length: text.length - location))
        }
        let split = ranges[6].location
        let typesetter = CTTypesetterCreateWithAttributedString(text)
        let lines = [
            CTTypesetterCreateLine(typesetter, CFRange(location: 0, length: split)),
            CTTypesetterCreateLine(typesetter, CFRange(location: split, length: text.length - split))
        ]
        let origins = [CGPoint(x: 1.5, y: 17), CGPoint(x: 8.5, y: 42)]
        func rects(_ items: [NSRange]) -> [CGRect?] {
            LoomEmbeddedText.rects(items, lines: lines, origins: origins)
        }
        let expected = ranges.map { rects([$0])[0] }
        XCTAssertEqual(expected.compactMap { $0 }.count, ranges.count)
        XCTAssertEqual(rects(ranges), expected)
        XCTAssertEqual(rects(Array(ranges.reversed())), Array(expected.reversed()))
        let acrossRuns = NSUnionRange(ranges[0], ranges[1])
        let acrossLines = NSUnionRange(ranges[5], ranges[6])
        let overlap = [ranges[1], acrossRuns, ranges[1], acrossLines, ranges[9], ranges[6]]
        let batch = rects(overlap)
        XCTAssertEqual(batch, overlap.map { rects([$0])[0] })
        XCTAssertNotNil(batch[1])
        XCTAssertNil(batch[3])
        XCTAssertEqual(batch[4], expected[9])
    }

    func testWholeLinesGiveTheRectsOfTheCheckedLookup() {
        let pieces = ["⭐", "🤡", "👩‍👩‍👧‍👧", "🇺🇦", "a", "fi", " ", "word", "12", "בג", "שלום", "مرحبا", "لا", "e\u{301}", "中", "(", "\u{200F}", "\u{200E}"]
        var state: UInt64 = 7
        func next(_ limit: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(limit))
        }
        let rounds = ProcessInfo.processInfo.environment["LOOM_RECT_ROUNDS"].flatMap(Int.init) ?? 300
        var compared = 0, found = 0
        for round in 0..<rounds {
            let paragraph = NSMutableParagraphStyle()
            paragraph.baseWritingDirection = [.leftToRight, .rightToLeft, .natural][round % 3]
            let text = NSMutableAttributedString()
            var ranges: [NSRange] = []
            for _ in 0..<(1 + next(14)) {
                let piece = pieces[next(pieces.count)], location = text.length
                text.append(NSAttributedString(string: piece, attributes: [
                    .font: NSFont.systemFont(ofSize: CGFloat(12 + next(3) * 2), weight: next(2) == 0 ? .regular : .bold),
                    .paragraphStyle: paragraph, .kern: CGFloat(next(3)) - 1
                ]))
                ranges.append(NSRange(location: location, length: text.length - location))
            }
            let typesetter = CTTypesetterCreateWithAttributedString(text)
            var lines: [CTLine] = [], origins: [CGPoint] = [], location = 0
            while location < text.length {
                let length = max(1, CTTypesetterSuggestLineBreak(typesetter, location, Double(30 + next(200))))
                lines.append(CTTypesetterCreateLine(typesetter, CFRange(location: location, length: length)))
                origins.append(CGPoint(x: CGFloat(next(8)) / 2, y: CGFloat(20 * lines.count)))
                location += length
            }
            let checked = LoomEmbeddedText.rects(ranges, lines: lines, origins: origins, truncated: true)
            let whole = LoomEmbeddedText.rects(ranges, lines: lines, origins: origins, truncated: false)
            for (index, rect) in checked.enumerated() {
                compared += 1
                if let rect {
                    found += 1
                    XCTAssertEqual(whole[index], rect, text.string)
                } else if whole[index] != nil {
                    let line = lines.first { NSLocationInRange(ranges[index].location, NSRange(location: CTLineGetStringRange($0).location, length: CTLineGetStringRange($0).length)) }
                    XCTAssertEqual(line.map { CTLineGetOffsetForStringIndex($0, ranges[index].location, nil) }, 0, text.string)
                }
            }
        }
        XCTAssertGreaterThan(found, compared * 3 / 4)
    }

    func testAnEmojiRightAfterALeadingRightToLeftWordIsShown() throws {
        for word in ["שלום", "مرحبا"] {
            let paragraph = NSMutableParagraphStyle()
            paragraph.baseWritingDirection = .leftToRight
            let text = NSAttributedString(string: word + "🤡 hello", attributes: [.font: NSFont.systemFont(ofSize: 14), .paragraphStyle: paragraph])
            let line = CTLineCreateWithAttributedString(text)
            let start = (word as NSString).length
            let rect = try XCTUnwrap(LoomEmbeddedText.rects([NSRange(location: start, length: 2)], lines: [line], origins: [.zero], truncated: false)[0], word)
            let width = CTLineGetTypographicBounds(CTLineCreateWithAttributedString(text.attributedSubstring(from: NSRange(location: 0, length: start))), nil, nil, nil)
            XCTAssertEqual(rect.minX, width, accuracy: 3)

            let (view, window) = try render("VStack { Text { Span(\"Hello there \(word)\"); Span(\"🤡\").emoji(\"5\"); Span(\" hello\") }.frame(width: 90) }", images: EmojiSource())
            defer { window.close() }
            let box = try XCTUnwrap(view.elements(where: { $0.kind == .text }).first.flatMap(view.textBox))
            XCTAssertFalse(box.truncated)
            XCTAssertEqual(CTLineGetStringRange(box.lines[1]).location, 12, "the second line starts with the word")
            XCTAssertEqual(box.emojiRects().map(\.id), ["5"])
        }
    }

    func testTruncatedLinesHideTheEmojiTheyCut() throws {
        let (view, window) = try render("VStack { Text { Span(\"One two three \"); Span(\"🤡\").emoji(\"5\"); Span(\" four five six seven \"); Span(\"👍\").emoji(\"6\") }.lineLimit(1).frame(width: 130) }", images: EmojiSource())
        defer { window.close() }
        let box = try XCTUnwrap(view.elements(where: { $0.kind == .text }).first.flatMap(view.textBox))
        XCTAssertTrue(box.truncated)
        XCTAssertEqual(box.emojiRects().map(\.id), ["5"])
    }

    func testAnEmojiNamingAThemeImageDrawsItInTheEmojiBox() throws {
        let source = EmojiSource()
        let ctx = CGContext(data: nil, width: 32, height: 32, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)!
        let lock = try XCTUnwrap(ctx.makeImage())
        var theme = LoomTheme.light
        theme.images = { $0 == "theme:lock:white" ? lock : nil }
        let doc = try Document(data: LoomCompiler.compile("""
        state label = []
        Text(spans: label).id("line").frame(width: 240, height: 32)
        """).encoded())
        let view = LoomView(document: doc, theme: theme, frame: NSRect(x: 0, y: 0, width: 260, height: 44), images: source, trust: .app, rendersInitially: false)
        view.runtime.set("label", .list([
            .record(["text": .string("\u{1F921}"), "emoji": .string("theme:lock:white")]),
            .record(["text": .string("\u{1F921}"), "emoji": .string("42")]),
            .record(["text": .string(" Transfer")])
        ]))
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayers(id: "line").first)
        let boxes = (layer.sublayers ?? []).filter { $0.contentsGravity == .resize }
        XCTAssertEqual(boxes.count, 2)
        XCTAssertTrue(boxes.contains { ($0.contents as CFTypeRef?) === lock })
        XCTAssertEqual(source.names, ["emoji:42"])
    }

    private func makeLabel(_ spans: Value, id: String = "label", height: Int = 28) throws -> (MediaSource, LoomView, TextLayer) {
        let source = MediaSource()
        let doc = try LoomCompiler.compile("""
        state label = []
        VStack { Text(spans: label).frame(width: 240, height: \(height)).id("\(id)") }
        """)
        let view = LoomView(document: doc, initialState: ["label": spans], frame: NSRect(x: 0, y: 0, width: 260, height: 44), images: source)
        view.updateNow()
        let layer = try XCTUnwrap(view.element(id: id)?.renderObject as? TextLayer)
        return (source, view, layer)
    }

    private func setLabel(_ spans: Value, in view: LoomView) {
        view.runtime.set("label", spans)
        view.updateNow()
    }

    private func twoEmoji(_ first: String, _ second: String, covered: Bool = true) -> Value {
        .list([
            .record(["text": .string("X"), "emoji": .string(first), "spoiler": .bool(covered)]),
            .record(["text": .string("Y"), "emoji": .string(second)])
        ])
    }

    private func threeEmoji(_ first: String, covered: Bool = true) -> Value {
        .list([
            .record(["text": .string("X"), "emoji": .string(first), "spoiler": .bool(covered)]),
            .record(["text": .string("Y"), "emoji": .string("lottie:2"), "spoiler": .bool(covered)]),
            .record(["text": .string("Z"), "emoji": .string("3")])
        ])
    }

    func testOnlyVisibleRevealedEmojiPlay() throws {
        let (source, view, layer) = try makeLabel(twoEmoji("lottie:1", "lottie:2"), id: "line", height: 32)
        XCTAssertEqual(source.made.count, 2)
        let covered = try XCTUnwrap(source.made.first)
        let visible = try XCTUnwrap(source.made.last)
        view.renderer.updateInlinePlayback(visible: view.bounds)
        XCTAssertEqual(covered.playable, [])
        XCTAssertEqual(visible.playable, [true])
        var checks = 0
        view.renderer.onInlineMedia = { checks += 1 }
        layer.reveal()
        XCTAssertEqual(checks, 1)
        XCTAssertEqual(covered.playable, [])
        view.renderer.updateInlinePlayback(visible: view.bounds.offsetBy(dx: 0, dy: 200))
        XCTAssertEqual(covered.playable, [])
        view.renderer.updateInlinePlayback(visible: view.bounds)
        XCTAssertEqual(covered.playable, [true])
        setLabel(twoEmoji("lottie:1", "lottie:2", covered: false), in: view)
        setLabel(twoEmoji("lottie:1", "lottie:2", covered: true), in: view)
        XCTAssertEqual(covered.playable, [true, false])
        view.renderer.updateInlinePlayback(visible: view.bounds)
        XCTAssertEqual(covered.playable, [true, false])
        checks = 0
        layer.revealForTextProjection()
        XCTAssertEqual(checks, 1)
        view.renderer.updateInlinePlayback(visible: view.bounds)
        XCTAssertEqual(covered.playable, [true, false, true])
        XCTAssertEqual(visible.playable, [true, false, true])
        XCTAssertEqual(source.made.count, 2)
    }

    func testEveryEmojiOfAWrappedTextFollowsItsOwnRect() throws {
        for transform in ["", ".rotation(30)", ".scale(0.5)"] {
            let source = MediaSource()
            let doc = try LoomCompiler.compile("""
            state label = []
            VStack { Text(spans: label).id("line").frame(width: 120)\(transform) }
            """)
            func spans(_ count: Int) -> Value {
                .list((0..<count).flatMap { i -> [Value] in
                    [.record(["text": .string("word ")]), .record(["text": .string("X"), "emoji": .string("lottie:\(i)")])]
                })
            }
            let view = LoomView(document: doc, initialState: ["label": spans(12)], frame: NSRect(x: 0, y: 0, width: 260, height: 400), images: source)
            view.updateNow()
            let root = view.renderer.root
            for count in [12, 24, 6] {
                view.runtime.set("label", spans(count))
                view.updateNow()
                view.rustPage?.flushPendingSync()
                let layer = try XCTUnwrap(view.renderer.inlineMediaLayers.allObjects.first?.parent)
                let shown = source.made.filter { $0.layer.superlayer === layer }
                XCTAssertEqual(shown.count, count)
                XCTAssertGreaterThan(Set(shown.map { $0.layer.frame.minY }).count, 1)
                var mixed = 0
                for y in stride(from: -60.0, through: 420, by: 7) {
                    let visible = CGRect(x: 0, y: y, width: 260, height: 40)
                    view.renderer.updateInlinePlayback(visible: visible)
                    let expected = shown.map { layer.convert($0.layer.frame, to: root).intersects(visible) }
                    XCTAssertEqual(shown.map { $0.playable.last ?? false }, expected, "\(transform) \(count) \(y)")
                    if Set(expected).count > 1 { mixed += 1 }
                }
                XCTAssertGreaterThan(mixed, 0)
                view.renderer.updateInlinePlayback(visible: view.bounds.insetBy(dx: -500, dy: -500))
                XCTAssertTrue(shown.allSatisfy { $0.playable.last == true })
                view.renderer.updateInlinePlayback(visible: nil)
                XCTAssertTrue(shown.allSatisfy { $0.playable.last == false })
                XCTAssertTrue(shown.allSatisfy { zip($0.playable, $0.playable.dropFirst()).allSatisfy { $0 != $1 } })
            }
        }
    }

    func testCoveredEmojiFadeWithTheTextAndStopWhenReplaced() throws {
        let (source, view, layer) = try makeLabel(threeEmoji("1"))
        let slots = try XCTUnwrap(layer.sublayers?.filter { !($0 is CAEmitterLayer) })
        XCTAssertEqual(slots.map(\.opacity), [0, 0, 1])
        func opacityAnimation(_ slot: CALayer) -> CABasicAnimation? {
            slot.animationKeys()?.compactMap { slot.animation(forKey: $0) as? CABasicAnimation }.first { $0.keyPath == "opacity" }
        }
        layer.reveal()
        XCTAssertEqual(slots.map(\.opacity), [1, 1, 1])
        for slot in slots.prefix(2) {
            let fade = try XCTUnwrap(opacityAnimation(slot))
            XCTAssertEqual(fade.fromValue as? Float, 0)
            XCTAssertEqual(fade.toValue as? Float, 1)
            XCTAssertEqual(fade.duration, SpoilerDust.revealDuration)
            XCTAssertTrue(fade.isRemovedOnCompletion)
        }
        XCTAssertNil(opacityAnimation(slots[2]))
        layer.refresh()
        XCTAssertNotNil(opacityAnimation(slots[0]))
        setLabel(threeEmoji("4"), in: view)
        XCTAssertEqual(slots.map(\.opacity), [0, 0, 1])
        XCTAssertTrue(slots.allSatisfy { opacityAnimation($0) == nil })
        XCTAssertEqual(source.names, ["emoji:1", "emoji:3", "emoji:4"])
        XCTAssertEqual(source.made.count, 1)
    }

    func testReplacingOnlyTheCoveredEmojiEndsThePreviousReveal() throws {
        let (source, view, layer) = try makeLabel(twoEmoji("lottie:1", "2"))
        layer.revealForTextProjection()
        setLabel(twoEmoji("lottie:1", "3"), in: view)
        XCTAssertTrue(layer.revealed)
        XCTAssertEqual(source.made.first?.layer.opacity, 1)
        setLabel(twoEmoji("lottie:4", "3"), in: view)
        XCTAssertFalse(layer.revealed)
        XCTAssertEqual(source.made.last?.layer.opacity, 0)
        XCTAssertEqual(layer.sublayers?.filter { $0 is CAEmitterLayer }.count, 1)
        layer.reveal()
        let fading = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        setLabel(twoEmoji("lottie:5", "3"), in: view)
        XCTAssertNil(fading.superlayer)
        XCTAssertFalse(layer.revealed)
        XCTAssertEqual(source.made.last?.layer.opacity, 0)
        XCTAssertEqual(layer.sublayers?.filter { $0 is CAEmitterLayer }.count, 1)
    }

    func testEqualTintAndNewAlignmentKeepTheInlinePlayer() throws {
        let source = MediaSource()
        let doc = try LoomCompiler.compile("""
        state wide = false
        VStack { Text { Span("A "); Span("⭐").emoji("lottie:star") }.textAlign(.center).frame(width: wide ? 220 : 160, height: 32) }
        """)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 280, height: 60), images: source)
        view.updateNow()
        let layer = try XCTUnwrap(text(view)?.renderObject as? TextLayer)
        let player = try XCTUnwrap(source.made.first)
        let initial = player.layer.frame
        view.runtime.set("wide", .bool(true))
        view.updateNow()
        XCTAssertEqual(player.layer.frame.minX - initial.minX, 30, accuracy: 0.01)
        XCTAssertTrue(player.layer.superlayer === layer)
        let box = try XCTUnwrap(layer.box)
        let oldTint = box.hostInlineMediaTint
        defer { box.hostInlineMediaTint = oldTint }
        func tint(_ red: CGFloat) -> CGColor {
            CGColor(srgbRed: red, green: 0.5, blue: 0.2, alpha: 0.9)
        }
        box.hostInlineMediaTint = tint(0.4)
        layer.refresh()
        let tinted = try XCTUnwrap(source.made.last)
        XCTAssertEqual(source.made.count, 2)
        box.hostInlineMediaTint = tint(0.4)
        layer.refresh()
        XCTAssertEqual(source.made.count, 2)
        XCTAssertTrue(tinted.layer.superlayer === layer)
        box.hostInlineMediaTint = tint(0.401)
        layer.refresh()
        XCTAssertEqual(source.made.count, 3)
        XCTAssertNil(tinted.layer.superlayer)
        XCTAssertEqual(source.made.last?.tint, tint(0.401))
    }

    func testSpoilerHidesOnlyCoveredInlineImagesAndMediaUntilReveal() throws {
        let (source, view, layer) = try makeLabel(threeEmoji("1", covered: false), id: "line")
        let slots = try XCTUnwrap(layer.sublayers)
        XCTAssertEqual(slots.count, 3)
        XCTAssertEqual(source.names, ["emoji:1", "emoji:3"])
        XCTAssertEqual(source.made.count, 1)
        XCTAssertTrue(slots[1] === source.made.first?.layer)
        setLabel(threeEmoji("1", covered: true), in: view)
        XCTAssertEqual(slots.map(\.opacity), [0, 0, 1])
        XCTAssertTrue(layer.sublayers?.contains { $0 is CAEmitterLayer } == true)
        layer.revealForTextProjection()
        XCTAssertEqual(slots.map(\.opacity), [1, 1, 1])
        setLabel(threeEmoji("1", covered: false), in: view)
        setLabel(threeEmoji("1", covered: true), in: view)
        XCTAssertEqual(slots.map(\.opacity), [0, 0, 1])
        setLabel(threeEmoji("1", covered: false), in: view)
        XCTAssertEqual(slots.map(\.opacity), [1, 1, 1])
        XCTAssertEqual(source.names.count, 2)
        XCTAssertEqual(source.made.count, 1)
    }

    func testCollapsingTextRetiresItsEmojiAndSpoilerUntilItExpands() throws {
        let source = EmojiSource()
        let doc = try LoomCompiler.compile("""
        state h = 30
        VStack { Text { Span("Code ").spoiler(); Span("⭐").emoji("1") }.frame(width: 140, height: h) }
        """)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 200, height: 100), images: source)
        view.updateNow()
        let layer = try XCTUnwrap(text(view)?.renderObject as? TextLayer)
        let emoji = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil })
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        XCTAssertEqual(source.live, 1)
        view.runtime.set("h", .int(0))
        view.updateNow()
        XCTAssertEqual(layer.bounds.height, 0)
        XCTAssertNil(emoji.superlayer)
        XCTAssertNil(dust.superlayer)
        XCTAssertEqual(source.live, 0)
        view.runtime.set("h", .int(30))
        view.updateNow()
        XCTAssertTrue(text(view)?.renderObject === layer)
        XCTAssertEqual(source.live, 1)
        XCTAssertEqual(layer.sublayers?.filter { $0 is CAEmitterLayer }.count, 1)
        layer.reveal()
        let overlay = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil && $0.animation(forKey: "opacity") != nil })
        view.runtime.set("h", .int(0))
        view.updateNow()
        XCTAssertNil(overlay.superlayer)
        view.runtime.set("h", .int(30))
        view.updateNow()
        XCTAssertTrue(layer.revealed)
        XCTAssertFalse(layer.sublayers?.contains { $0 is CAEmitterLayer } == true)
        XCTAssertEqual(source.live, 1)
    }

    func testEmojiKeepsItsImageUntilTheNewSizeArrives() throws {
        let source = DeferredImages()
        let view = try rendered("""
        state size = 13
        VStack { Text { Span("Status "); Span("⭐").emoji("1") }.font(size: size) }
        """, width: 200, height: 60, images: source)
        let layer = try XCTUnwrap(text(view)?.renderObject as? TextLayer)
        let old = FakeImageSource.image("old size")
        try XCTUnwrap(source.updates.first)(old, false)
        let slot = try XCTUnwrap(layer.sublayers?.first { $0.contents as AnyObject? === old })
        let size = slot.bounds.size
        view.runtime.set("size", .int(24))
        view.updateNow()
        XCTAssertNotEqual(slot.bounds.size, size)
        XCTAssertEqual(source.updates.count, 2)
        XCTAssertTrue(slot.contents as AnyObject? === old)
        let replacement = FakeImageSource.image("new size")
        try XCTUnwrap(source.updates.last)(replacement, false)
        XCTAssertTrue(slot.contents as AnyObject? === replacement)
    }

    func testEmojiSpanCompilesAndParses() throws {
        let doc = try LoomCompiler.compile("Text { Span(\"a \"); Span(\"👍\").emoji(\"42\") }")
        let spans = doc.nodes.lazy.compactMap { $0.props.first { $0.key == .spans }?.value }.first
        guard case let .constant(list)? = spans else { return XCTFail("spans fold") }
        XCTAssertTrue(LoomSpans.hasEmoji(list))
        let rich = LoomSpans.parse(list)
        XCTAssertEqual(rich.emojis.map { $0.id }, ["42"])
        XCTAssertEqual(rich.emojis.first?.range, NSRange(location: 2, length: 2))
        XCTAssertThrowsError(try LoomCompiler.compile("Text { Span(\"👍\").emoji() }"))
    }

    func testEmojiLayersFollowEmbeddedItemGeometryAndEndWithTheView() throws {
        let source = EmojiSource()
        weak var weakView: LoomView?
        try autoreleasepool {
            let (view, window) = try render("state s = 1\nVStack { Text { Span(\"Great \"); Span(\"👍\").emoji(\"1\"); Span(\" and \"); Span(\"🎉\").emoji(\"\\(s)\") }.padding(leading: 10).id(\"line\") }", images: source)
            let e = try XCTUnwrap(text(view))
            XCTAssertFalse(Flattener.isFlattenable(e))
            let box = try XCTUnwrap(view.textBox(e))
            let rects = box.emojiRects()
            XCTAssertEqual(rects.count, 2)
            for r in rects {
                XCTAssertEqual(Int(r.rect.width - 4) % 2, 0, "embedded width is even")
                XCTAssertEqual(r.rect.minX, floor(r.rect.minX))
            }
            let layer = try XCTUnwrap(view.attachmentLayers(id: "line").first)
            let images = (layer.sublayers ?? []).filter { $0.contents != nil }
            XCTAssertEqual(images.count, 2)
            XCTAssertEqual(layer.convert(try XCTUnwrap(images.first).frame, to: view.layer).minX - view.rect(of: e).minX, rects[0].rect.minX + 10, accuracy: 0.001)
            XCTAssertEqual(source.names, ["emoji:1", "emoji:1"])
            XCTAssertEqual(source.sizes.first, rects[0].rect.size)
            XCTAssertEqual(source.live, 2)
            view.runtime.set("s", .int(7))
            view.updateNow()
            XCTAssertEqual(source.names.last, "emoji:7")
            XCTAssertEqual(source.live, 2, "the replaced request is cancelled")
            weakView = view
            window.contentView = nil
            window.close()
        }
        let end = Date().addingTimeInterval(0.5)
        while Date() < end, weakView != nil || source.live > 0 { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertNil(weakView)
        XCTAssertEqual(source.live, 0, "every emoji request ends with its view")
    }

    func testCancelledImageCannotRepaintAReusedEmojiSlot() throws {
        let source = EmojiSource()
        let (view, window) = try render(#"""
        state id = 1
        VStack { Text { Span("Icon "); Span("!").emoji("\(id)") } }
        """#, images: source)
        defer { window.close() }
        let layer = try XCTUnwrap(text(view)?.renderObject as? TextLayer)
        let slot = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil })
        let stale = try XCTUnwrap(source.latestUpdate)
        let old = FakeImageSource.image("old")
        view.runtime.set("id", .int(2))
        view.updateNow()
        let second = try XCTUnwrap(slot.contents)
        stale(old, false)
        XCTAssertTrue(slot.contents as AnyObject? === second as AnyObject)

        let queued = try XCTUnwrap(source.latestUpdate)
        LoomFrameCommit.beginFrames()
        defer { LoomFrameCommit.endFrames() }
        queued(old, false)
        for id in [1, 2] {
            view.runtime.set("id", .int(id))
            view.updateNow()
        }
        let replacement = try XCTUnwrap(slot.contents)
        LoomFrameCommit.frame {}
        XCTAssertTrue(slot.contents as AnyObject? === replacement as AnyObject)
        let current = FakeImageSource.image("current")
        source.latestUpdate?(current, false)
        LoomFrameCommit.frame {}
        XCTAssertTrue(slot.contents as AnyObject? === current)
        queued(old, false)
        LoomFrameCommit.frame {}
        XCTAssertTrue(slot.contents as AnyObject? === current)
    }

    func testImageSpanKernsThePlaceholderAndDrawsTheImageInTheTextBitmap() throws {
        let ctx = CGContext(data: nil, width: 22, height: 26, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: 8, height: 26))
        ctx.fill(CGRect(x: 0, y: 18, width: 22, height: 8))
        ctx.fill(CGRect(x: 0, y: 10, width: 15, height: 4))
        let icon = ctx.makeImage()!
        var theme = LoomTheme.light
        theme.images = { $0 == "icon.x" ? icon : nil }
        let doc = try Document(data: LoomCompiler.compile("VStack { Text { Span(\"Click \"); Span(\"#\").image(\"icon.x\"); Span(\" here\") }; Text(\"Click # here\") }").encoded())
        XCTAssertThrowsError(try LoomCompiler.compile("Text { Span(\"#\").image() }"))
        let view = LoomView(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        view.updateNow()
        let texts = view.elements(where: { $0.kind == .text })
        XCTAssertEqual(texts.count, 2)
        XCTAssertTrue(Flattener.isFlattenable(texts[0]) == Flattener.isFlattenable(texts[1]), "an image span keeps the text flattenable")
        let box = try XCTUnwrap(view.textBox(texts[0])), plain = try XCTUnwrap(view.textBox(texts[1]))
        let placeholder = CGFloat(CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: "#", attributes: [.font: LoomTheme.light.font(texts[1].effectiveFont)])), nil, nil, nil))
        XCTAssertEqual(box.size.width, ceil(CGFloat(CTLineGetTypographicBounds(plain.lines[0], nil, nil, nil)) + 11 - placeholder), accuracy: 1)
        let rect = try XCTUnwrap(box.embeddedRects([NSRange(location: 6, length: 1)]).first ?? nil)
        let image = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: box.size, scale: 2, inset: Insets(), align: .start, space: LoomRasterSpace.sRGB))
        let data = try XCTUnwrap(image.dataProvider?.data as Data?)
        let o = TextLayer.outset
        func pixel(_ x: CGFloat, _ y: CGFloat) -> (UInt8, UInt8) {
            let px = Int((x + o.width) * 2), py = Int((y + o.height) * 2)
            let i = py * image.bytesPerRow + px * 4
            return (data[i + 2], data[i + 1])
        }
        let top = pixel(rect.midX + 3, rect.midY - 3)
        let bottom = pixel(rect.midX + 3, rect.midY + 4)
        XCTAssertEqual(top.0, 255, "the F's top arm is above the baseline")
        XCTAssertEqual(top.1, 0)
        XCTAssertEqual(bottom.0, 0, "the F has no bottom arm")
    }

    func testInlineMediaReplacesTheImageSlotAndNumericIdsStayImages() throws {
        let source = MediaSource()
        weak var weakView: LoomView?
        try autoreleasepool {
            let (view, window) = try render("state c = \"text\"\nVStack { Text { Span(\"What \"); Span(\"🤡\").emoji(\"lottie:ton_logo\"); Span(\" and \"); Span(\"👍\").emoji(\"5\") }.color(c).padding(leading: 10).id(\"emojiLine\") }", images: source)
            let e = try XCTUnwrap(view.element(id: "emojiLine"))
            let box = try XCTUnwrap(view.textBox(e))
            let rects = box.emojiRects()
            XCTAssertEqual(rects.count, 2)
            let layer = try XCTUnwrap(view.attachmentLayers(id: "emojiLine").first)
            XCTAssertEqual(source.made.count, 1)
            let media = try XCTUnwrap(source.made.first)
            XCTAssertEqual(media.id, "lottie:ton_logo")
            XCTAssertTrue(media.layer.superlayer === layer)
            XCTAssertTrue(media.view === view)
            XCTAssertEqual(layer.convert(media.layer.frame, to: view.layer).minX - view.rect(of: e).minX, rects[0].rect.minX + 10, accuracy: 0.001)
            XCTAssertEqual(media.layer.frame.size, rects[0].rect.size)
            XCTAssertEqual(source.names, ["emoji:5"], "only the numeric id goes to the image loader")
            XCTAssertTrue(view.renderer.inlineMediaLayers.allObjects.contains { $0.parent === layer && $0.hasMedia })
            XCTAssertEqual(media.playable, [], "a window that is not key never starts playback")
            view.renderer.updateInlinePlayback(visible: view.bounds)
            XCTAssertEqual(media.playable, [true])
            view.renderer.updateInlinePlayback(visible: view.bounds)
            XCTAssertEqual(media.playable, [true], "unchanged playback is not re-applied")
            view.renderer.updateInlinePlayback(visible: CGRect(x: 0, y: 150, width: 400, height: 50))
            XCTAssertEqual(media.playable, [true, false], "a slot outside the visible rect pauses")
            view.renderer.updateInlinePlayback(visible: view.bounds)
            view.runtime.set("c", .string("accent"))
            view.updateNow()
            XCTAssertEqual(source.made.count, 2, "a new tint makes a new media")
            XCTAssertEqual(media.playable, [true, false, true, false], "the replaced media is paused")
            XCTAssertNil(media.layer.superlayer)
            XCTAssertNil(media.view)
            view.setDeveloperRasterScale(2.5)
            view.rustPage?.flushPendingSync()
            XCTAssertEqual(source.made.count, 2)
            XCTAssertEqual(source.made.last?.layer.contentsScale, 2.5)
            weakView = view
            window.contentView = nil
            window.close()
        }
        let end = Date().addingTimeInterval(0.5)
        while Date() < end, weakView != nil || TestInlineMedia.live > 0 { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
        source.made.removeAll()
        XCTAssertNil(weakView)
        XCTAssertEqual(TestInlineMedia.live, 0, "inline media ends with its view")
    }

    func testNewPlayersKeepTheOrderPlaceAndSpoilerOfTheirSlots() throws {
        func span(_ id: String, spoiler: Bool = false) -> Value {
            .record(["text": .string("X"), "emoji": .string(id), "spoiler": .bool(spoiler)])
        }
        let first = [span("1"), span("lottie:2", spoiler: true), span("lottie:3")]
        let (source, view, layer) = try makeLabel(.list(first))
        func slots() -> [CALayer] { layer.sublayers?.filter { !($0 is CAEmitterLayer) } ?? [] }
        func assertPlaced(_ slots: [CALayer]) throws {
            let box = try XCTUnwrap(layer.box)
            let origin = TextLayer.origin(box, bounds: layer.bounds, inset: layer.inset, align: layer.align)
            XCTAssertEqual(slots.map(\.frame), box.emojiRects().map { $0.rect.offsetBy(dx: origin.x, dy: origin.y) })
            XCTAssertTrue(slots.allSatisfy { $0.contentsScale == layer.contentsScale })
        }
        let shown = slots()
        XCTAssertEqual(source.asked, ["1", "lottie:2", "lottie:3"])
        XCTAssertEqual(source.names, ["emoji:1"])
        XCTAssertEqual(shown.count, 3)
        XCTAssertTrue(shown[1] === source.made[0].layer)
        XCTAssertTrue(shown[2] === source.made[1].layer)
        XCTAssertEqual(shown.map(\.opacity), [1, 0, 1])
        try assertPlaced(shown)

        setLabel(.list(first + [span("lottie:4"), span("5")]), in: view)
        let grown = slots()
        XCTAssertEqual(source.asked, ["1", "lottie:2", "lottie:3", "lottie:4", "5"])
        XCTAssertEqual(grown.count, 5)
        XCTAssertTrue(zip(shown, grown).allSatisfy { $0 === $1 })
        XCTAssertTrue(grown[3] === source.made[2].layer)
        XCTAssertTrue(source.made.allSatisfy { $0.view === view })
        try assertPlaced(grown)
    }

    func testPlaybackFollowsTheViewOnceItGetsItsFrame() throws {
        let source = MediaSource()
        let doc = try Document(data: LoomCompiler.compile("VStack { Text { Span(\"a \"); Span(\"🤡\").emoji(\"lottie:x\") } }").encoded())
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, images: source)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 200), style: [.titled])
        window.contentView = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        window.contentView?.addSubview(view)
        defer { window.contentView = nil; window.close() }
        view.updateNow()
        view.frame = NSRect(x: 0, y: 0, width: 400, height: 200)
        view.updateNow()
        XCTAssertTrue(view.inlinePlaybackScheduled, "an update with inline media schedules a playback check")
        let deadline = Date().addingTimeInterval(5)
        while view.inlinePlaybackScheduled && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        XCTAssertFalse(view.inlinePlaybackScheduled)
    }

    func testHostedInlineMediaTintDoesNotChangeTextAndUpdatesAfterRegistration() throws {
        let source = MediaSource()
        let registry = LoomHostText(limit: 1, keepsTextForRegistration: true)
        let id = "host tint"
        let text = NSAttributedString(string: "A X", attributes: [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.systemPurple])
        let measured = try XCTUnwrap(TextSystem.shapeAttributedText(text, maxWidth: 120, alignment: .leading, lineLimit: 1))
        let marker = (range: NSRange(location: 2, length: 1), id: "lottie:x", rect: CGRect(x: 12, y: 1, width: 12, height: 12))
        let explicit = NSColor.systemGreen.cgColor
        let theme = LoomTheme.light
        let document = try LoomCompiler.compile("""
        state label = [["text": ""]]
        ZStack { Text(spans: label).color("accent").frame(width: 120).id("hosted") }
        """)

        func register(_ tint: CGColor?) throws -> Value {
            let layout = try XCTUnwrap(LoomHostTextLayout(lines: measured.lines, origins: measured.origins, size: measured.size,
                lineHeight: measured.lineHeight, string: text, paletteIdentity: 0, supported: true, emojis: [marker], inlineMediaTint: tint))
            let generation = registry.register(id, layout.withFixedColors())
            return .list([.record(["text": .string(text.string), "host": .string(id), "gen": .int(Int(generation))])])
        }

        let view = LoomView(document: document, theme: theme, initialState: ["label": try register(explicit)],
                            frame: CGRect(x: 0, y: 0, width: 150, height: 40), images: source, trust: .app, hostTextRegistry: registry)
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "hosted"))
        let explicitBox = try XCTUnwrap(view.textBox(element))
        XCTAssertEqual(explicitBox.hostInlineMediaTint, explicit)
        XCTAssertEqual(source.made.last?.tint, explicit)

        view.runtime.set("label", try register(nil))
        view.updateNow()
        let defaultBox = try XCTUnwrap(view.textBox(element))
        XCTAssertNil(defaultBox.hostInlineMediaTint)
        XCTAssertEqual(source.made.map(\.tint), [explicit, try XCTUnwrap(theme.colors["accent"])])
        XCTAssertEqual(defaultBox.origins, explicitBox.origins)
        XCTAssertEqual(defaultBox.size, explicitBox.size)
        XCTAssertTrue(defaultBox.lines.first === explicitBox.lines.first)
    }

    func testTextWithoutInlineMediaRegistersNothing() throws {
        let source = MediaSource()
        let (view, window) = try render("VStack { Text { Span(\"Great \"); Span(\"👍\").emoji(\"1\") } }", images: source)
        defer { window.contentView = nil; window.close() }
        XCTAssertEqual(view.renderer.inlineMediaLayers.count, 0)
        XCTAssertEqual(source.made.count, 0)
    }
}

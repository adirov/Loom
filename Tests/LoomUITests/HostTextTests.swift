import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HostTextTests: HostTextTestCase {
    func testPreparedParagraphKeepsLegacyLineSpacingAndAlignment() {
        let finished = expectation(description: "Prepare wrapped labels off main")
        DispatchQueue.global().async {
            defer { finished.fulfill() }
            let font = NSFont.systemFont(ofSize: 13)
            let text = NSAttributedString(string: "Type any message to create a new thread.", attributes: [.font: font])
            guard let centered = TextSystem.prepareParagraph(text, maxWidth: 180, centered: true),
                  let leading = TextSystem.prepareParagraph(text, maxWidth: 180, centered: false) else {
                return XCTFail("Expected prepared paragraph layouts")
            }
            let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
            let spacing = floor(lineHeight * 0.12)
            XCTAssertEqual(centered.lines.count, 2)
            XCTAssertEqual(centered.size.height, 2 * (lineHeight + spacing))
            XCTAssertEqual(centered.origins.map(\.y), [lineHeight - spacing * 2, lineHeight * 2 - spacing])
            XCTAssertGreaterThan(centered.origins[1].x, 0)
            XCTAssertEqual(leading.size, centered.size)
            XCTAssertEqual(leading.origins.map(\.x), [0, 0])
        }
        wait(for: [finished], timeout: 5)
    }

    func testAttributedMiddleTruncationAlignsOnlyRetainedRightToLeftRuns() async throws {
        try await MainActor.run {
            let font = try XCTUnwrap(NSFont(name: "HelveticaNeue", size: 12))
            let samples = [
                ("Quarterly Planning and Design Resources — شاشة", true),
                ("Quarterly Planning شاشة and Design Resources", false),
            ]
            let maxWidth: CGFloat = 115
            func hasRightToLeftRun(_ line: CTLine) -> Bool {
                (CTLineGetGlyphRuns(line) as! [CTRun]).contains { CTRunGetStatus($0).contains(.rightToLeft) }
            }
            for (title, retainsRightToLeftRun) in samples {
                let text = NSAttributedString(string: title, attributes: [.font: font, .foregroundColor: NSColor.white])
                let full = CTLineCreateWithAttributedString(text)
                XCTAssertTrue(hasRightToLeftRun(full), title)
                XCTAssertGreaterThan(CGFloat(CTLineGetTypographicBounds(full, nil, nil, nil)), maxWidth, title)

                let prepared = try XCTUnwrap(TextSystem.shapeAttributedText(text, maxWidth: maxWidth, alignment: .natural, lineLimit: 1, truncation: .middle))
                XCTAssertEqual(prepared.lines.count, 1, title)
                let line = try XCTUnwrap(prepared.lines.first)
                XCTAssertEqual(hasRightToLeftRun(line), retainsRightToLeftRun, title)
                let flush: Double = retainsRightToLeftRun ? 1 : 0
                let origin = try XCTUnwrap(prepared.origins.first)
                XCTAssertEqual(origin.x, CGFloat(CTLineGetPenOffsetForFlush(line, flush, Double(prepared.size.width))), title)
                XCTAssertLessThanOrEqual(prepared.size.width, maxWidth, title)
                let leadingRun = try XCTUnwrap((CTLineGetGlyphRuns(line) as! [CTRun]).first)
                let runFont = try XCTUnwrap((CTRunGetAttributes(leadingRun) as NSDictionary)[kCTFontAttributeName] as? NSFont)
                XCTAssertEqual(runFont.fontName, font.fontName, title)
            }
        }
    }

    func testAttributedTextLayoutHonorsFontAndCenteringOnMainActor() async throws {
        try await MainActor.run {
            let font = try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 13))
            let text = NSAttributedString(string: "Database upgrade\nPlease keep the app open", attributes: [.font: font])
            let layout = try XCTUnwrap(TextSystem.shapeAttributedText(text, maxWidth: 312, alignment: .center))
            let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
            let spacing = floor(lineHeight * 0.12)

            XCTAssertEqual(layout.lines.count, 2)
            XCTAssertEqual(layout.size.height, 2 * (lineHeight + spacing))
            XCTAssertEqual(layout.origins.map(\.y), [lineHeight - 2 * spacing, 2 * lineHeight - spacing])
            let firstOrigin = try XCTUnwrap(layout.origins.first)
            let lastOrigin = try XCTUnwrap(layout.origins.last)
            XCTAssertGreaterThan(firstOrigin.x, lastOrigin.x)
            let firstLine = try XCTUnwrap(layout.lines.first)
            let run = try XCTUnwrap((CTLineGetGlyphRuns(firstLine) as! [CTRun]).first)
            let runFont = try XCTUnwrap((CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as? NSFont)
            XCTAssertEqual(runFont.fontName, font.fontName)
        }
    }

    func testBoxResolutionRunsOutsideTheRegistryLockAndEvictionStillDropsTheBox() throws {
        let registry = LoomHostText(limit: 1)
        let cache = HostTextBoxCache()
        let first = try layout("First registered text")
        let generation = registry.register("scope/a", first)
        weak var weakBox: TextBox?
        autoreleasepool {
            let box = registry.cachedBox("scope/a", cache: cache) { layout, generation in
                XCTAssertEqual(registry.count, 1, "the registry answers while a box is being resolved")
                XCTAssertEqual(registry.entry("scope/a")?.generation, generation)
                let identity = HostTextIdentity(id: "scope/a", generation: generation, paletteIdentity: layout.paletteIdentity,
                                                filterID: nil, smooth: true, font: FontSpec())
                return cache.box(for: identity) {
                    var key = TextKey(text: "", font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false)
                    key.host = identity
                    return TextBox(key: key, width: layout.size.width, lines: layout.lines, origins: layout.origins, size: layout.size)
                }
            }
            XCTAssertEqual(box?.key.host?.generation, generation)
            XCTAssertEqual(registry.boxKeyCount(in: cache), 1)
            weakBox = box
        }
        XCTAssertNotNil(weakBox, "the cache retains the resolved box")
        registry.register("scope/b", try layout("Second registered text"))
        XCTAssertNil(registry.entry("scope/a"), "the limit evicts the older entry")
        XCTAssertNil(weakBox, "eviction drops the evicted entry's retained box")
    }

    func testConcurrentRegistrationAndResolutionStayConsistent() throws {
        let registry = LoomHostText(limit: 64)
        let cache = HostTextBoxCache()
        let layouts = try (0..<8).map { try layout("Concurrent \($0)") }
        DispatchQueue.concurrentPerform(iterations: 8) { worker in
            for round in 0..<200 {
                let id = "scope/\((worker * 7 + round) % 96)"
                if worker % 2 == 0 {
                    registry.register(id, layouts[round % layouts.count])
                    if round % 50 == 0 { _ = registry.admit([("batch\(worker)/\(round)", layouts[0])]) }
                    if round % 37 == 0 { registry.unregister(id) }
                } else {
                    _ = registry.cachedBox(id, cache: cache) { layout, generation in
                        let identity = HostTextIdentity(id: id, generation: generation, paletteIdentity: layout.paletteIdentity,
                                                        filterID: nil, smooth: true, font: FontSpec())
                        return cache.box(for: identity) {
                            var key = TextKey(text: "", font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false)
                            key.host = identity
                            return TextBox(key: key, width: layout.size.width, lines: layout.lines, origins: layout.origins, size: layout.size)
                        }
                    }
                }
            }
        }
        XCTAssertLessThanOrEqual(registry.count, 64)
        registry.removeAll()
        XCTAssertEqual(registry.count, 0)
        XCTAssertEqual(registry.cost, 0)
    }

    private func layout(_ text: String, width: CGFloat = 200, theme: LoomTheme = .light) throws -> LoomHostTextLayout {
        let font = NSFont.systemFont(ofSize: 13)
        let string = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor(srgbRed: 0.1, green: 0.2, blue: 0.3, alpha: 1)])
        let typesetter = CTTypesetterCreateWithAttributedString(string)
        let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
        let spacing = floor(lineHeight * 0.12)
        var lines: [CTLine] = []
        var origins: [CGPoint] = []
        var start = 0
        var height: CGFloat = 0
        var maxWidth: CGFloat = 0
        while start < string.length {
            let count = CTTypesetterSuggestLineBreak(typesetter, start, Double(width))
            let line = CTTypesetterCreateLineWithOffset(typesetter, CFRange(location: start, length: count), 100)
            let before = lines.isEmpty ? 0 : height + spacing
            origins.append(CGPoint(x: 0, y: floor(before + lineHeight - spacing * 2) + (lines.isEmpty ? 0 : spacing)))
            height = before + lineHeight
            maxWidth = max(maxWidth, ceil(CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line))))
            lines.append(line)
            start += count
        }
        return try XCTUnwrap(LoomHostTextLayout(
            lines: lines, origins: origins, size: CGSize(width: maxWidth, height: height), lineHeight: lineHeight,
            string: string, paletteIdentity: theme.identity, supported: true,
            links: [(NSRange(location: 0, length: 4), "https://example.com")],
            fills: [(CGRect(x: 0, y: origins[0].y + 1, width: 20, height: 0.5), CGColor(gray: 0, alpha: 1))]
        ))
    }

    private func record(_ id: String?, text: String, width: Int, generation: UInt64? = nil) -> Value {
        var span: LoomRecord = ["text": .string(text)]
        if let id { span["host"] = .string(id) }
        if let generation { span["gen"] = .int(Int(generation)) }
        return .record(["spans": .list([.record(span)]), "width": .int(width)])
    }

    private func view(_ id: String?, text: String, width: Int = 300, trust: LoomTrust = .app,
                      pool: LoomSharedTextBoxes? = .shared, otherTexts: String = "", theme: LoomTheme = .light,
                      modifiers: String = "", rootModifiers: String = "", generation: UInt64? = nil,
                      hostTextRegistry: LoomHostText? = nil, rasterizesText: Bool = false) throws -> LoomView {
        let source = """
        state message = ["spans": [["text": ""]], "width": 300]
        state paintColor = "#112233"
        ZStack {
            Text(spans: message.spans).font(size: 13).frame(width: message.width).id("t")\(modifiers)
            \(otherTexts)
        }\(rootModifiers)
        """
        let initialState = ["message": record(id, text: text, width: width, generation: generation)]
        let view = LoomView(document: try LoomCompiler.compile(source), theme: theme, initialState: initialState,
                            frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: trust, rendersInitially: false,
                            hostTextRegistry: hostTextRegistry)
        view.textSystem.sharedBoxes = pool
        view.prefersSharedTextRasters = rasterizesText
        view.updateNow()
        return view
    }

    private func push(_ view: LoomView, id: String, text: String, width: Int = 299, generation: UInt64? = nil) {
        set(view, "message", record(id, text: text, width: width, generation: generation))
    }

    private func drawnBox(_ view: LoomView, id: String = "t") throws -> TextBox {
        let element = try XCTUnwrap(view.element(id: id))
        let layer = try XCTUnwrap(element.renderObject as? TextLayer)
        let box = try XCTUnwrap(layer.box)
        XCTAssertTrue(box === element.textLayout as? TextBox)
        return box
    }

    func testHostLiveTextIsDrawnOffMainBeforeTheCommitAndMatchesTheLayerDraw() throws {
        let string = NSAttributedString(string: "Navigation title", attributes: [.font: NSFont.systemFont(ofSize: 14, weight: .semibold), .foregroundColor: NSColor.black])
        let layout = try XCTUnwrap(TextSystem.prepareParagraph(string, maxWidth: 280, centered: false))
        let registry = LoomHostText()
        let generation = registry.register("title", layout.withFixedColors())
        CATransaction.begin()
        defer { CATransaction.commit() }
        let loom = try view("title", text: "Navigation title", generation: generation, hostTextRegistry: registry)
        let layer = try XCTUnwrap(loom.element(id: "t")?.renderObject as? TextLayer)
        XCTAssertNotNil(layer.box?.key.host)
        let live = try XCTUnwrap(layer.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
        XCTAssertFalse(live.needsDisplay())
        let drawn = try XCTUnwrap(live.contents.map { $0 as! CGImage })
        let direct = try bitmap(width: drawn.width, height: drawn.height) { context in
            context.scaleBy(x: live.contentsScale, y: live.contentsScale)
            if live.contentsAreFlipped() {
                context.translateBy(x: 0, y: live.bounds.height)
                context.scaleBy(x: 1, y: -1)
            }
            live.draw(in: context)
        }
        XCTAssertEqual(try pixels(drawn), try pixels(direct))
        let version = live.version
        let renamed = try XCTUnwrap(TextSystem.prepareParagraph(NSAttributedString(string: "Renamed title", attributes: [.font: NSFont.systemFont(ofSize: 14, weight: .semibold), .foregroundColor: NSColor.black]), maxWidth: 280, centered: false))
        push(loom, id: "title", text: "Renamed title", generation: registry.register("title", renamed.withFixedColors()))
        XCTAssertEqual(live.version, version + 1)
        XCTAssertFalse(live.needsDisplay())
        XCTAssertFalse(try XCTUnwrap(live.contents.map { $0 as! CGImage }) === drawn)
    }

    func testTallHostTextPaintsAtRetinaScaleAndStillSelects() throws {
        let text = (1...190).map { "\($0). Caption line." }.joined(separator: "\n")
        let string = NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 18), .foregroundColor: NSColor.black])
        let layout = try XCTUnwrap(TextSystem.prepareParagraph(string, maxWidth: 300, centered: false))
        let registry = LoomHostText()
        let generation = registry.register("tall", layout.withFixedColors())
        let loom = try view("tall", text: text, modifiers: ".contentTransition(\"textMorph\")", generation: generation, hostTextRegistry: registry, rasterizesText: true)
        let element = try XCTUnwrap(loom.element(id: "t"))
        let layer = try XCTUnwrap(element.renderObject as? TextLayer)
        XCTAssertEqual(layer.contentsScale, 2)
        XCTAssertGreaterThan(layer.bounds.height * layer.contentsScale, CGFloat(LoomRuntimeLimits.bitmapSide))
        XCTAssertEqual(layer.box?.string as String?, text)

        func waitForRaster(_ ready: () -> Bool) {
            let deadline = Date().addingTimeInterval(3)
            while !ready(), Date() < deadline {
                RunLoop.current.run(until: Date().addingTimeInterval(0.01))
            }
        }

        waitForRaster { layer.hasGlyphs }
        XCTAssertTrue(layer.hasGlyphs)
        let strips = try XCTUnwrap(layer.sublayers).sorted { $0.frame.minY < $1.frame.minY }
        XCTAssertGreaterThan(strips.count, 1)
        XCTAssertEqual(strips.first?.frame.minY, -TextLayer.outset.height)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(strips.last?.frame.maxY), layer.bounds.height)
        for (first, next) in zip(strips, strips.dropFirst()) {
            XCTAssertEqual(first.frame.maxY, next.frame.minY)
        }

        let firstStrip = try XCTUnwrap(strips.first)
        layer.selection = (.init(location: 0, length: 12), NSColor.systemBlue.cgColor)
        waitForRaster { firstStrip.superlayer == nil }
        XCTAssertNil(firstStrip.superlayer)
        XCTAssertTrue(layer.hasGlyphs)
        XCTAssertEqual(layer.box?.string as String?, text)
    }

    func testAHostSpanTakesTheRegisteredLinesWithoutShaping() throws {
        let text = "Host laid out text that wraps onto more than one line at this width"
        let host = try layout(text)
        LoomHostText.shared.register("chat/m1.v1", host)
        let box = try XCTUnwrap(try view("chat/m1.v1", text: text).element(id: "t")?.textLayout as? TextBox)
        XCTAssertGreaterThan(host.lines.count, 1)
        XCTAssertEqual(box.lines.count, host.lines.count)
        for (a, b) in zip(box.lines, host.lines) { XCTAssertTrue(a === b, "the box draws the host's CTLines") }
        XCTAssertEqual(box.origins, host.origins)
        XCTAssertEqual(box.size, host.size)
        XCTAssertEqual(box.lineHeight, host.lineHeight)
        XCTAssertEqual(box.links.map(\.target), ["https://example.com"])
        XCTAssertEqual(box.fills.count, 1)
        XCTAssertEqual(box.string as String, text)
    }

    func testAnUnregisteredHostFallsBackToShapingTheSpanText() throws {
        let box = try XCTUnwrap(try view("chat/missing", text: "Plain fallback").element(id: "t")?.textLayout as? TextBox)
        XCTAssertEqual(box.lines.count, 1)
        XCTAssertTrue(box.fills.isEmpty)
        XCTAssertEqual(box.string as String, "Plain fallback")
    }

    func testViewsResolveTheSameIDInTheirOwnRegistriesOrTheDefault() throws {
        let id = "chat/scoped"
        let first = try layout("First registry text", width: 65)
        let second = try layout("Second registry text", width: 65)
        let shared = try layout("Shared registry text", width: 65)
        let firstRegistry = LoomHostText(limit: 1, costLimit: first.estimatedCost)
        let secondRegistry = LoomHostText(limit: 1, costLimit: second.estimatedCost)
        let firstGeneration = try XCTUnwrap(firstRegistry.admit([(id, first)])?.first)
        let secondGeneration = try XCTUnwrap(secondRegistry.admit([(id, second)])?.first)
        let sharedGeneration = LoomHostText.shared.register(id, shared)
        XCTAssertLessThan(firstGeneration, secondGeneration)
        XCTAssertLessThan(secondGeneration, sharedGeneration)

        let firstView = try view(id, text: "Fallback", generation: firstGeneration, hostTextRegistry: firstRegistry)
        let secondView = LoomView(document: firstView.runtime.document, context: LoomUIContext(theme: .light, localize: { $0 }),
                                  initialState: ["message": record(id, text: "Fallback", width: 300, generation: secondGeneration)],
                                  frame: firstView.frame, trust: .app, hostTextRegistry: secondRegistry)
        let defaultView = try view(id, text: "Fallback", generation: sharedGeneration)
        for (view, host, generation) in [(firstView, first, firstGeneration), (secondView, second, secondGeneration),
                                         (defaultView, shared, sharedGeneration)] {
            let box = try drawnBox(view)
            XCTAssertEqual(box.key.host?.generation, generation)
            XCTAssertEqual(box.lines.count, host.lines.count)
            for (actual, expected) in zip(box.lines, host.lines) { XCTAssertTrue(actual === expected) }
        }

        firstView.trust = .user
        let restricted = try drawnBox(firstView)
        XCTAssertNil(restricted.key.host)
        XCTAssertEqual(restricted.string as String, "Fallback")
        firstView.trust = .app
        XCTAssertTrue(try drawnBox(firstView).lines.first === first.lines.first)

        LoomHostText.shared.register(id, try layout("Shared dark text", theme: .dark))
        firstView.theme = .dark
        let recolored = try drawnBox(firstView)
        XCTAssertNil(recolored.key.host)
        XCTAssertEqual(recolored.string as String, "Fallback")
        XCTAssertEqual(recolored.paletteIdentity, LoomTheme.dark.identity)
        firstRegistry.unregister(id)
        let restoredGeneration = try XCTUnwrap(firstRegistry.admit([(id, first)])?.first)
        firstView.theme = .light
        push(firstView, id: id, text: "Fallback", width: 300, generation: restoredGeneration)
        XCTAssertTrue(try drawnBox(firstView).lines.first === first.lines.first)
        XCTAssertTrue(try drawnBox(secondView).lines.first === second.lines.first)
    }

    func testCustomRegistryMissSkipsSharedOnFreshDrawAndPaintRefresh() throws {
        let id = "chat/scoped-miss"
        let shared = try layout("Shared host text")
        LoomHostText.shared.register(id, shared)
        let defaultView = try view(id, text: "Fallback")
        XCTAssertTrue(try drawnBox(defaultView).lines.first === shared.lines.first)

        let host = try layout("Scoped host text takes several lines", width: 65)
        let registry = LoomHostText(limit: 1, costLimit: host.estimatedCost)
        let view = try view(id, text: "Fallback", modifiers: ".color(paintColor)", hostTextRegistry: registry)
        let element = try XCTUnwrap(view.element(id: "t"))
        func cachedBox() -> TextBox? {
            let key = TextSystem.key(text: "Fallback", like: element)
            return view.textSystem.cachedBox(key, width: 300)
        }
        let fresh = try drawnBox(view)
        XCTAssertNil(fresh.key.host)
        XCTAssertEqual(fresh.string as String, "Fallback")
        XCTAssertFalse(fresh.lines.first === shared.lines.first)
        XCTAssertTrue(cachedBox() === fresh)
        XCTAssertEqual(view.textSystem.hostBoxKeyCount, 0)

        let generation = try XCTUnwrap(registry.admit([(id, host)])?.first)
        push(view, id: id, text: "Fallback", width: 300, generation: generation)
        let installed = try drawnBox(view)
        XCTAssertTrue(installed.lines.first === host.lines.first)
        XCTAssertTrue(cachedBox() === installed)
        XCTAssertGreaterThan(view.textSystem.hostBoxKeyCount, 0)

        registry.unregister(id)
        set(view, "paintColor", .string("#334455"))
        XCTAssertTrue(try drawnBox(view) === installed)
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateNow()

        let refreshed = try drawnBox(view)
        XCTAssertNil(refreshed.key.host)
        XCTAssertEqual(refreshed.string as String, "Fallback")
        XCTAssertFalse(refreshed.lines.first === shared.lines.first)
        XCTAssertTrue(cachedBox() === refreshed)
        XCTAssertTrue(try drawnBox(defaultView).lines.first === shared.lines.first)
    }

    func testRegistryIsReleasedWithItsViewWhileAnotherViewKeepsItsEntries() throws {
        let id = "chat/scoped-lifetime"
        let survivor = try layout("Surviving text")
        let survivingRegistry = LoomHostText(limit: 1, costLimit: survivor.estimatedCost)
        let generation = try XCTUnwrap(survivingRegistry.admit([(id, survivor)])?.first)
        let survivingView = try view(id, text: "Fallback", generation: generation, hostTextRegistry: survivingRegistry)

        weak var weakView: LoomView?
        weak var weakRegistry: LoomHostText?
        var closingView: LoomView? = try autoreleasepool {
            let host = try layout("Closing text")
            let registry = LoomHostText(limit: 1, costLimit: host.estimatedCost)
            let generation = try XCTUnwrap(registry.admit([(id, host)])?.first)
            let view = try self.view(id, text: "Fallback", generation: generation, hostTextRegistry: registry)
            XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)
            weakView = view
            weakRegistry = registry
            return view
        }
        XCTAssertNotNil(closingView)
        XCTAssertNotNil(weakRegistry)
        autoreleasepool { closingView = nil }
        let deadline = Date().addingTimeInterval(1.5)
        while (weakView != nil || weakRegistry != nil) && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        XCTAssertNil(weakView)
        XCTAssertNil(weakRegistry)

        push(survivingView, id: id, text: "Fallback", generation: generation)
        XCTAssertTrue(try drawnBox(survivingView).lines.first === survivor.lines.first)
        XCTAssertEqual(survivingRegistry.entry(id)?.generation, generation)
        XCTAssertEqual(survivingRegistry.count, 1)
    }

    func testTenRetainedRegistriesKeepAllFourHundredRowBatchesEach() throws {
        let rowCount = 400
        let parts = ["body", "date", "edit"]
        let entryCount = rowCount * parts.count
        var chats: [(view: LoomView, registry: LoomHostText, host: LoomHostTextLayout)] = []

        for index in 0..<10 {
            let host = try layout("Chat \(index) sentinel")
            let registry = LoomHostText(limit: entryCount, costLimit: entryCount * host.estimatedCost)
            for row in 0..<rowCount {
                let entries = parts.map { ("chat/\(row)/\($0)", host) }
                let generations = try XCTUnwrap(registry.admit(entries), "chat \(index), row \(row)")
                XCTAssertEqual(generations.count, parts.count)
            }
            let view = try self.view("chat/0/body", text: "Fallback", hostTextRegistry: registry)
            XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)
            chats.append((view, registry, host))
        }

        for (view, registry, host) in chats {
            XCTAssertEqual(registry.count, entryCount)
            XCTAssertEqual(registry.cost, entryCount * host.estimatedCost)
            push(view, id: "chat/\(rowCount - 1)/body", text: "Fallback")
            XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)
            push(view, id: "chat/0/body", text: "Fallback")
            XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)
        }
    }

    func testPushingOnlyTheNewGenerationReplacesTheDrawnLines() throws {
        let first = try layout("First registered layout")
        let second = try layout("Second registered layout wraps onto more lines", width: 90)
        for flattened in [false, true] {
            let id = "chat/revision-\(flattened)"
            let generation = LoomHostText.shared.register(id, first)
            let view = try view(id, text: "Span fallback",
                                rootModifiers: flattened ? #".background(.accent).cornerRadius(10, curve: "drawn").id("flat")"# : "",
                                generation: generation)
            let element = try XCTUnwrap(view.element(id: "t"))
            func attachedBox() throws -> TextBox {
                if flattened {
                    XCTAssertTrue(view.element(id: "flat")?.renderObject is FlatLayer)
                    return try XCTUnwrap(element.textLayout as? TextBox)
                }
                return try drawnBox(view)
            }
            let original = try attachedBox()

            let replacementGeneration = LoomHostText.shared.register(id, second)
            XCTAssertFalse(view.hasPendingUpdate)
            XCTAssertTrue(try attachedBox() === original)
            push(view, id: id, text: "Span fallback", width: 300, generation: generation)
            XCTAssertTrue(try attachedBox() === original)
            push(view, id: id, text: "Span fallback", width: 300, generation: replacementGeneration)
            XCTAssertFalse(view.hasPendingUpdate, "A generation push completes in one update, flattened: \(flattened)")

            let replacement = try attachedBox()
            XCTAssertTrue(view.element(id: "t") === element)
            XCTAssertTrue(original.lines.first === first.lines.first)
            XCTAssertTrue(replacement.lines.first === second.lines.first)
            XCTAssertEqual(replacement.lines.count, second.lines.count)
            XCTAssertEqual(element.frame.height, second.size.height)
            XCTAssertFalse(original === replacement)
        }
    }

    func testPaintOnlyPushKeepsTheOldFrameUntilHostTextIsLaidOutAgain() throws {
        let registry = LoomHostText.shared
        let first = try layout("Initial text")
        let taller = try layout("Replacement text takes up several lines", width: 70)
        for flattened in [false, true] {
            let id = "chat/paint-\(flattened)"
            registry.register(id, first)
            let view = try view(id, text: "Span fallback", modifiers: ".color(paintColor)",
                                rootModifiers: flattened ? #".background(.accent).cornerRadius(10, curve: "drawn").id("flat")"# : "")
            let element = try XCTUnwrap(view.element(id: "t"))
            if flattened {
                XCTAssertTrue(view.element(id: "flat")?.renderObject is FlatLayer)
            } else {
                XCTAssertTrue(element.renderObject is TextLayer)
            }
            let original = try XCTUnwrap(element.textLayout as? TextBox)
            let originalFrame = element.frame
            XCTAssertGreaterThan(taller.size.height, originalFrame.height)

            registry.register(id, taller)
            set(view, "paintColor", .string("#334455"))
            XCTAssertTrue(element.textLayout === original)
            XCTAssertEqual(element.frame, originalFrame)
            XCTAssertTrue(view.hasPendingUpdate)

            view.updateNow()
            let replacement = try XCTUnwrap(element.textLayout as? TextBox)
            XCTAssertTrue(replacement.lines.first === taller.lines.first)
            XCTAssertEqual(element.frame.height, taller.size.height)
            let tallerFrame = element.frame

            registry.unregister(id)
            set(view, "paintColor", .string("#556677"))
            XCTAssertTrue(element.textLayout === replacement)
            XCTAssertEqual(element.frame, tallerFrame)
            XCTAssertTrue(view.hasPendingUpdate)

            view.updateNow()
            let fallback = try XCTUnwrap(element.textLayout as? TextBox)
            XCTAssertNil(fallback.key.host)
            XCTAssertEqual(fallback.string as String, "Span fallback")
            XCTAssertEqual(element.frame.height, fallback.size.height)
            XCTAssertLessThan(element.frame.height, tallerFrame.height)
        }
    }

    func testLateRegistrationReplacesLiveFallbackOnTheNextPush() throws {
        let id = "chat/late"
        let view = try view(id, text: "Span fallback")
        let element = try XCTUnwrap(view.element(id: "t"))
        let fallback = try drawnBox(view)
        XCTAssertEqual(fallback.string as String, "Span fallback")

        let host = try layout("Registered later")
        LoomHostText.shared.register(id, host)
        push(view, id: id, text: "Span fallback")

        XCTAssertTrue(view.element(id: "t") === element)
        XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)
    }

    func testUnregisterAndEvictionReplaceTheLiveHostWithFallback() throws {
        let registry = LoomHostText.shared
        let host = try layout("Registered text")
        for evict in [false, true] {
            let id = evict ? "chat/evict" : "chat/unregister"
            registry.register(id, host)
            let view = try view(id, text: "Span fallback")
            let element = try XCTUnwrap(view.element(id: "t"))
            XCTAssertTrue(try drawnBox(view).lines.first === host.lines.first)

            if evict {
                registry.register("chat/newest", host)
                registry.purge(keepingNewest: 1)
            } else {
                registry.unregister(id)
            }
            push(view, id: id, text: "Span fallback")

            let fallback = try drawnBox(view)
            XCTAssertTrue(view.element(id: "t") === element)
            XCTAssertEqual(fallback.string as String, "Span fallback")
            XCTAssertNil(fallback.key.host)
            XCTAssertTrue(fallback.fills.isEmpty)
        }
    }

    func testPaletteRecolorRejectsTheHostBoxAndShapesFallback() throws {
        let id = "chat/palette"
        let first = try layout("Light host")
        LoomHostText.shared.register(id, first)
        let view = try view(id, text: "Span fallback")
        let original = try drawnBox(view)
        XCTAssertTrue(original.lines.first === first.lines.first)

        view.theme = .dark

        let fallback = try drawnBox(view)
        XCTAssertEqual(view.themeStats.recolored, 1)
        XCTAssertGreaterThan(view.themeStats.reshaped, 0)
        XCTAssertFalse(fallback === original)
        XCTAssertEqual(original.paletteIdentity, LoomTheme.light.identity)
        XCTAssertEqual(fallback.string as String, "Span fallback")
        XCTAssertEqual(fallback.paletteIdentity, LoomTheme.dark.identity)

        let dark = try layout("Dark host", theme: .dark)
        LoomHostText.shared.register(id, dark)
        push(view, id: id, text: "Span fallback")
        XCTAssertTrue(try drawnBox(view).lines.first === dark.lines.first)
    }

    func testFixedColorHostLayoutSurvivesFirstAndLaterPaletteSelections() throws {
        let id = "profile/fixed-color"
        let registry = LoomHostText(limit: 2, keepsTextForRegistration: true)
        let stable = try layout("Pinned AppKit color").withFixedColors()
        let gen = registry.register(id, stable)
        let fallbackText = "Fixed colors fallback"
        let view = try view(id, text: fallbackText, pool: nil, theme: .dark, generation: gen, hostTextRegistry: registry)
        XCTAssertTrue(try drawnBox(view).lines.first === stable.lines.first)

        view.theme = .light
        XCTAssertTrue(try drawnBox(view).lines.first === stable.lines.first)
        XCTAssertEqual(try drawnBox(view).key.host?.generation, gen)

        var filtered = LoomTheme.dark
        filtered.hostTextContentFilter = .init(id: "fixed-color-filter", applyBGRA: { _, _, _, _ in })
        view.performPresentationUpdate { view.theme = filtered }
        XCTAssertTrue(try drawnBox(view).lines.first === stable.lines.first)
        XCTAssertEqual(try drawnBox(view).key.host?.filterID, "fixed-color-filter")

        let strict = stable.withPaletteIdentity(LoomTheme.light.identity)
        let rebound = registry.register(id, strict)
        push(view, id: id, text: fallbackText, generation: rebound)
        XCTAssertNil(try drawnBox(view).key.host)
        XCTAssertEqual(try drawnBox(view).string as String, fallbackText)

        let lightView = try self.view(id, text: fallbackText, pool: nil, theme: .light, generation: rebound, hostTextRegistry: registry)
        XCTAssertTrue(try drawnBox(lightView).lines.first === strict.lines.first)
        XCTAssertEqual(try drawnBox(lightView).key.host?.generation, rebound)
    }

    func testRegisteringTheNewPaletteBeforeTheThemeSwitchUpdatesHostedText() throws {
        let id = "chat/palette-switch"
        LoomHostText.shared.register(id, try layout("Light host"))
        let view = try view(id, text: "Span fallback")
        let dark = try layout("Dark host wraps onto several lines", width: 70, theme: .dark)
        LoomHostText.shared.register(id, dark)

        view.theme = .dark

        XCTAssertTrue(try drawnBox(view).lines.first === dark.lines.first)
        XCTAssertEqual(view.element(id: "t")?.frame.height, dark.size.height)
    }

    func testATextDrawnBetweenItsRegistrationAndTheThemeSwitchShowsTheRegisteredLayout() throws {
        for rebuilds in [false, true] {
            let id = "chat/drawn-before-switch-\(rebuilds)"
            LoomHostText.shared.register(id, try layout("Light host"))
            let view = try view(id, text: "Span fallback")
            let dark = try layout("Dark host wraps onto several lines", width: 70, theme: .dark)
            LoomHostText.shared.register(id, dark)
            push(view, id: id, text: "Span fallback", width: 299)
            XCTAssertEqual(try drawnBox(view).string as String, "Span fallback")

            var next = LoomTheme.dark
            if rebuilds {
                next.compactSegmentStyle = LoomCompactSegmentStyle(height: 30, fontSize: 13, minimumSlotWidth: 50, titleInset: 8, selectionInset: 2, springDuration: 0.25,
                                                                   track: .token("bg"), selection: .token("fill"), inactiveText: .token("text"))
            }
            LoomHostText.shared.register(id, dark.withPaletteIdentity(next.identity))
            push(view, id: id, text: "Span fallback", width: 298)
            view.theme = next

            XCTAssertTrue(try drawnBox(view).lines.first === dark.lines.first, "rebuilds: \(rebuilds)")
            XCTAssertEqual(view.element(id: "t")?.frame.height, dark.size.height, "rebuilds: \(rebuilds)")
        }
    }

    func testHostBoxIdentitySurvivesDifferentWidthsAndBypassesTheSharedPool() throws {
        let id = "chat/shared-pool"
        let host = try layout("Host text")
        LoomHostText.shared.register(id, host)
        let pool = LoomSharedTextBoxes(limit: 4)
        let view = try view(id, text: "Span fallback", pool: pool, otherTexts:
            #"Text(spans: message.spans).font(size: 13).frame(width: message.width - 32).id("t2")"#)
        let first = try drawnBox(view)
        let second = try drawnBox(view, id: "t2")

        XCTAssertEqual(view.element(id: "t")?.frame.width, 300)
        XCTAssertEqual(view.element(id: "t2")?.frame.width, 268)
        XCTAssertTrue(first === second)
        XCTAssertTrue(first.lines.first === host.lines.first)
        XCTAssertTrue(first.serves(ceil(host.size.width) - 0.5))
        XCTAssertFalse(first.serves(ceil(host.size.width) - 0.51))
        XCTAssertEqual(pool.count, 0)

        push(view, id: id, text: "Span fallback")
        XCTAssertTrue(try drawnBox(view) === first)
        push(view, id: id, text: "Span fallback", width: 33)
        XCTAssertLessThan(try XCTUnwrap(view.element(id: "t")).frame.width, host.size.width)
        XCTAssertTrue(try drawnBox(view) === first)
    }

    func testHostFallbackTracksRegistrationWithoutMarkingOrdinarySpanBoxes() throws {
        let pool = LoomSharedTextBoxes(limit: 4)
        let text = "Span fallback"
        let hostedSpan = try view("chat/missing", text: text, pool: pool, generation: 42)
        let ordinarySpan = try view(nil, text: text, pool: pool)
        let fallback = try drawnBox(hostedSpan)
        let ordinary = try drawnBox(ordinarySpan)
        let key = TextSystem.key(text: text, like: try XCTUnwrap(hostedSpan.element(id: "t")))

        XCTAssertEqual(fallback.key.spans, ordinary.key.spans)
        XCTAssertEqual(fallback.size, ordinary.size)
        XCTAssertTrue(fallback.checksHostRegistration)
        XCTAssertFalse(ordinary.checksHostRegistration)
        XCTAssertTrue(hostedSpan.textSystem.cachedBox(key, width: 300) === fallback)
        XCTAssertFalse(ordinary === fallback)
        XCTAssertEqual(pool.count, 2)
    }

    func testHostBoxIsReleasedAfterUnregisterOrScopeRemoval() throws {
        let registry = LoomHostText.shared
        let host = try layout("Registered text")
        for removeScope in [false, true] {
            let id = "chat/lifetime-\(removeScope)"
            registry.register(id, host)
            let view = try autoreleasepool {
                try self.view(id, text: "Span fallback", otherTexts:
                    #"Text(spans: message.spans).font(size: 13).frame(width: message.width - 32).id("t2")"#)
            }
            weak var weakBox: TextBox?
            try autoreleasepool {
                let box = try drawnBox(view)
                weakBox = box
                XCTAssertTrue(try drawnBox(view, id: "t2") === box)
                let size = host.size
                let inset = Insets()
                let rasterizer = TextRasterizer.shared
                let key = TextRasterizer.key(box, drawingColor, size, 1, inset, .start, drawingSpace)
                let image = try XCTUnwrap(TextRasterizer.raster(box, color: drawingColor, size: size, scale: 1, inset: inset, align: .start, space: drawingSpace))
                rasterizer.store(key, image, box: box)
                XCTAssertTrue(rasterizer.hit(key, box: box) === image)
            }

            if removeScope { registry.removeScope("chat") } else { registry.unregister(id) }
            XCTAssertNotNil(weakBox)
            try autoreleasepool {
                push(view, id: id, text: "Span fallback")
                XCTAssertNil(try drawnBox(view).key.host)
                XCTAssertNil(try drawnBox(view, id: "t2").key.host)
            }
            XCTAssertNil(weakBox)
        }
    }

    func testUnrealizedHostRowReusesItsBoxAndRaster() throws {
        let id = "chat/reuse"
        let text = NSMutableAttributedString(string: "Host text", attributes: [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.blue])
        text.addAttribute(.foregroundColor, value: NSColor.red, range: NSRange(location: 5, length: 4))
        let host = try XCTUnwrap(LoomHostTextLayout(lines: [CTLineCreateWithAttributedString(text)], origins: [CGPoint(x: 0, y: 13)],
                                                   size: CGSize(width: 90, height: 17), lineHeight: 17, string: text,
                                                   paletteIdentity: LoomTheme.light.identity, supported: true))
        let generation = LoomHostText.shared.register(id, host)
        let doc = try LoomCompiler.compile("""
        state spans = [["text": "Fallback", "host": "\(id)", "gen": \(generation)]]
        ScrollView {
            List {
                for i in range(300) {
                    if i == 0 { Text(spans: spans).id("host-row").frame(height: 24) }
                    else { Spacer().frame(height: 24) }
                }
            }
        }
        """)
        let view = LoomView(document: doc, frame: CGRect(x: 0, y: 0, width: 160, height: 80), trust: .app, rendersInitially: false)
        #if !LOOM_NO_SWIFT_ENGINE
        view.renderer.flattenRows = false
        #endif
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        let rows = try XCTUnwrap(view.runtime.lazyForEaches.first)
        weak var firstBox: TextBox?
        let firstRaster = try autoreleasepool {
            let element = try XCTUnwrap(view.element(id: "host-row"))
            let layer = try XCTUnwrap(element.renderObject as? TextLayer)
            let box = try XCTUnwrap(layer.box)
            firstBox = box
            return try XCTUnwrap(TextRasterizer.shared.cached(box, color: layer.color, size: layer.bounds.size, scale: layer.contentsScale,
                                                              inset: layer.inset, align: layer.align, space: layer.rasterSpace))
        }

        autoreleasepool {
            view.scroll(scroll, by: 1500)
            view.runtime.unrealize(rows, row: 0)
            view.updateNow()
        }
        XCTAssertNil(rows.lazyRows?[0])
        XCTAssertNil(view.element(id: "host-row"))
        XCTAssertNotNil(firstBox)

        let renders = TextRasterizer.shared.rendered
        view.scroll(scroll, by: -scroll.scrollOffset.y)
        let element = try XCTUnwrap(view.element(id: "host-row"))
        let layer = try XCTUnwrap(element.renderObject as? TextLayer)
        XCTAssertTrue(layer.box === firstBox)
        XCTAssertTrue(layer.image as CFTypeRef? === firstRaster as CFTypeRef)
        XCTAssertEqual(TextRasterizer.shared.rendered, renders)
    }

    func testRegistrationScopedRasterIsReusedAndReleasedWithItsText() throws {
        let id = "chat/registered-raster"
        let registry = LoomHostText(keepsTextForRegistration: true)
        let host = try layout("Registered text", width: 130)
        let generation = registry.register(id, host)
        let view = try self.view(id, text: "Fallback", generation: generation, hostTextRegistry: registry)
        let rasterizer = TextRasterizer.shared
        weak var retiredBox: TextBox?
        weak var retiredIdentity: RegisteredHostTextIdentity?
        try autoreleasepool {
            let box = try drawnBox(view)
            let identity = try XCTUnwrap(box.key.host as? RegisteredHostTextIdentity)
            retiredBox = box
            retiredIdentity = identity
            let inset = Insets()
            let key = TextRasterizer.key(box, drawingColor, host.size, 1, inset, .start, drawingSpace)
            let image = try XCTUnwrap(TextRasterizer.raster(box, color: drawingColor, size: host.size, scale: 1, inset: inset, align: .start, space: drawingSpace))
            let previousBytes = rasterizer.cacheBytes
            rasterizer.store(key, image, box: box)
            XCTAssertEqual(rasterizer.cacheBytes, previousBytes)
            let raster = try XCTUnwrap(identity.raster)
            XCTAssertTrue(raster.image === image)
            XCTAssertTrue(rasterizer.hit(raster.key, box: box) === raster.image)
            push(view, id: id, text: "Fallback", width: 270, generation: generation)
            XCTAssertTrue(try drawnBox(view) === box)
        }

        registry.unregister(id)
        XCTAssertEqual(view.textSystem.hostBoxKeyCount, 0)
        try autoreleasepool {
            let replacement = try layout("Registered text", width: 60)
            let newGeneration = registry.register(id, replacement)
            push(view, id: id, text: "Fallback", width: 270, generation: newGeneration)
            let box = try drawnBox(view)
            XCTAssertEqual(box.origins, replacement.origins)
            XCTAssertEqual(box.key.host?.generation, newGeneration)
            XCTAssertFalse(box === retiredBox)
        }
        XCTAssertNil(retiredBox)
        XCTAssertNil(retiredIdentity)
    }

    func testRepeatedRegisterAndPushPrunesDeadHostBoxKeys() throws {
        let id = "chat/churn"
        let host = try layout("Registered text")
        let generation = LoomHostText.shared.register(id, host)
        let view = try view(id, text: "Fallback", generation: generation)
        weak var original: TextBox?
        try autoreleasepool { original = try drawnBox(view) }

        for _ in 0..<10_000 {
            autoreleasepool {
                let generation = LoomHostText.shared.register(id, host)
                push(view, id: id, text: "Fallback", width: 300, generation: generation)
            }
        }

        XCTAssertNil(original)
        XCTAssertGreaterThan(view.textSystem.hostBoxKeyCount, 0)
        XCTAssertLessThanOrEqual(view.textSystem.hostBoxKeyCount, 256)
    }

    func testMissingHostDefersWrappedFallbackDuringParallelLayout() throws {
        let view = try view("chat/missing", text: "Fallback text that must wrap in a narrow frame", width: 60,
                            pool: nil, otherTexts: #"for i in range(15) key i { Text(spans: message.spans).font(size: 13).frame(width: message.width) }"#)
        let fallback = try drawnBox(view)
        XCTAssertGreaterThan(fallback.lines.count, 1)
        XCTAssertEqual(view.textSystem.mainLayouts, 0)
        XCTAssertTrue(view.textSystem.cachedBox(fallback.key, width: 60) === fallback)
    }

    func testTrustBelowAppUsesFallbackEvenWhenTheIDIsRegistered() throws {
        let id = "chat/restricted"
        LoomHostText.shared.register(id, try layout("Host content"))
        for trust in [LoomTrust.untrusted, .user] {
            let view = try view(id, text: "Span fallback", trust: trust)
            let fallback = try drawnBox(view)
            XCTAssertEqual(fallback.string as String, "Span fallback")
            XCTAssertNil(fallback.key.host)
            XCTAssertNil(LoomHostText.id(fallback.key.spans))
        }
    }

    func testViewForwardsTrustAndRefreshesHostedTextWhenTrustCrossesApp() throws {
        let id = "chat/trust"
        let host = try layout("Hosted link")
        LoomHostText.shared.register(id, host)
        let view = try view(id, text: "Span fallback")
        let original = try drawnBox(view)
        let element = try XCTUnwrap(view.element(id: "t"))
        let layer = try XCTUnwrap(element.renderObject as? TextLayer)
        XCTAssertTrue(layer.hasGlyphs)
        XCTAssertTrue(original.lines.first === host.lines.first)

        view.trust = .user
        XCTAssertEqual(view.textSystem.hostTextTrust, .user)
        XCTAssertEqual(try drawnBox(view).string as String, "Span fallback")
        XCTAssertNil(try drawnBox(view).key.host)
        XCTAssertFalse(try drawnBox(view).smoothFonts(at: 1))
        XCTAssertTrue(view.element(id: "t") === element)

        view.trust = .app
        XCTAssertTrue(try drawnBox(view) === original)
    }

    func testUnsupportedRegistrationFallsBackOnTheNextPush() throws {
        let id = "chat/unsupported"
        LoomHostText.shared.register(id, try layout("Initially supported"))
        let view = try view(id, text: "Span fallback")
        XCTAssertNotNil(try drawnBox(view).key.host)

        let string = NSAttributedString(string: "Unsupported layout", attributes: [.link: ClosureLink(action: {})])
        let marker = try XCTUnwrap(LoomHostTextLayout(lines: [CTLineCreateWithAttributedString(string)], origins: [.zero],
                                                     size: .zero, lineHeight: 13, string: string,
                                                     paletteIdentity: LoomTheme.light.identity, supported: false))
        XCTAssertTrue(marker.lines.isEmpty)
        LoomHostText.shared.register(id, marker)
        push(view, id: id, text: "Span fallback")
        XCTAssertEqual(try drawnBox(view).string as String, "Span fallback")
        XCTAssertNil(try drawnBox(view).key.host)
    }

    func testHostLinkHitSelectionAndAccessibilityUseHostedText() throws {
        let id = "chat/interaction"
        LoomHostText.shared.register(id, try layout("Read the hosted text"))
        let view = try view(id, text: "Span fallback", width: 201, modifiers: ".smoothFonts().textAlign(.center)")
        let element = try XCTUnwrap(view.element(id: "t"))
        let box = try drawnBox(view)
        let link = try XCTUnwrap(box.links.first)
        let rect = try XCTUnwrap(box.selectionRects(link.range).first)
        let offset = CTLineGetOffsetForStringIndex(box.lines[0], NSMaxRange(link.range), nil)
        XCTAssertGreaterThan(rect.height, 0)
        XCTAssertEqual(rect.minX, box.origins[0].x)
        XCTAssertEqual(rect.width, offset)

        let frame = view.rect(of: element)
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: frame.size), inset: element.style.padding, align: .center)
        let baseline = box.origins[0]
        let hit = CGPoint(x: frame.minX + origin.x + baseline.x + offset / 2, y: frame.minY + origin.y + baseline.y - 2)
        XCTAssertEqual(view.link(at: hit)?.1, link.target)
        XCTAssertNil(view.link(at: CGPoint(x: hit.x + offset, y: hit.y)))

        let ax = LoomAccessibilityElement()
        ax.view = view
        ax.element = element
        XCTAssertEqual(ax.accessibilityRole(), .group)
        XCTAssertEqual(ax.accessibilityLabel(), "Read the hosted text")
        let children = try XCTUnwrap(ax.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityRole() }, [.link])
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["Read"])
        XCTAssertEqual(children.first?.link?.target, link.target)

        LoomHostText.shared.register(id, try layout("Link"))
        push(view, id: id, text: "Span fallback")
        XCTAssertEqual(ax.accessibilityRole(), .link)
        XCTAssertEqual(ax.accessibilityLabel(), "Link")
        XCTAssertNil(ax.accessibilityChildren())
        XCTAssertNil(children.first?.accessibilityLabel())
        XCTAssertEqual(children.first?.accessibilityPerformPress(), false)

        view.trust = .untrusted
        XCTAssertEqual(ax.accessibilityRole(), .staticText)
        XCTAssertEqual(ax.accessibilityLabel(), "Span fallback")
    }

    func testOptInHostedLinkAccessibilityFrameUsesVisibleGlyphRange() throws {
        _ = NSApplication.shared
        let id = "notice/details"
        let text = NSAttributedString(string: "Open details today\nThis notice has two lines.",
                                      attributes: [.font: NSFont.systemFont(ofSize: 13)])
        let layout = try XCTUnwrap(TextSystem.shapeAttributedText(text, maxWidth: 250, alignment: .natural))
        let range = (text.string as NSString).range(of: "details")
        let hosted = try XCTUnwrap(LoomHostTextLayout(lines: layout.lines, origins: layout.origins,
                                                      size: layout.size, lineHeight: layout.lineHeight, string: text,
                                                      paletteIdentity: LoomTheme.light.identity, supported: true,
                                                      links: [(range, "details")]))
        let registry = LoomHostText(limit: 1)
        registry.register(id, hosted)
        let source = """
        meta accessibilityLinkFrames = true
        meta hitTestDepthContainer = "stack"
        state covered = false
        ZStack(alignment: .topLeading) {
            Button { Text("Cover") }.frame(width: 250, height: 40).id("cover").zIndex(1).hidden(!covered)
            Text(spans: [["text": "Open details today", "host": "\(id)"]]).id("body")
        }.id("stack")
        """
        let frame = CGRect(x: 0, y: 0, width: 250, height: 80)
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, frame: frame,
                            trust: .app, hostTextRegistry: registry)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        let body = try XCTUnwrap(view.element(id: "body"))
        let accessibility = LoomAccessibilityElement()
        accessibility.view = view
        accessibility.element = body
        let children = try XCTUnwrap(accessibility.accessibilityChildren() as? [LoomAccessibilityElement])
        let link = try XCTUnwrap(children.first)
        let line = try XCTUnwrap(layout.lines.first)
        let start = CTLineGetOffsetForStringIndex(line, range.location, nil)
        let end = CTLineGetOffsetForStringIndex(line, NSMaxRange(range), nil)
        let bounds = link.accessibilityFrame()

        XCTAssertEqual(link.accessibilityLabel(), "details")
        XCTAssertEqual(bounds.width, end - start, accuracy: 0.001)
        XCTAssertEqual(bounds.minX, accessibility.accessibilityFrame().minX + start, accuracy: 0.001)
        XCTAssertLessThan(bounds.height, accessibility.accessibilityFrame().height)
        XCTAssertEqual(link.hitTestFrame(), bounds)

        let linkCenter = NSPoint(x: bounds.midX, y: bounds.midY)
        let linkHit = view.accessibilityHitTest(linkCenter) as? LoomAccessibilityElement
        XCTAssertEqual(linkHit?.accessibilityRole(), .link)
        XCTAssertEqual(linkHit?.accessibilityLabel(), "details")
        let paragraphHit = view.accessibilityHitTest(NSPoint(x: accessibility.accessibilityFrame().minX + 1, y: bounds.midY)) as? LoomAccessibilityElement
        XCTAssertEqual(paragraphHit?.accessibilityRole(), .group)

        set(view, "covered", .bool(true))
        let coverHit = view.accessibilityHitTest(linkCenter) as? LoomAccessibilityElement
        XCTAssertEqual(coverHit?.element?.style.id, "cover")
        set(view, "covered", .bool(false))

        window.setContentSize(NSSize(width: 250, height: 8))
        view.updateNow()
        let clipped = link.accessibilityFrame()
        XCTAssertGreaterThan(clipped.height, 0)
        XCTAssertLessThanOrEqual(clipped.height, 8)
        XCTAssertEqual(link.hitTestFrame(), clipped)
        let clippedHit = view.accessibilityHitTest(NSPoint(x: clipped.midX, y: clipped.midY)) as? LoomAccessibilityElement
        XCTAssertEqual(clippedHit?.accessibilityLabel(), "details")
        XCTAssertTrue(view.accessibilityHitTest(NSPoint(x: clipped.midX, y: clipped.maxY + 1)) as? LoomView === view)
    }

    private func drawingLayout(emoji: Bool = false, backgroundAlpha: CGFloat = 1) throws -> LoomHostTextLayout {
        let font = NSFont.systemFont(ofSize: 13)
        let text = NSMutableAttributedString(string: "Strike Line", attributes: [.font: font, .foregroundColor: NSColor.blue])
        if emoji { text.append(NSAttributedString(string: " 🌈", attributes: [.font: font, .foregroundColor: NSColor.blue])) }
        let line = CTLineCreateWithAttributedString(text)
        let origin = CGPoint(x: 4, y: 16)
        let strikeEnd = ceil(CTLineGetOffsetForStringIndex(line, 6, nil))
        let underlineStart = floor(CTLineGetOffsetForStringIndex(line, 7, nil))
        let underlineEnd = ceil(CTLineGetOffsetForStringIndex(line, 11, nil))
        return try XCTUnwrap(LoomHostTextLayout(
            lines: [line], origins: [origin], size: CGSize(width: 100, height: 22), lineHeight: 15,
            string: text, paletteIdentity: LoomTheme.light.identity, supported: true,
            fills: [
                (CGRect(x: origin.x, y: origin.y - CTFontGetCapHeight(font) / 2, width: strikeEnd, height: 1), LoomTheme.rgb(0xdd3355)),
                (CGRect(x: origin.x + underlineStart, y: origin.y + 1, width: underlineEnd - underlineStart, height: 1), LoomTheme.rgb(0x118833)),
                (CGRect(x: 102, y: 18, width: 3, height: 1), LoomTheme.rgb(0x118833))
            ], backgroundFills: [(CGRect(x: 1, y: 2, width: 98, height: 18), LoomTheme.rgb(0xffeeaa, backgroundAlpha))]
        ))
    }

    private let drawingSpace = CGColorSpace(name: CGColorSpace.sRGB)!
    private let drawingColor = LoomTheme.rgb(0)

    private func bitmap(width: Int, height: Int, draw: (CGContext) -> Void) throws -> CGImage {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                               bytesPerRow: 0, space: drawingSpace, bitmapInfo: LoomBitmap.bgra))
        draw(context)
        return try XCTUnwrap(context.makeImage())
    }

    private func pixels(_ image: CGImage, trimX: Int = 0, trimY: Int = 0) throws -> Data {
        let data = try XCTUnwrap(image.dataProvider?.data)
        let bytes = try XCTUnwrap(CFDataGetBytePtr(data))
        var result = Data()
        for y in trimY..<(image.height - trimY) {
            result.append(bytes + y * image.bytesPerRow + trimX * 4, count: (image.width - 2 * trimX) * 4)
        }
        return result
    }

    private func drawLegacy(_ host: LoomHostTextLayout, in context: CGContext, scale: CGFloat, smooth: Bool,
                            filter: LegacyHostTextDrawing.PixelFilter? = nil, selection: (range: NSRange, color: CGColor)? = nil) {
        LegacyHostTextDrawing.draw(lines: host.lines, origins: host.origins, backgrounds: host.backgroundFills,
                                   decorations: host.fills, in: context, scale: scale, smooth: smooth, filter: filter,
                                   selection: selection.map { ($0.range, $0.color, host.lineHeight) })
    }

    func testAHighlightIsDrawnUnderTheTextAndItsDecoration() throws {
        let host = try drawingLayout()
        let rects = [CGRect(x: 4.3, y: 3, width: 20.4, height: 15)], color = LoomTheme.rgb(0x3399ff, 0.5), frame = LoomTheme.rgb(0x118833, 0.2)
        let decorated = try XCTUnwrap(LoomHostTextLayout(
            lines: host.lines, origins: host.origins, size: host.size, lineHeight: host.lineHeight,
            string: NSAttributedString(string: "Strike Line"), paletteIdentity: host.paletteIdentity, supported: true,
            decoration: LoomHostTextDecoration(bounds: CGRect(x: 0, y: 0, width: 50, height: 22)) { context, _, drawGlyphs in
                context.setFillColor(frame)
                context.fill(CGRect(x: 0, y: 0, width: 50, height: 22))
                drawGlyphs()
            }
        ))
        func drawn(_ layout: LoomHostTextLayout, under: (CGContext) -> Void = { _ in }) throws -> Data {
            try pixels(bitmap(width: 200, height: 44) { context in
                context.scaleBy(x: 2, y: 2)
                under(context)
                layout.decoration?.draw(context, .full) {
                    context.setFillColor(LoomTheme.rgb(0))
                    context.fill(CGRect(x: 10, y: 8, width: 30, height: 2))
                }
            })
        }
        func fill(_ context: CGContext) {
            context.setFillColor(color)
            rects.forEach { context.fill($0) }
        }
        let highlighted = decorated.withHighlight(rects, color: color)
        XCTAssertEqual(try drawn(highlighted), try drawn(decorated, under: fill))
        XCTAssertNotEqual(try drawn(highlighted), try drawn(decorated))
        XCTAssertEqual(highlighted.decoration?.bounds, CGRect(x: 0, y: 0, width: 50, height: 22))
        XCTAssertEqual(host.withHighlight(rects, color: color).decoration?.bounds, rects[0])
        XCTAssertNil(host.withHighlight([], color: color).decoration)
    }

    func testHostedLiveDrawingAndLettersMatchLegacyFillOrderAndBounds() throws {
        let id = "chat/live-drawing"
        let host = try drawingLayout()
        LoomHostText.shared.register(id, host)
        let view = try view(id, text: "Fallback", width: 140)
        let element = try XCTUnwrap(view.element(id: "t"))
        let box = try drawnBox(view)
        let text = try XCTUnwrap(element.renderObject as? TextLayer)
        let live = try XCTUnwrap(text.sublayers?.compactMap { $0 as? LiveTextLayer }.first)
        let ink = try XCTUnwrap(box.ink())
        let at = TextLayer.origin(box, bounds: text.bounds, inset: text.inset, align: text.align)
        for fill in host.backgroundFills + host.fills {
            XCTAssertTrue(ink.contains(fill.rect))
            XCTAssertTrue(live.frame.contains(fill.rect.offsetBy(dx: at.x, dy: at.y)))
        }
        XCTAssertGreaterThan(live.frame.maxX, at.x + host.size.width + TextLayer.outset.width)

        for scale: CGFloat in [1, 2] {
            live.contentsScale = scale
            let width = Int(live.bounds.width * scale), height = Int(live.bounds.height * scale)
            let actual = try bitmap(width: width, height: height) { ctx in
                ctx.scaleBy(x: scale, y: scale)
                if live.contentsAreFlipped() {
                    ctx.translateBy(x: 0, y: live.bounds.height)
                    ctx.scaleBy(x: 1, y: -1)
                }
                live.draw(in: ctx)
            }
            let expected = try bitmap(width: width, height: height) { ctx in
                ctx.translateBy(x: 0, y: CGFloat(height))
                ctx.scaleBy(x: scale, y: -scale)
                ctx.translateBy(x: at.x - live.frame.minX, y: at.y - live.frame.minY)
                drawLegacy(host, in: ctx, scale: scale, smooth: false)
            }
            XCTAssertEqual(try pixels(actual), try pixels(expected), "Live at \(scale)x")
        }

        let letters = try XCTUnwrap(view.beginLetters(element))
        let layers = try XCTUnwrap(letters.container.sublayers)
        XCTAssertEqual(layers.count, host.backgroundFills.count + letters.count + host.fills.count)
        XCTAssertEqual(layers.first?.frame, host.backgroundFills.first?.rect.offsetBy(dx: at.x, dy: at.y))
        XCTAssertEqual(layers.last?.frame, host.fills.last?.rect.offsetBy(dx: at.x, dy: at.y))
        XCTAssertTrue(layers.dropFirst(host.backgroundFills.count).first === letters.layers.first)
        XCTAssertEqual(layers.last?.backgroundColor, host.fills.last?.color)
        letters.end()
        XCTAssertFalse(live.isHidden)
    }

    func testHostedRasterMatchesLegacyAtOneAndTwoXWithEmojiFilterAndFills() throws {
        let id = "chat/raster-drawing"
        let host = try drawingLayout(emoji: true)
        LoomHostText.shared.register(id, host)
        let filter = LegacyHostTextDrawing.monochrome
        var monochrome = LoomTheme.light
        monochrome.hostTextContentFilter = .init(id: "monochrome") { pixels, width, height, rowBytes in
            filter(&pixels, width, height, rowBytes)
        }
        XCTAssertEqual(monochrome.identity, LoomTheme.light.identity)

        for smooth in [false, true] {
            let view = try view(id, text: "Fallback", modifiers: smooth ? ".smoothFonts()" : "")
            let unfiltered = try drawnBox(view)
            XCTAssertNil(unfiltered.hostContentFilter)
            view.theme = monochrome
            let filtered = try drawnBox(view)
            XCTAssertFalse(filtered === unfiltered)
            XCTAssertTrue(filtered.lines.first === unfiltered.lines.first)
            XCTAssertEqual(filtered.key.smooth, smooth)
            XCTAssertTrue(filtered.smoothFonts(at: 1))
            XCTAssertEqual(filtered.smoothFonts(at: 2), smooth)

            let size = CGSize(width: 140, height: 30)
            let inset = Insets()
            for scale: CGFloat in [1, 2] {
                let width = Int((size.width + 2 * TextLayer.outset.width) * scale)
                let height = Int((size.height + 2 * TextLayer.outset.height) * scale)
                let origin = TextLayer.origin(filtered, bounds: CGRect(origin: .zero, size: size), inset: inset, align: .center)
                func expected(_ filter: LegacyHostTextDrawing.PixelFilter?) throws -> CGImage {
                    try bitmap(width: width, height: height) { ctx in
                        ctx.translateBy(x: 0, y: CGFloat(height))
                        ctx.scaleBy(x: scale, y: -scale)
                        ctx.translateBy(x: origin.x + TextLayer.outset.width, y: origin.y + TextLayer.outset.height)
                        drawLegacy(host, in: ctx, scale: scale, smooth: smooth, filter: filter)
                    }
                }
                let colored = try XCTUnwrap(TextRasterizer.draw(unfiltered, color: drawingColor, size: size, scale: scale, inset: inset, align: .center, space: drawingSpace))
                let filteredImage = try XCTUnwrap(TextRasterizer.draw(filtered, color: drawingColor, size: size, scale: scale, inset: inset, align: .center, space: drawingSpace))
                let raster = try XCTUnwrap(TextRasterizer.raster(filtered, color: drawingColor, size: size, scale: scale, inset: inset, align: .center, space: drawingSpace))
                let reference = try expected(filter)
                XCTAssertEqual(try pixels(colored), try pixels(expected(nil)), "Unfiltered at \(scale)x")
                XCTAssertEqual(try pixels(filteredImage), try pixels(reference), "Filtered at \(scale)x")
                XCTAssertNotEqual(try pixels(colored), try pixels(filteredImage), "Color-glyph run changed at \(scale)x")
                let trimX = (width - raster.width) / 2, trimY = (height - raster.height) / 2
                if scale == 1 { XCTAssertGreaterThan(trimX, 0) }
                let fillEnd = try XCTUnwrap(host.fills.last).rect.maxX + origin.x + TextLayer.outset.width
                XCTAssertLessThanOrEqual(Int(ceil(fillEnd * scale)), width - trimX)
                XCTAssertEqual(try pixels(raster), try pixels(reference, trimX: trimX, trimY: trimY), "Raster at \(scale)x")
            }
        }
    }

    func testHostCanProtectTextFromSelectionWhileKeepingDefaultExplicitSelection() throws {
        let view = try loomView(#"Text("Mock protected preview").selectable(false).id("body")"#, width: 220, height: 60, trust: .app)
        let element = try XCTUnwrap(view.element(id: "body"))
        let range = NSRange(location: 0, length: 4)
        view.setTextSelection(element, range)
        XCTAssertEqual(view.selectedText, "Mock")
        var permitted = false
        view.permitsTextSelection = { permitted }
        XCTAssertNil(view.selectedTextRange)
        view.setTextSelection(element, range)
        XCTAssertNil(view.selectedTextRange)
        XCTAssertNil(view.selectedAttributedText)
        XCTAssertFalse(view.hasTextSelection(in: element))
        XCTAssertFalse(view.responds(to: NSSelectorFromString("copy:")))

        permitted = true
        view.setTextSelection(element, range)
        XCTAssertEqual(view.selectedText, "Mock")
        permitted = false
        XCTAssertNil(view.selectedTextRange)
        XCTAssertNil(view.selectedAttributedText)
        XCTAssertFalse(view.hasTextSelection(in: element))
        XCTAssertFalse(view.responds(to: NSSelectorFromString("copy:")))
    }

    func testHostedSelectionRasterMatchesLegacyUnderATranslucentFill() throws {
        let id = "chat/selection-raster"
        let host = try drawingLayout(backgroundAlpha: 0.45)
        let generation = LoomHostText.shared.register(id, host)
        let view = try view(id, text: "Fallback", generation: generation)
        let box = try drawnBox(view)
        let selection = (range: NSRange(location: 1, length: 8), color: LoomTheme.rgb(0x22cc66))
        let size = host.size
        let outset = TextLayer.outset
        for scale: CGFloat in [1, 2] {
            let width = Int((size.width + 2 * outset.width) * scale)
            let height = Int((size.height + 2 * outset.height) * scale)
            let reference = try bitmap(width: width, height: height) { context in
                context.translateBy(x: 0, y: CGFloat(height))
                context.scaleBy(x: scale, y: -scale)
                context.translateBy(x: outset.width, y: outset.height)
                let rects = box.selectionRects(selection.range)
                context.setFillColor(selection.color)
                context.addPath(LoomSelectionShape.path(rects, radius: LoomSelectionShape.radius(lineHeight: rects.map(\.height).min() ?? 0)))
                context.fillPath()
                drawLegacy(host, in: context, scale: scale, smooth: false)
            }
            let selected = try XCTUnwrap(TextRasterizer.draw(box, color: drawingColor, size: size, scale: scale, inset: Insets(),
                                                              align: .start, space: drawingSpace, selection: selection))
            let unselected = try XCTUnwrap(TextRasterizer.draw(box, color: drawingColor, size: size, scale: scale, inset: Insets(),
                                                                align: .start, space: drawingSpace))
            XCTAssertEqual(try pixels(selected), try pixels(reference), "Selected raster at \(scale)x")
            XCTAssertNotEqual(try pixels(selected), try pixels(unselected), "Selection changes pixels at \(scale)x")
        }
    }

    func testRectangularHostedSelectionUsesAnUnrasterizedOptIn() throws {
        let host = try drawingLayout()
        let selection = NSRange(location: 1, length: 8)
        for rectangular in [false, true] {
            let id = rectangular ? "chat/rectangular-selection" : "chat/default-selection"
            let layout = rectangular ? host.withRectangularSelection() : host
            let generation = LoomHostText.shared.register(id, layout)
            let view = try view(id, text: layout.string as String, generation: generation)
            let element = try XCTUnwrap(view.element(id: "t"))
            let layer = try XCTUnwrap(element.renderObject as? TextLayer)
            let box = try XCTUnwrap(layer.box)
            view.setTextSelection(element, selection)
            let overlay = layer.sublayers?.compactMap { $0 as? CAShapeLayer }.first
            if rectangular {
                let origin = TextLayer.origin(box, bounds: layer.bounds, inset: layer.inset, align: layer.align)
                let expected = box.selectionRects(selection).reduce(CGRect.null) { bounds, rect in
                    bounds.union(rect.standardized.offsetBy(dx: origin.x, dy: origin.y))
                }
                XCTAssertEqual(try XCTUnwrap(overlay?.path).boundingBoxOfPath, expected)
                XCTAssertTrue(layer.sublayers?.first === overlay)
                view.clearTextSelection()
                XCTAssertNil(overlay?.superlayer)
            } else {
                XCTAssertNil(overlay)
            }
        }
    }

    func testHostedRasterUsesTheRequestingFontAndSmoothingIdentity() throws {
        let id = "chat/render-style"
        LoomHostText.shared.register(id, try layout("Text"))
        let view = try view(id, text: "Fallback", otherTexts: """
            Text(spans: message.spans).font(size: 13).smoothFonts().id("smooth")
            Text(spans: message.spans).font(size: 17).id("larger")
            """)
        let plain = try drawnBox(view)
        let smooth = try drawnBox(view, id: "smooth")
        let larger = try drawnBox(view, id: "larger")
        XCTAssertFalse(plain === smooth)
        XCTAssertFalse(plain === larger)
        XCTAssertEqual(larger.key.font.size, 17)
        XCTAssertTrue(plain.lines.first === larger.lines.first)
        XCTAssertFalse(plain.smoothFonts(at: 2))
        XCTAssertTrue(smooth.smoothFonts(at: 2))

        let size = CGSize(width: 64, height: 20)
        let pw = Int((size.width + 2 * TextLayer.outset.width) * 2)
        let ph = Int((size.height + 2 * TextLayer.outset.height) * 2)
        let plainCrop = try XCTUnwrap(TextRasterizer.crop(plain, size: size, scale: 2, inset: Insets(), align: .center, pw: pw, ph: ph))
        let smoothCrop = try XCTUnwrap(TextRasterizer.crop(smooth, size: size, scale: 2, inset: Insets(), align: .center, pw: pw, ph: ph))
        XCTAssertEqual(smoothCrop.x, plainCrop.x - 1)
    }

    func testRepeatedRegisteredBoxChecksRespectReadOrderAndReplacement() throws {
        let registry = LoomHostText(limit: 2, keepsTextForRegistration: true)
        let id = "chat/a"
        let first = try layout("First layout")
        let generation = registry.register(id, first)
        let view = try view(id, text: "Fallback", hostTextRegistry: registry)
        let element = try XCTUnwrap(view.element(id: "t"))
        registry.register("chat/b", first)
        XCTAssertFalse(registry.isNewestRegistration(generation))
        for _ in 0..<3 {
            XCTAssertNil(view.textSystem.needsShaping(element))
            XCTAssertTrue(registry.isNewestRegistration(generation))
        }
        registry.register("chat/c", first)
        XCTAssertNil(registry.layout("chat/b"))
        let replacement = try layout("Replacement")
        registry.register(id, replacement)
        XCTAssertFalse(registry.isNewestRegistration(generation))
        XCTAssertNotNil(view.textSystem.needsShaping(element))
        push(view, id: id, text: "Fallback")
        XCTAssertTrue(try drawnBox(view).lines.first === replacement.lines.first)
        registry.removeAll()
        push(view, id: id, text: "Fallback", width: 250)
        XCTAssertNil(try drawnBox(view).key.host)
    }

    func testTheRegistryEvictsTheLeastRecentlyReadLayoutAtTheCountLimit() throws {
        let registry = LoomHostText(limit: 2)
        registry.register("chat/a", try layout("a"))
        registry.register("chat/b", try layout("bb"))
        XCTAssertEqual(registry.layout("chat/a")?.string, "a")

        registry.register("chat/c", try layout("ccc"))

        XCTAssertEqual(registry.count, 2)
        XCTAssertNil(registry.layout("chat/b"))
        XCTAssertNotNil(registry.layout("chat/a"))
        XCTAssertEqual(registry.layout("chat/c")?.string, "ccc")
    }

    func testAThousandRegisterUnregisterCyclesPreserveTheStartingCountAndCost() throws {
        let registry = LoomHostText(limit: 3)
        let host = try layout("Host text")
        registry.register("chat/persistent", host)
        let startingCount = registry.count
        let startingCost = registry.cost

        for step in 0..<1000 {
            let id = "chat/step.\(step)"
            registry.register(id, host)
            registry.unregister(id)
        }

        XCTAssertEqual(registry.count, startingCount)
        XCTAssertEqual(registry.cost, startingCost)
        XCTAssertNotNil(registry.layout("chat/persistent"))
    }

    func testMixedRegistryChangesRefreshReplacedIDs() throws {
        let registry = LoomHostText(limit: 3)
        let host = try layout("Host text")
        registry.register("chat/a", host)
        registry.register("chat/b", host)
        registry.register("chat/c", host)

        registry.unregister("chat/b")
        registry.unregister("chat/b")
        XCTAssertNil(registry.layout("chat/b"))
        XCTAssertEqual(registry.count, 2)
        registry.register("chat/b", host)
        registry.register("chat/a", try layout("Updated text"))
        XCTAssertEqual(registry.count, 3)

        registry.register("chat/d", host)
        XCTAssertNil(registry.layout("chat/c"))
        XCTAssertEqual(registry.layout("chat/a")?.string, "Updated text")
        registry.register("chat/e", host)
        XCTAssertNil(registry.layout("chat/b"))

        registry.unregister("chat/e")
        registry.register("chat/f", host)
        registry.register("chat/g", host)
        XCTAssertNil(registry.layout("chat/d"))
        XCTAssertNotNil(registry.layout("chat/a"))
        XCTAssertNotNil(registry.layout("chat/f"))
        XCTAssertNotNil(registry.layout("chat/g"))
        XCTAssertEqual(registry.count, 3)
    }

    func testCostLimitEvictsLayoutsBeforeTheCountLimit() throws {
        let small = try layout("a")
        let large = try layout("ab😀")
        let smallCost = small.estimatedCost
        let largeCost = large.estimatedCost
        let registry = LoomHostText(limit: 4, costLimit: smallCost + largeCost)
        registry.register("chat/oldest", small)
        registry.register("chat/recent", small)
        XCTAssertEqual(registry.cost, smallCost * 2)

        registry.register("chat/large", large)
        XCTAssertEqual(registry.count, 2)
        XCTAssertEqual(registry.cost, smallCost + largeCost)
        XCTAssertNil(registry.entry("chat/oldest"))
        XCTAssertNotNil(registry.entry("chat/recent"))
        XCTAssertNotNil(registry.entry("chat/large"))

        registry.register("chat/large", small)
        XCTAssertEqual(registry.cost, smallCost * 2)

        registry.register("chat/oversized", try layout(String(repeating: "a", count: 100)))
        XCTAssertEqual(registry.count, 0)
        XCTAssertEqual(registry.cost, 0)
    }

    func testAdmissionRejectsCountAndCostOverflowAndReclaimsRemovedCapacity() throws {
        let host = try layout("Budgeted text")
        let cost = host.estimatedCost
        let disabled = LoomHostText(limit: 0, costLimit: 0)
        XCTAssertEqual(disabled.admit([]), [])
        XCTAssertNil(disabled.admit([("row/body", host)]))
        XCTAssertEqual(disabled.count, 0)
        XCTAssertEqual(disabled.cost, 0)

        let batch = [("row/body", host), ("row/date", host)]
        for (limit, costLimit) in [(3, 4 * cost), (4, 3 * cost)] {
            let registry = LoomHostText(limit: limit, costLimit: costLimit)
            let old = try XCTUnwrap(registry.admit([("old/one", host), ("old/two", host)]))
            let firstGeneration = try XCTUnwrap(old.first)
            XCTAssertEqual(old, [firstGeneration, firstGeneration + 1])

            XCTAssertNil(registry.admit(batch))
            XCTAssertNil(registry.entry("row/body"))
            XCTAssertNil(registry.entry("row/date"))
            XCTAssertEqual(registry.count, 2)
            XCTAssertEqual(registry.cost, 2 * cost)
            XCTAssertEqual(registry.entry("old/one")?.generation, firstGeneration)
            XCTAssertEqual(registry.entry("old/two")?.generation, firstGeneration + 1)

            let body = try XCTUnwrap(registry.admit([batch[0]]))
            XCTAssertEqual(body, [firstGeneration + 2])
            XCTAssertEqual(registry.entry("row/body")?.generation, body.first)
            XCTAssertNil(registry.admit([batch[1]]))
            XCTAssertEqual(registry.admit([]), [])
            XCTAssertNil(registry.entry("row/date"))
            XCTAssertEqual(registry.count, 3)
            XCTAssertEqual(registry.cost, 3 * cost)

            registry.unregister("old/one")
            XCTAssertNil(registry.entry("old/one"))
            XCTAssertEqual(registry.count, 2)
            XCTAssertEqual(registry.cost, 2 * cost)
            let date = try XCTUnwrap(registry.admit([batch[1]]))
            XCTAssertEqual(date, [firstGeneration + 4])
            XCTAssertEqual(registry.entry("row/date")?.generation, date.first)
            XCTAssertEqual(registry.entry("old/two")?.generation, firstGeneration + 1)
            XCTAssertEqual(registry.count, 3)
            XCTAssertEqual(registry.cost, 3 * cost)

            registry.removeScope("row")
            XCTAssertNil(registry.entry("row/body"))
            XCTAssertNil(registry.entry("row/date"))
            XCTAssertEqual(registry.count, 1)
            XCTAssertEqual(registry.cost, cost)
            let reclaimed = try XCTUnwrap(registry.admit(batch))
            XCTAssertEqual(reclaimed, [firstGeneration + 6, firstGeneration + 7])
            XCTAssertEqual(registry.entry("row/body")?.generation, reclaimed.first)
            XCTAssertEqual(registry.entry("row/date")?.generation, reclaimed.last)
            XCTAssertEqual(registry.entry("old/two")?.generation, firstGeneration + 1)
            XCTAssertEqual(registry.count, 3)
            XCTAssertEqual(registry.cost, 3 * cost)
        }
    }

    func testAdmissionRejectsDuplicateAndOwnedIDsWithoutChangingResidentsOrTheirOrder() throws {
        let resident = try layout("Resident text")
        let incoming = try layout("Incoming text")
        let batch = [("row/body", incoming), ("old/one", incoming)]
        for rejected in [[batch[0], batch[0]], batch] {
            let registry = LoomHostText(limit: 4, costLimit: 2 * (resident.estimatedCost + incoming.estimatedCost))
            let old = try XCTUnwrap(registry.admit([("old/one", resident), ("old/two", resident)]))
            let firstGeneration = try XCTUnwrap(old.first)
            XCTAssertEqual(old, [firstGeneration, firstGeneration + 1])

            XCTAssertNil(registry.admit(rejected))
            XCTAssertNil(registry.entry("row/body"))
            XCTAssertEqual(registry.count, 2)
            XCTAssertEqual(registry.cost, 2 * resident.estimatedCost)
            let oldest = try XCTUnwrap(registry.entry("old/one"))
            let newest = try XCTUnwrap(registry.entry("old/two"))
            XCTAssertEqual(oldest.generation, firstGeneration)
            XCTAssertEqual(newest.generation, firstGeneration + 1)
            XCTAssertTrue(oldest.layout.lines.first === resident.lines.first)
            XCTAssertTrue(newest.layout.lines.first === resident.lines.first)

            XCTAssertNil(registry.admit(rejected))
            registry.purge(keepingNewest: 1)
            XCTAssertNil(registry.entry("old/one"))
            XCTAssertEqual(registry.entry("old/two")?.generation, newest.generation)
            XCTAssertEqual(registry.count, 1)
            XCTAssertEqual(registry.cost, resident.estimatedCost)

            let reclaimed = try XCTUnwrap(registry.admit(batch))
            XCTAssertEqual(reclaimed, [firstGeneration + 2, firstGeneration + 3])
            XCTAssertEqual(registry.entry("row/body")?.generation, reclaimed.first)
            XCTAssertEqual(registry.entry("old/one")?.generation, reclaimed.last)
            XCTAssertTrue(registry.layout("old/one")?.lines.first === incoming.lines.first)
            XCTAssertEqual(registry.entry("old/two")?.generation, newest.generation)
            XCTAssertEqual(registry.count, 3)
            XCTAssertEqual(registry.cost, resident.estimatedCost + 2 * incoming.estimatedCost)
        }
    }

    func testRemoveScopeMatchesOnlyTheFirstIDComponent() throws {
        let registry = LoomHostText()
        let host = try layout("Host text")
        registry.register("account/first", host)
        registry.register("account2/other", host)
        registry.register("account/nested/second", host)
        registry.register("account/\u{0301}third", host)
        registry.register("other/account/third", host)
        let startingCost = registry.cost

        registry.removeScope("account")

        XCTAssertEqual(registry.count, 2)
        XCTAssertEqual(registry.cost, (startingCost / 5) * 2)
        XCTAssertNil(registry.entry("account/first"))
        XCTAssertNil(registry.entry("account/nested/second"))
        XCTAssertNil(registry.entry("account/\u{0301}third"))
        XCTAssertNotNil(registry.entry("account2/other"))
        XCTAssertNotNil(registry.entry("other/account/third"))
    }

    func testPurgeKeepsTheMostRecentlyUsedEntries() throws {
        let registry = LoomHostText()
        let host = try layout("Host text")
        registry.register("chat/a", host)
        registry.register("chat/b", host)
        registry.register("chat/c", host)
        let startingCost = registry.cost
        XCTAssertNotNil(registry.entry("chat/a"))

        registry.purge(keepingNewest: 2)

        XCTAssertEqual(registry.count, 2)
        XCTAssertEqual(registry.cost, (startingCost / 3) * 2)
        XCTAssertNotNil(registry.entry("chat/a"))
        XCTAssertNil(registry.entry("chat/b"))
        XCTAssertNotNil(registry.entry("chat/c"))

        registry.purge(keepingNewest: 0)
        XCTAssertEqual(registry.count, 0)
        XCTAssertEqual(registry.cost, 0)
        registry.register("chat/b", host)
        XCTAssertNotNil(registry.entry("chat/b"))
    }

    func testGenerationsIncreaseAcrossRegistrationsUnregistrationAndScopeRemoval() throws {
        let registry = LoomHostText()
        let anotherRegistry = LoomHostText()
        let host = try layout("Host text")
        registry.register("chat/a", host)
        let first = try XCTUnwrap(registry.entry("chat/a"))
        XCTAssertEqual(registry.entry("chat/a")?.generation, first.generation)

        registry.register("chat/b", host)
        let second = try XCTUnwrap(registry.entry("chat/b"))
        XCTAssertGreaterThan(second.generation, first.generation)

        registry.register("chat/a", host)
        let replacement = try XCTUnwrap(registry.entry("chat/a"))
        XCTAssertGreaterThan(replacement.generation, second.generation)
        registry.unregister("chat/a")
        XCTAssertNil(registry.entry("chat/a"))

        anotherRegistry.register("other/c", host)
        let other = try XCTUnwrap(anotherRegistry.entry("other/c"))
        XCTAssertGreaterThan(other.generation, replacement.generation + 1)

        registry.register("chat/a", host)
        let restored = try XCTUnwrap(registry.entry("chat/a"))
        XCTAssertGreaterThan(restored.generation, other.generation)

        registry.removeScope("chat")
        XCTAssertNil(registry.entry("chat/a"))
        XCTAssertNil(registry.entry("chat/b"))
        let afterScopeRemoval = anotherRegistry.register("other/d", host)
        XCTAssertGreaterThan(afterScopeRemoval, restored.generation + 1)
    }

    func testLayoutRejectsClosureBackedAttributesInTheSourceAndRuns() {
        let unsafe = NSAttributedString(string: "Link", attributes: [.link: ClosureLink(action: {})])
        let safe = NSAttributedString(string: unsafe.string)
        let line = CTLineCreateWithAttributedString(unsafe)
        let palette = LoomTheme.light.identity

        XCTAssertNil(LoomHostTextLayout(lines: [], origins: [], size: .zero, lineHeight: 13, string: unsafe, paletteIdentity: palette, supported: true))
        XCTAssertNil(LoomHostTextLayout(lines: [line], origins: [.zero], size: .zero, lineHeight: 13, string: safe, paletteIdentity: palette, supported: true))
    }

    func testLayoutAcceptsAppKitAndCoreTextAttributesAndStoresPaletteIdentity() throws {
        let url = try XCTUnwrap(URL(string: "https://example.com"))
        let string = NSMutableAttributedString(string: "String", attributes: [
            .font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.black,
            .link: url.absoluteString as NSString, .paragraphStyle: NSParagraphStyle.default, .kern: 1
        ])
        string.append(NSAttributedString(string: " URL", attributes: [
            NSAttributedString.Key(kCTFontAttributeName as String): CTFontCreateWithName("Helvetica" as CFString, 13, nil),
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(gray: 0, alpha: 1),
            .link: url as NSURL
        ]))
        let line = CTLineCreateWithAttributedString(string)
        let palette = LoomTheme.dark.identity
        let host = try XCTUnwrap(LoomHostTextLayout(lines: [line], origins: [.zero], size: .zero, lineHeight: 13, string: string, paletteIdentity: palette, supported: true))
        let registry = LoomHostText()
        registry.register("chat/text", host)
        XCTAssertEqual(registry.entry("chat/text")?.layout.paletteIdentity, palette)
        XCTAssertEqual(host.string, "String URL")
    }

    func testHostLayoutRoundsSizeUpToWholePoints() throws {
        let string = NSAttributedString(string: "Text")
        let origin = CGPoint(x: 0.25, y: 10.5)
        let host = try XCTUnwrap(LoomHostTextLayout(lines: [CTLineCreateWithAttributedString(string)], origins: [origin],
                                                   size: CGSize(width: 29.25, height: 13.125), lineHeight: 13.125,
                                                   string: string, paletteIdentity: LoomTheme.light.identity, supported: true))
        XCTAssertEqual(host.size, CGSize(width: 30, height: 14))
        XCTAssertEqual(host.origins, [origin])
        XCTAssertEqual(host.lineHeight, 13.125)
    }

    func testRegistryCostCountsBothFillGroups() throws {
        let string = NSAttributedString(string: "Text")
        let fill = (CGRect(x: 0, y: 0, width: 2, height: 3), CGColor(gray: 0, alpha: 1))
        func layout(fills: [(CGRect, CGColor)] = [], backgroundFills: [(CGRect, CGColor)] = []) throws -> LoomHostTextLayout {
            try XCTUnwrap(LoomHostTextLayout(lines: [], origins: [], size: .zero, lineHeight: 13,
                                            string: string, paletteIdentity: LoomTheme.light.identity, supported: true,
                                            fills: fills, backgroundFills: backgroundFills))
        }
        let bare = try layout()
        let decorated = try layout(fills: [fill], backgroundFills: [fill])
        let registry = LoomHostText()
        registry.register("chat/bare", bare)
        registry.register("chat/decorated", decorated)
        XCTAssertEqual(decorated.estimatedCost, bare.estimatedCost + 2 * MemoryLayout<(CGRect, CGColor)>.stride)
        XCTAssertEqual(registry.cost, bare.estimatedCost + decorated.estimatedCost)
    }

    func testHostIDRequiresANonemptyString() {
        func spans(_ host: Value) -> Value {
            .list([.record(["text": .string("Fallback"), "host": host])])
        }

        XCTAssertEqual(LoomHostText.id(spans(.string("chat/m1"))), "chat/m1")
        XCTAssertEqual(LoomHostText.id(.list([.record(["host": .string("chat/m1"), "gen": .int(42)])])), "chat/m1")
        for host in [Value.bool(false), .bool(true), .int(1), .double(1.5), .list([.string("chat/m1")]), .record([:]), .null, .string("")] {
            XCTAssertNil(LoomHostText.id(spans(host)))
        }
    }
}

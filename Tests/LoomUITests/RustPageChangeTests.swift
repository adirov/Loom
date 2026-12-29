#if DEBUG && os(macOS)
import AppKit
import LoomBridge
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

@available(macOS 26, *)
extension LoomDocumentModalView.HostedControl: LoomHostedGlassGroup {
    private var container: NSGlassEffectContainerView { view as! NSGlassEffectContainerView }
    public func add(_ glass: LoomHostedGlass) { container.contentView?.addSubview(glass.view) }
    public func remove(_ glass: LoomHostedGlass) { glass.view.removeFromSuperview() }
    public func setOrder(_ glasses: [LoomHostedGlass]) -> Bool { container.contentView?.subviews = glasses.map(\.view); return true }
    public func place(_ glass: LoomHostedGlass, frame: CGRect, transition: LoomGlassTransition?) -> [CALayer] { glass.view.frame = frame; return [glass.view.layer].compactMap { $0 } }
    public func press(_ glass: LoomHostedGlass, transform: CATransform3D, spring: LoomSpring?) { glass.view.layer?.transform = transform }
    public func layout(size: CGSize) { view.frame.size = size; container.contentView?.frame = view.bounds }
}

private final class SearchInput: EmptyControl {
    var text = "", writes: [String] = []
    let changed: (Value) -> Void
    init(_ changed: @escaping (Value) -> Void) { self.changed = changed }
    override func update(_ element: Element, theme: LoomTheme, animated: Bool) { if text != element.style.text { text = element.style.text; writes.append(text) } }
    func type(_ letter: String) { text += letter; changed(.string(text)) }
}

final class RustPageChangeTests: XCTestCase {
    override func invokeTest() { withRustUI { super.invokeTest() } }

    private var windows: [NSWindow] = []
    private var sample = 0
    private func nextSample() -> String {
        defer { sample += 1 }
        return "\(drawingName)-\(sample)"
    }

    private func picturesFromSwift(_ key: String) throws -> [NSBitmapImageRep] {
        try (swiftDrawing(key) as [Data]).map { try XCTUnwrap(NSBitmapImageRep(data: $0)) }
    }
    private func makeHostedView(_ source: String, state: [String: Value], size: CGSize, configure: (LoomView) -> Void = { _ in }, native: LoomUIContext? = nil, images: LoomImageSource? = nil, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil) throws -> (LoomView, NSWindow) {
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: state, frame: CGRect(origin: .zero, size: size), native: native, images: images, media: media, layers: layers, trust: .app, rendersInitially: false)
        configure(view); let window = makeWindow(view); window.orderFrontRegardless(); windows.append(window)
        view.updateNow(); flush(view); return (view, window)
    }

    private func pieces(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(pieces) }
    private func flush(_ view: LoomView) { view.rustPage?.flushPendingSync(); view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }; CATransaction.flush() }
    private func apply(_ theme: LoomTheme, to view: LoomView) { view.theme = theme; view.updateNow(); flush(view) }
    private func scrollAndFlush(_ view: LoomView, _ element: Element, to offset: CGFloat) { view.scroll(element, toOffset: offset, animated: false); flush(view) }
    private func firstScroll(in root: Element) -> Element? { root.kind.isScroll ? root : root.children.lazy.compactMap(firstScroll(in:)).first }
    private func realizedCount(in view: LoomView) -> Int { view.runtime.lazyForEaches.reduce(0) { $0 + ($1.lazyRows?.compactMap { $0 }.count ?? 0) } }

    private func withRustUI<T>(_ isOn: Bool = true, _ body: () throws -> T) rethrows -> T {
        let _ = loomRustControls, wasOn = LoomRustPage.isOn, oldUI = getenv("TG_RUST_UI").map { String(cString: $0) }
        setenv("TG_RUST_UI", isOn ? "1" : "0", 1); LoomRustPage.isOn = isOn
        defer { LoomRustPage.isOn = wasOn; if let oldUI { setenv("TG_RUST_UI", oldUI, 1) } else { unsetenv("TG_RUST_UI") } }
        defer { windows.reversed().forEach { $0.close() }; windows.removeAll() }
        return try body()
    }
    private func forEachDisplay(_ body: (Bool) throws -> Void) throws { try withRustUI { try body(true) } }
    private func withTrialLog(_ body: (URL) throws -> Void) throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let old = ProcessInfo.processInfo.environment["TG_RUST_UI_LOG"], trial = LoomSwiftTrial.enabled
        setenv("TG_RUST_UI_LOG", url.path, 1); LoomSwiftTrial.enabled = true
        defer {
            LoomSwiftTrial.enabled = trial
            if let old { setenv("TG_RUST_UI_LOG", old, 1) } else { unsetenv("TG_RUST_UI_LOG") }
            for suffix in ["", ".names"] { try? FileManager.default.removeItem(atPath: url.path + suffix) }
        }
        try body(url)
    }

    func testAFieldOfTheAppKnowsTheLookOfItsPage() throws {
        final class Field: EmptyControl { var style: ElementStyle?; override func update(_ element: Element, theme: LoomTheme, animated: Bool) { style = element.style } }
        try forEachDisplay { rust in
            let field = Field(), context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in field })
            let (view, _) = try makeHostedView("state ground = \"#00000000\"\nTextField(\"Code\").secure(true).secretField(\"code\").background(ground).frame(width: 90, minHeight: 20)", state: [:], size: CGSize(width: 120, height: 40), native: context)
            XCTAssertEqual(field.style?.background, .rgba(0), "\(rust)")
            XCTAssertEqual(field.style?.minHeight, 20, "\(rust)")
            view.runtime.set("ground", .string("#FF000080")); view.updateNow(); flush(view)
            XCTAssertEqual(field.style?.background, .rgba(0xFF00_0080), "\(rust)")
        }
    }

    func testUpdatingAPlainFieldPreservesTheActiveCompositionOnTheRustPage() throws {
        try withTrialLog { url in
            let (view, window) = try makeHostedView(Self.fixture("rust-composing-field"), state: ["draft": .string("a😀b")], size: CGSize(width: 240, height: 64))
            let field = try XCTUnwrap(view.fields.values.first), width = field.frame.width
            XCTAssertTrue(view.focusField(id: "draft"))
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            let spelling = editor.isContinuousSpellCheckingEnabled
            editor.setSelectedRange(NSRange(location: 1, length: 2))
            editor.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: editor.selectedRange())
            XCTAssertEqual(editor.string, "aにb")
            let marked = editor.markedRange(), selected = editor.selectedRange(), undo = editor.undoManager
            let canUndo = undo?.canUndo
            func publish(_ name: String, _ value: Value) { view.publish(name, value); view.updateNow(); flush(view) }
            let baseline = field.firstBaselineOffsetFromTop, original = try XCTUnwrap(view.pageRect(id: "draft"))
            let proposal = CGSize(width: 220, height: 96)
            XCTAssertEqual(view.measurePage(in: proposal), original.size)
            XCTAssertEqual(view.pageRect(id: "draft"), original)
            view.runtime.environment = DefaultEnvironment(strings: ["Language.Name": "Arabic"])
            view.userInterfaceLayoutDirection = .rightToLeft; view.theme = .dark
            window.setContentSize(CGSize(width: 300, height: 80)); _ = view.prepareScale(.init(percent: 100, backing: view.themeScale == 2 ? 1 : 2))
            publish("wide", .int(190))
            XCTAssertTrue(view.rustDeferredLayout); XCTAssertTrue(window.firstResponder === editor && field.currentEditor() === editor)
            XCTAssertTrue(editor.hasMarkedText()); XCTAssertEqual(editor.markedRange(), marked); XCTAssertEqual(editor.selectedRange(), selected)
            XCTAssertTrue(editor.undoManager === undo); XCTAssertEqual(editor.undoManager?.canUndo, canUndo)
            XCTAssertEqual(editor.isContinuousSpellCheckingEnabled, spelling); XCTAssertEqual(field.frame.width, width + 50, accuracy: 1)
            XCTAssertEqual(field.firstBaselineOffsetFromTop, baseline, accuracy: 0.75)
            XCTAssertEqual(field.textColor, NSColor(cgColor: view.theme.color(nil, default: "text")))
            XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "draft")).midX, 150, accuracy: 1)
            XCTAssertEqual(view.measurePage(in: proposal), try XCTUnwrap(view.pageRect(id: "draft")).size)
            XCTAssertTrue(editor.hasMarkedText())
            editor.unmarkText()
            publish("draft", .string("updated"))
            XCTAssertEqual(editor.string, "updated")
            publish("shown", .bool(false))
            XCTAssertNil(field.superview); XCTAssertTrue(view.fields.isEmpty)
            publish("shown", .bool(true))
            field.stringValue = "late"; view.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
            XCTAssertEqual(view.runtime.value(of: "draft"), .string("updated"))
            XCTAssertEqual(view.fields.values.first?.stringValue, "updated")
            let log = try String(contentsOf: url, encoding: .utf8)
            XCTAssertFalse(log.contains("\tdraw.piece.textField")); XCTAssertFalse(log.contains("\tguard.native.textField"))
        }
    }
    func testMovingAProtectedGroupRechecksItsMask() throws {
        let source = "state x = 0\nHStack { Rect().frame(width: 20, height: 20).fill(.red).flightSource(\"private\").preventsCapture().offset(x: x); Text(\"Visible\").id(\"open\").flightSource(\"public\") }"
        let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 220, height: 80))
        let group = try XCTUnwrap(pieces(try XCTUnwrap(view.rustPage?.shownContent)).first(where: LoomCaptureMask.blocks))
        group.mask = nil
        XCTAssertTrue(group.isHidden)
        group.mask = CALayer()
        view.runtime.set("x", .int(12)); view.updateNow(); flush(view)
        XCTAssertTrue(group.isHidden || group.superlayer == nil || LoomCaptureMask.blocks(group))
        XCTAssertNil(view.flightSource("private", capture: true))
        XCTAssertNotNil(view.flightSource("public", capture: true))
        XCTAssertNotNil(view.pageRect(id: "open")); XCTAssertTrue(view.rustDeferredLayout)
        withExtendedLifetime(window) {}
    }

    func testProtectedEditorStaysOnTheRustPageAcrossEditsThemeAndResize() throws {
        try withTrialLog { url in
            let (view, window) = try makeHostedView(Self.fixture("rust-protected-search"), state: [:], size: CGSize(width: 280, height: 80))
            let field = try XCTUnwrap(view.fields.values.first as? NSSecureTextField), left = field.frame.minX
            field.stringValue = "typed"; view.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: field))
            view.theme = .dark; window.setContentSize(CGSize(width: 360, height: 80)); view.updateNow(); flush(view)
            XCTAssertTrue(view.fields.values.first === field); XCTAssertEqual(field.frame.minX, left + 40)
            XCTAssertEqual(view.secretField("password").text, "typed"); XCTAssertTrue(view.rustDeferredLayout)
            let dust = try XCTUnwrap(pieces(try XCTUnwrap(view.rustPage?.shownContent)).compactMap { $0 as? CAEmitterLayer }.first)
            let frame = try XCTUnwrap(view.pageRect(id: "phrase")), text = try XCTUnwrap(dust.superlayer)
            XCTAssertGreaterThan(dust.bounds.width, 0); XCTAssertNil(text.contents)
            view.renderer.dustFrozen = true; XCTAssertEqual(dust.speed, 0)
            try click(view, CGPoint(x: frame.midX, y: frame.midY)); view.updateNow(); flush(view)
            XCTAssertNil(dust.superlayer); XCTAssertNotNil(text.contents); XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertEqual(view.rustPage?.inputField(id: "search")?.style.borderWidth, 1)
            let log = try String(contentsOf: url, encoding: .utf8); XCTAssertFalse(log.contains("guard.native")); XCTAssertFalse(log.contains("draw.piece.text"))
        }
    }

    func testHostedKeyFieldsKeepTheirResponderAndInkWhenThePageResizes() throws {
        try withTrialLog { _ in
            let (view, window) = try makeHostedView(Self.fixture("rust-hosted-key-fields"), state: [:], size: CGSize(width: 300, height: 100))
            let code = try XCTUnwrap(view.rustPage?.inputField(id: "code")?.renderObject as? CodeFieldLayer)
            code.focus(2); view.theme = .dark; window.setContentSize(CGSize(width: 380, height: 100)); view.updateNow(); flush(view)
            XCTAssertTrue(code.isFocused); XCTAssertEqual(code.focusedCell, 2); XCTAssertNotNil(code.inkPlace)
            XCTAssertNotNil((view.rustPage?.inputField(id: "time")?.renderObject as? TimePickerLayer)?.inkPlace)
            XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.renderPasses, 0)
        }
    }
    func testGlassDoesNotRequestSwiftDrawing() throws {
        try withTrialLog { url in
            let (view, _) = try makeHostedView(Self.fixture("rust-page-glass"), state: [:], size: CGSize(width: 240, height: 64))
            XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tdraw.glass"))
        }
    }

    func testSwiftOffReportsLiveLayoutRequester() throws {
        try withTrialLog { url in
            func open(_ source: String, _ size: CGSize, line: UInt = #line) throws -> LoomView {
                let (page, _) = try makeHostedView(source, state: [:], size: size)
                XCTAssertEqual(page.layoutMeasures, 0, line: line)
                return page
            }
            XCTAssertEqual(try open(#"VStack { Text { Span("One "); Span("⭐").emoji("lottie:star") } }"#, CGSize(width: 120, height: 40)).rustPage?.isLive, true)
            XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tdraw.piece.text"))
            let view = try open("Rect().id(\"trial\")", CGSize(width: 80, height: 60))
            XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertEqual(view.renderPasses, 0); XCTAssertEqual(try XCTUnwrap(view.element(id: "trial")).frame, view.bounds)
            let switches = try open("state on = false\nToggle(isOn: $on)", view.bounds.size)
            XCTAssertEqual(switches.renderPasses, 0)
            switches.activate(switches.runtime.root, flipping: switches.runtime.root)
            XCTAssertEqual(switches.runtime.value(of: "on"), .bool(true))
            let steps = try open(#"state at = 0\#nStepSlider(value: $at, steps: ["A", "B"]).onChange { at = newValue }"#, CGSize(width: 200, height: 60))
            XCTAssertEqual(steps.renderPasses, 0); XCTAssertTrue(steps.stepSlider(steps.runtime.root, by: 1))
            XCTAssertEqual(steps.runtime.value(of: "at"), .int(1))
            let tabs = try open(Self.fixture("rust-page-sized-tabs"), CGSize(width: 240, height: 160))
            XCTAssertEqual(tabs.frame(ofElement: "action")?.width, 60); XCTAssertEqual(tabs.renderPasses, 0)
            let plane = try open("Rect().fill(.accent).aboveNatives()", view.bounds.size)
            XCTAssertEqual(plane.renderPasses, 0); XCTAssertEqual(plane.rustPage?.hasUpperPlane, true)
            let lifted = try open("ScrollView { VStack(spacing: 0) { Rect().fill(.accent).frame(height: 40).aboveNatives().id(\"up\"); Rect().frame(height: 400) } }", CGSize(width: 120, height: 160))
            XCTAssertEqual(lifted.renderPasses, 0)
            lifted.scroll(try XCTUnwrap(firstScroll(in: lifted.runtime.root)), by: 30); flush(lifted)
            XCTAssertEqual(lifted.frame(ofElement: "up")?.minY, -30)
            for list in ["", "ScrollView { List { for n in range(50) key n { Rect().frame(height: 20) } } }"] {
                let bar = try open("state q = \"update\"\nZStack { \(list)\nVStack { SearchField(\"Hint\", text: $q).frame(height: 30).id(\"f\") }.aboveNatives() }", CGSize(width: 200, height: 60))
                XCTAssertEqual(bar.renderPasses, 0)
                for text in ["more", "less"] {
                    XCTAssertEqual(bar.natives.values.map { $0.view.superview is LoomRaisedView }, [true], list + text)
                    bar.runtime.set("q", .string(text)); bar.updateNow(); flush(bar)
                }
            }
            let mixed = try open(#"state draft = ""\#nVStack { TextField(text: $draft); StepSlider(value: 0, steps: ["A", "B"]) }"#, CGSize(width: 220, height: 100))
            XCTAssertEqual(mixed.fields.count, 1)
            let grown = try open("state box = null\nVStack { Rect().frame(width: 40, height: 20).geometry($box); if box != null { Rect().frame(width: 30, height: 10).id(\"late\") } }", CGSize(width: 100, height: 80))
            XCTAssertEqual([grown.renderPasses, Int(grown.frame(ofElement: "late")?.width ?? 0)], [0, 30])
            XCTAssertEqual(try open("ZStack { Rect().frame(width: 40, height: 20).scrollPath(offset: 0, at: [0, 200], y: [100, 0]) }", CGSize(width: 100, height: 160)).renderPasses, 0)
            let secure = try open(Self.fixture("rust-page-secure-time"), CGSize(width: 220, height: 100))
            XCTAssertEqual(secure.fields.values.first?.frame.width, 170 - 2 * secure.textFieldInset); XCTAssertEqual(secure.renderPasses, 0)
            XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tdraw.piece.textField")); XCTAssertNotNil((secure.element(id: "time")?.renderObject as? TimePickerLayer)?.inkPlace)
            XCTAssertEqual(try open(Self.fixture("rust-page-list-geometry"), CGSize(width: 200, height: 120)).value(of: "height"), .int(120))
            let feed = try open(Self.fixture("rust-page-observers"), CGSize(width: 200, height: 120))
            XCTAssertEqual(feed.renderPasses, 0)
            for revision in 0...1 {
                if revision == 1 { feed.publish("revision", .int(2)); feed.updateNow(); flush(feed) }
                XCTAssertEqual(feed.value(of: "loads"), .int(1)); XCTAssertEqual(feed.value(of: "changes"), .int(revision))
                XCTAssertEqual(realizedCount(in: feed), 0)
            }
            let moved = try open(Self.fixture("rust-page-search-list"), CGSize(width: 240, height: 200)), list = try XCTUnwrap(firstScroll(in: moved.runtime.root))
            moved.scroll(list, by: 90)
            XCTAssertEqual(list.scrollOffset.y, 90)
            let search = try open(Self.fixture("rust-page-search-list"), CGSize(width: 240, height: 200))
            XCTAssertEqual(search.renderPasses, 0); XCTAssertNotNil(search.searchField(for: try XCTUnwrap(search.element(id: "query"))))
            XCTAssertEqual(search.element(id: "row3").map { search.rect(of: $0) }, CGRect(x: 0, y: 160, width: 240, height: 40))
            let (bound, _) = try makeHostedView(Self.fixture("rust-page-bound-size"), state: [:], size: view.bounds.size)
            bound.publish("revision", .int(1)); bound.updateNow(); flush(bound)
            XCTAssertEqual(bound.value(of: "seen"), .int(1)); XCTAssertEqual(bound.frame(ofElement: "action")?.width, 76)
            XCTAssertEqual(bound.renderPasses, 0)
            let label = try open("Text(\"hello\")", view.bounds.size)
            XCTAssertEqual(label.rustPage?.isLive, true); XCTAssertNil(label.element(id: "absent"))
            let (rows, _) = try makeHostedView(Self.fixture("rust-page-keyed-buttons"), state: ["rows": .list([])], size: view.bounds.size)
            rows.publish("rows", .list([.record(["id": .int(7), "body": .string("seven")])]))
            rows.updateNow(); XCTAssertNil(rows.element(id: "r0")); XCTAssertTrue(rows.rustDeferredLayout)
            XCTAssertEqual((rows.accessibilityChildren()?.first as? NSAccessibilityElement)?.accessibilityRole(), .button)
            XCTAssertNotNil(rows.element(id: "r7"))
            label.wakeSwiftLayout()
            XCTAssertGreaterThan(label.layoutMeasures, 0); XCTAssertNotNil(view.element(id: "trial")); XCTAssertTrue(view.rustDeferredLayout)
            view.wakeSwiftLayout()
            XCTAssertTrue(try String(contentsOf: url, encoding: .utf8).contains("\t\(#function)\tlayout."))
        }
    }

    func testRustOnlyKeepsPageAfterLayoutAndDrawingRequests() throws {
        try withTrialLog { url in
            let (view, _) = try makeHostedView(#"state w = 30\#nZStack { Rect().fill(.accent).frame(width: w, height: 20).id("probe") }.id("canvas")"#, state: [:], size: CGSize(width: 160, height: 80))
            view.wakeSwiftLayout(id: "probe")
            if ProcessInfo.processInfo.environment["TG_RUST_ONLY"] != "1" { return XCTAssertGreaterThan(view.layoutMeasures, 0) }
            XCTAssertTrue(try String(contentsOf: url, encoding: .utf8).contains("\t\(#function)\tprobe\n"))
            _ = view.layoutPage(in: view.bounds.size)
            view.drawForItself(view.runtime.root)
            view.runtime.set("w", .int(60)); view.setFrameSize(CGSize(width: 180, height: 80)); view.forceUpdate(); flush(view)
            XCTAssertTrue(view.showsRustRows && view.rustDeferredLayout); XCTAssertEqual(view.frame(ofElement: "probe")?.width, 60)
            XCTAssertEqual([view.layoutMeasures, view.renderPasses, view.runtime.stats.evaluations], [0, 0, 0])
        }
    }

    func testBlurCapturesEachPictureOnce() throws {
        try withTrialLog { _ in
            let kept = LoomShaderState.keepsCaptures
            LoomShaderState.keepsCaptures = true
            defer { LoomShaderState.keepsCaptures = kept }
            let images = FakeImageSource()
            let (view, _) = try makeHostedView(Self.fixture("rust-blur-pictures"), state: [:], size: CGSize(width: 100, height: 120), images: images)
            let shaders = pieces(try XCTUnwrap(view.rustPage?.shownContent)).compactMap { ($0 as? LoomLayer)?.shader }
            XCTAssertEqual(shaders.map(\.captures), [1, 1, 1])
            XCTAssertTrue(shaders.allSatisfy { $0.lastCapture.flatMap { NSBitmapImageRep(cgImage: $0).colorAt(x: 4, y: 4) }?.alphaComponent == 1 })
            func deliver(_ name: String, _ image: CGImage?, _ counts: [Int]) {
                images.loads.filter { $0.name == name }.forEach { $0.update(image, false) }
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
                XCTAssertEqual(shaders.map(\.captures), counts)
            }
            deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
            deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
            deliver("peer:1", FakeImageSource.image("second"), [3, 1, 1])
            deliver("peer:2", FakeImageSource.image("mask"), [3, 2, 2])
            deliver("peer:1", nil, [4, 2, 2])
        }
    }

    func testScrollingKeepsTheContentsOfBlurredBadges() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-redraw"), state: [:], size: CGSize(width: 120, height: 180), images: FakeImageSource())
        let root = try XCTUnwrap(view.rustPage?.shownContent), scroll = try XCTUnwrap(view.firstScroll())
        func step(_ y: CGFloat, wait: TimeInterval = 0.016) {
            scrollAndFlush(view, scroll, to: y)
            XCTAssertEqual(view.rustPage?.frame(of: "badge1")?.minY, 60 - y)
            LoomShaders.refresh()
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
        step(12, wait: 0.2)
        let redraws = RedrawCounter(root), draws = LoomShaders.drawCount
        for i in 1...60 { step(12 + CGFloat(min(i, 60 - i)) / 2); redraws.sample(root) }
        XCTAssertEqual(redraws.count, 0); XCTAssertEqual(LoomShaders.drawCount, draws)
        set("tint", .string("#d08020"), in: view)
        step(12, wait: 0.2)
        let recolored = LoomShaders.drawCount
        XCTAssertGreaterThan(recolored, draws)
        set("shift", .int(6), in: view)
        step(12, wait: 0.2)
        XCTAssertGreaterThan(LoomShaders.drawCount, recolored)
    }

    func testRustScrollDeliversCallbacks() throws {
        let (view, _) = try makeHostedView("state y = 0\non liveScroll(phase, offset, id, time) { y = offset }\nScrollView { List { for i in range(200) key i { Text(\"item\").frame(height: 44) } } }", state: [:], size: CGSize(width: 200, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll())
        var seen: [CGFloat] = []
        view.onScroll = { seen.append($0.scrollPosition) }
        view.addScrollObserver { seen.append($0.scrollPosition) }
        view.notifyLiveScroll(scroll, started: true)
        view.scroll(scroll, toOffset: 200, animated: false); flush(view)
        XCTAssertEqual(seen, [200, 200]); XCTAssertEqual(view.runtime.value(of: "y")?.asInt, 200); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testRustRowAppearance() throws {
        let (view, _) = try makeHostedView("state inside = false\nScrollView { List { for i in range(200) key i { Text(\"item\").frame(height: 44).onAppear { if i == 0 { inside = true } }.onDisappear { if i == 0 { inside = false } } } } }", state: [:], size: CGSize(width: 200, height: 120))
        XCTAssertEqual(view.runtime.value(of: "inside"), .bool(true))
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 1800, animated: false); flush(view)
        XCTAssertEqual(view.runtime.value(of: "inside"), .bool(false)); XCTAssertTrue(view.rustDeferredLayout)
    }

    func testRustScrollPlacesOnlyTheVisibleTooltips() throws {
        let source = #"ScrollView { List { for i in range(200) key i { Text("row").frame(height: 40).tooltip("row \(i)") }.rowHeight(40) } }"#
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll())
        for first in [0, 1, 50] {
            scrollAndFlush(view, scroll, to: CGFloat(first * 40))
            XCTAssertEqual(view.tooltipRegions.map(\.text), (first..<first + 3).map { "row \($0)" }); XCTAssertEqual(view.tooltipRegions.map(\.rect.minY), [0, 40, 80])
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testWheelFindsWhatThePageShowsUnderThePointerAfterAScroll() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-wheel-targets"), state: [:], size: CGSize(width: 420, height: 500))
        let page = try XCTUnwrap(view.rustPage), outer = try XCTUnwrap(view.firstScroll())
        func shown(_ offset: CGFloat, _ found: (CGPoint) -> Bool) -> [CGFloat] {
            stride(from: 210, through: 490, by: 40).filter { found(CGPoint(x: 80, y: $0 - offset)) }
        }
        let inner = try XCTUnwrap(page.wheelHit(CGPoint(x: 80, y: 250), horizontal: false, bouncing: false))
        XCTAssertFalse(inner === outer)
        for offset in [CGFloat(0), 80, 120, 0] {
            scrollAndFlush(view, outer, to: offset)
            XCTAssertEqual(shown(offset) { page.wheelHit($0, horizontal: false, bouncing: false) === inner }, [210, 250, 290], "scroll view, \(offset)")
            XCTAssertEqual(shown(offset) { page.target(of: .swipe, at: $0) != nil }, [330], "swipe, \(offset)")
            XCTAssertEqual(shown(offset) { page.segments(at: $0) != nil }, [370], "segments, \(offset)"); XCTAssertEqual(shown(offset) { page.target(of: .scroll, at: $0) != nil }, [410], "handler, \(offset)")
            XCTAssertEqual(shown(offset) { page.blocksWheel($0, paging: false) }, [450], "swallowed, \(offset)")
        }
        XCTAssertTrue(view.rustDeferredLayout)
    }

    func testDropOnScrolledRustRowLeavesSwiftRowsAsleep() throws {
        let (view, window) = try makeHostedView(Self.fixture("rust-page-drop-rows"), state: [:], size: CGSize(width: 200, height: 120))
        scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: 200)
        XCTAssertTrue(view.registeredDraggedTypes.contains(.fileURL))
        let drag = ShieldDraggingInfo(files: ["/tmp/row.txt"], location: view.convert(CGPoint(x: 45, y: 20), to: nil), window: window)
        XCTAssertEqual(view.draggingEntered(drag), .copy); XCTAssertEqual(view.runtime.value(of: "over"), .int(5))
        XCTAssertTrue(view.performDragOperation(drag)); XCTAssertEqual(view.runtime.value(of: "dropped"), .list([.int(5), .string("/tmp/row.txt")]))
        XCTAssertEqual(view.runtime.value(of: "over"), .int(-1)); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testRustPagesLazyRowsOncePerTokenWithoutSwiftRows() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-page-load-more"), state: [:], size: CGSize(width: 200, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(view.value(of: "loads"), .int(0))
        view.set("ready", .bool(true)); view.updateNow(); flush(view)
        XCTAssertTrue(view.rustDeferredLayout)
        let strip = try XCTUnwrap(view.rustPage?.wheelHit(CGPoint(x: 120, y: 45), horizontal: true, bouncing: false))
        XCTAssertEqual(strip.kind, .hscroll)
        let search = try XCTUnwrap(view.searchField(at: CGPoint(x: 60, y: 15)))
        XCTAssertEqual(search.frame.size, CGSize(width: 180, height: 30))
        view.set("query", .string("term")); view.updateNow(); flush(view)
        XCTAssertEqual(search.query, "term")
        scrollAndFlush(view, scroll, to: 3940)
        XCTAssertNil(view.searchField(at: CGPoint(x: 60, y: 15)))
        for count in 1...2 {
            if count == 2 { view.set("token", .int(2)) }
            view.updateNow(); flush(view)
            for _ in 0..<2 { view.rustPage?.sync(.motion); view.rustPage?.flushPendingSync() }
            XCTAssertEqual(view.value(of: "loads"), .int(count)); XCTAssertEqual(view.value(of: "offset")?.asDouble, 3940)
            XCTAssertEqual(view.value(of: "reported")?.asDouble, 3940); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        }
    }

    func testPagesOutOfSightWaitForTheScrollAndCatchUpWhenShown() throws {
        let source = "state rows = 1\nScrollView { List(spacing: 0) { for i in range(rows) key i { Rect().frame(height: 40) }.rowHeight(40) } }"
        let (chat, _) = try makeHostedView(source, state: ["rows": .int(100)], size: CGSize(width: 200, height: 120))
        let (hidden, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let detached = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        hidden.isHidden = true; detached.updateNow()
        let scroll = try XCTUnwrap(chat.firstScroll())
        func turn(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        func waiting(_ view: LoomView) -> Bool { view.hasPendingUpdate }
        chat.scrollMotionStep = true; chat.scroll(scroll, toOffset: 40, animated: false); chat.scrollMotionStep = false
        for view in [chat, hidden, detached] { view.set("rows", .int(200)) }
        turn(0.02)
        XCTAssertFalse(waiting(chat)); XCTAssertTrue(waiting(hidden)); XCTAssertTrue(waiting(detached))
        hidden.isHidden = false
        XCTAssertFalse(waiting(hidden)); XCTAssertTrue(waiting(detached)); XCTAssertEqual(hidden.value(of: "rows"), .int(200))
        turn(0.4)
        XCTAssertFalse(waiting(detached))
        hidden.isHidden = true; hidden.set("rows", .int(300)); turn(0.02)
        XCTAssertFalse(waiting(hidden))
    }

    func testHistoryBatchDuringWheelEvents() throws {
        for mixed in [true, false] {
            let dy: Int32 = mixed ? 14 : 7, start: CGFloat = mixed ? 1100 : 1400
            func record(_ k: Int) -> Value { .record(["k": .int(k), "h": .int(!mixed && k == 110 ? 640 : 38 + k % 5)]) }
            let art = CALayer(), hosted = LoomHostedArtwork(art, playsMedia: false)
            let size = CGSize(width: 240, height: 240)
            let (view, _) = try makeHostedView(Self.fixture("rust-history-batch"), state: ["rows": .list((80..<140).map(record))], size: size, layers: { _ in hosted })
            let pins = LoomView(document: try LoomCompiler.compile(Self.fixture("rust-history-pins")), theme: .light, frame: view.bounds, trust: .app, rendersInitially: false)
            view.addSubview(pins); pins.updateNow(); flush(pins); pins.pinRows(to: view)
            let scroll = try XCTUnwrap(view.firstScroll()), page = try XCTUnwrap(view.rustPage), motion = view.layerScrollMotion
            scrollAndFlush(view, scroll, to: start)
            func pin(_ id: String) throws -> CALayer { try XCTUnwrap(pins.rustPage?.pinnedLayer(of: try XCTUnwrap(pins.element(withId: id)))) }
            let date = try pin("date"), photo = try pin("photo")
            let root = try XCTUnwrap(view.layer), content = try XCTUnwrap(page.shownContent)
            func marker(_ key: Int) throws -> CALayer {
                try XCTUnwrap(pieces(content).first { $0.bounds.width == CGFloat(50 + key) && $0.backgroundColor != nil })
            }
            let row = try marker(110)
            var time = CACurrentMediaTime(), last: CGFloat?
            motion.glide.now = { time }
            view.onScroll = { last = $0.scrollPosition }
            func send(_ dy: Int32, phase: Int64 = 0, momentum: Int64 = 0) {
                time += 1.0 / 120
                view.scrollWheel(with: wheel(dy: dy, phase: phase, momentum: momentum, at: time), at: CGPoint(x: 100, y: 100))
            }
            func check(_ offset: CGFloat, shift: CGFloat, line: UInt = #line) throws {
                flush(view)
                XCTAssertTrue(page.isLive, line: line); XCTAssertEqual(try marker(110), row, line: line); XCTAssertEqual(scroll.scrollPosition, offset + shift, line: line)
                XCTAssertEqual(row.convert(CGPoint.zero, to: root).y, 1200 - offset, line: line)
                if !mixed {
                    XCTAssertEqual(realizedCount(in: view), 0, line: line); XCTAssertEqual(art.convert(CGPoint.zero, to: root).y, 1200 - offset, line: line)
                }
            }
            func publish(_ update: () -> Void) throws {
                let before = Set(pieces(content))
                update()
                view.updateNow(); flush(view)
                pins.updateNow(); flush(pins)
                let after = Set(pieces(content))
                XCTAssertEqual(before.subtracting(after).count, 0); XCTAssertEqual(after.subtracting(before).count, 0)
                XCTAssertEqual(try pin("date"), date); XCTAssertEqual(try pin("photo"), photo); XCTAssertEqual(date.frame.minY, 8)
                XCTAssertEqual(photo.frame.minY, 202)
            }
            for i in 1...7 {
                send(dy, phase: i == 1 ? 1 : 2)
                motion.flush()
                XCTAssertTrue(view.isScrollTouched(scroll))
                let y = start - CGFloat(dy) * CGFloat(i)
                if i == 2 {
                    if mixed { view.animatesEnteringListMoves = true; view.wakeSwiftLayout() }
                    try publish {
                        let ops = (0..<40).map { LoomListOp.insert(at: $0, record: .int((44 << 32) + 40 + $0)) }
                        XCTAssertTrue(view.runtime.applyListOps("rows", ops))
                    }
                }
                if i == 4 {
                    view.setScrollPosition(.init(key: .int(110), offset: 1200 - y), updateImmediately: false)
                    try publish { view.runtime.set("rows", .list((40..<128).map(record))) }
                    view.setScrollPosition(nil)
                }
                if i == 6 { try publish { view.setKeyedListSnapshot("rows", .list((40..<168).map(record))) } }
                try check(y, shift: i < 2 ? 0 : i < 4 ? 1760 : 1600)
                XCTAssertEqual(last, scroll.scrollPosition); XCTAssertEqual(view.runtime.value(of: "seen")?.asDouble, Double(scroll.scrollPosition))
            }
            send(0, phase: 4)
            let plan = try XCTUnwrap(motion.glide.plan)
            for i in 0..<6 {
                send(dy, momentum: i == 0 ? 1 : 2)
                XCTAssertTrue(motion.tickGlide())
                if i == 2 { try publish { view.runtime.set("rows", .list((0..<128).map(record))) } }
                try check(plan.offset(at: time) - 1600, shift: i < 2 ? 1600 : 3200)
            }
            send(0, momentum: 3)
            motion.stopGlide(touching: true)
            view.animatesEnteringListMoves = false
            view.runtime.set("rows", .list((80..<140).map(record)))
            view.updateNow(); flush(view); motion.place(scroll, -24); flush(view)
            let top = try marker(80)
            view.runtime.set("rows", .list((40..<128).map(record)))
            view.updateNow(); flush(view)
            XCTAssertEqual(scroll.scrollPosition, 1576); XCTAssertEqual(top.convert(CGPoint.zero, to: root).y, 24)
            XCTAssertEqual(try XCTUnwrap(page.firstVisibleRow()).place, 24)
        }
    }

    func testHistoryBatchInChatList() throws {
        func record(_ key: Int) -> Value { .record(["id": .string("r\(key)"), "k": .int(key), "h": .int(38 + key % 5)]) }
        func snapshot(_ rest: Range<Int>) -> Value {
            .record(["head": .list([record(200)]), "pinned": .list([record(201)]), "rest": .list(rest.map(record))])
        }
        for mixed in [false, true] {
            let (view, _) = try makeHostedView(Self.fixture("rust-chat-list-batch"), state: ["rows": snapshot(40..<100)], size: CGSize(width: 240, height: 240))
            let scroll = try XCTUnwrap(view.firstScroll()), content = try XCTUnwrap(view.rustPage?.shownContent)
            scrollAndFlush(view, scroll, to: 1180)
            if mixed { view.animatesEnteringListMoves = true; view.wakeSwiftLayout() }
            let row = try XCTUnwrap(pieces(content).first { $0.bounds.width == 120 && $0.backgroundColor != nil })
            func top() -> CGFloat { row.convert(CGPoint.zero, to: view.layer).y }
            let start = top()
            var reports: [CGFloat] = []
            view.onScroll = { reports.append($0.scrollPosition) }
            for frame in 1...6 {
                try sendWheel(view, 7, phase: frame == 1 ? 1 : 2)
                view.layerScrollMotion.flush()
                let before = Set(pieces(content))
                reports.removeAll()
                if frame == 2 { XCTAssertTrue(view.applyListOps("rows", field: "rest", (0..<40).map { .insert(at: $0, record: record($0)) })) }
                if frame == 4 { view.setKeyedListSnapshot("rows", snapshot(0..<140)) }
                view.updateNow(); flush(view)
                if frame == 2 { XCTAssertEqual(reports, [scroll.scrollPosition]) }
                XCTAssertEqual(view.runtime.value(of: "seen")?.asDouble, Double(scroll.scrollPosition)); XCTAssertEqual(top(), start + CGFloat(frame * 7))
                if frame == 2 || frame == 4 { XCTAssertEqual(before, Set(pieces(content))) }
            }
            try sendWheel(view, 0, phase: 4)
        }
    }

    func testABottomSpacerSlidesTheDrawnRowsWithoutWakingSwift() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-bottom-spacer"), state: [:], size: CGSize(width: 300, height: 400))
        let scroll = try XCTUnwrap(view.firstScroll()), motion = LoomRowMotion(policy: .init(document: view.runtime.document))
        let pins = LoomView(document: try LoomCompiler.compile(Self.fixture("rust-spacer-pins")), frame: view.bounds, trust: .app, rendersInitially: false)
        view.addSubview(pins); pins.updateNow(); flush(pins); pins.pinRows(to: view); flush(pins)
        let photo = try XCTUnwrap(pins.rustPage?.layers(id: "p3").first)
        let header = try XCTUnwrap(pins.rustPage?.layers(id: "title").first)
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        pins.holdRowPins()
        motion.begin(view: view, rows: { [:] })
        view.setScrollPosition(.init(key: .int(35), offset: 30), updateImmediately: false)
        XCTAssertTrue(view.runtime.applyListOps("rows", [.update(key: .int(40), record: LoomTableRow.spacer(height: 120, key: 40), at: 40)]))
        view.updateNow()
        view.setScrollPosition(nil)
        motion.end(.init(slides: true), view: view, rows: { [:] })
        pins.releaseRowPins(motion.policy)
        view.notePinnedRowsRendered()
        let last = view.scrollContentLayers(of: scroll).max { $0.frame.maxY < $1.frame.maxY }
        let slide = last?.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation
        XCTAssertEqual((slide?.fromValue as? NSValue)?.pointValue.y, 70); XCTAssertEqual(realizedCount(in: view), 0)
        XCTAssertEqual(LoomLayerPresentation.geometry(of: photo).position.y - photo.position.y, 70, accuracy: 0.25)
        XCTAssertTrue(pins.rustPage?.layers(id: "title").first === header)
        XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: header, in: XCTUnwrap(pins.layer))).minY, 30, accuracy: 0.25)
        motion.begin(view: view, removing: [38], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(38), at: 38)]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [38]), view: view, rows: { [:] })
        let remaining = try XCTUnwrap(view.attachmentLayers(id: "r39").first)
        XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: remaining, in: XCTUnwrap(view.layer))).minY, 300, accuracy: 0.25)
        XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testSnapshotOfOffsetContentBelowTheFirstRow() throws {
        let (view, _) = try makeHostedView("VStack(spacing: 0) { Spacer().frame(height: 200)\nRect().background(\"#ff0000\").frame(width: 90, height: 30).offset(x: 45, y: 4).id(\"piece\") }", state: [:], size: CGSize(width: 300, height: 240))
        let layer = try XCTUnwrap(view.attachmentLayers(id: "piece").first)
        let pixels = NSBitmapImageRep(cgImage: try XCTUnwrap(LoomLayerSnapshot.image(of: layer)))
        XCTAssertEqual(pixels.colorAt(x: pixels.pixelsWide / 2, y: pixels.pixelsHigh / 2)?.alphaComponent, 1)
    }

    func testHeldRustRowSurvivesPrependsAndReleaseBeforeCommit() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-held-row"), state: [:], size: CGSize(width: 200, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.setScrollPosition(.init(key: .int(24), offset: 12)); XCTAssertEqual(scroll.scrollPosition, 948)
        view.setScrollPosition(.init(key: .int(80), offset: 30), updateImmediately: false)
        view.updateNow(); view.setScrollPosition(nil); XCTAssertEqual(scroll.scrollPosition, 3170)
        view.scroll(scroll, toOffset: 0, position: .init(key: .int(20), offset: 10), animated: false)
        XCTAssertEqual(scroll.scrollPosition, 790)
        scrollAndFlush(view, scroll, to: 410)
        view.setScrollPosition(.init(key: .int(10), offset: -10), updateImmediately: false)
        view.set("rows", .list((-2..<100).map(Value.int)))
        view.updateNow()
        view.setScrollPosition(nil)
        flush(view)
        XCTAssertEqual(scroll.scrollOffset.y, 490); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        scrollAndFlush(view, scroll, to: 100)
        XCTAssertEqual(scroll.scrollOffset.y, 100)
    }

    func testLookingForARowThatIsNotBuiltLeavesThePageInRust() throws {
        for offset in [5.0, 410, 2000] {
            func open() throws -> LoomView {
                let (view, _) = try makeHostedView(Self.fixture("rust-named-rows"), state: [:], size: CGSize(width: 200, height: 120))
                scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: offset)
                return view
            }
            let (reference, page) = (try open(), try open())
            reference.wakeSwiftLayout()
            let absent = (0..<100).filter { page.rustPage?.excludesElement("r\($0)", built: true) == true }
            XCTAssertGreaterThan(absent.count, 90)
            for row in absent { XCTAssertNil(page.element(id: "r\(row)")) }
            XCTAssertTrue(page.rustDeferredLayout, "\(offset)")
            for row in 0..<100 { XCTAssertEqual(page.element(id: "r\(row)")?.frame, reference.element(id: "r\(row)")?.frame, "\(offset) \(row)") }
        }
    }

    func testConditionalMediaOnlyNeedsAHostWhenItsRustRowAppears() throws {
        let source = "state ready = false\nstate shown = false\nstate dimmed = true\nScrollView { List(spacing: 0) { for i in range(200) key i { ZStack { if shown && i == 5 { Media(ready ? \"test\" : \"next\").frame(width: 70, height: 30).opacity(ready ? 1 : 0.5).id(\"slot\") } }.opacity(ready || !dimmed ? 1 : 0.5).frame(height: 40).fillWidth() }.rowHeight(40) } }"
        var available = true, ready: Value?
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120), media: { _, _ in available ? EmptyControl(layerBacked: true, followsOpacity: true) : nil })
        view.onUpdate = { [weak view] _ in ready = view?.value(of: "ready") }
        view.set("ready", .bool(true)); view.updateNow(); flush(view)
        XCTAssertEqual(ready, .bool(true))
        let scroll = try XCTUnwrap(view.firstScroll()); scrollAndFlush(view, scroll, to: 200)
        XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        set("shown", .bool(true), in: view)
        XCTAssertEqual(view.natives.values.first?.view.frame.size, CGSize(width: 70, height: 30)); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        let control = try XCTUnwrap(view.natives.values.first), slot = try XCTUnwrap(view.element(id: "slot"))
        view.publish("ready", .bool(false)); view.updateNow(); flush(view)
        XCTAssertTrue(view.natives.values.first === control); XCTAssertEqual(view.controlElements.values.first?.style.image, "next")
        XCTAssertTrue(view.nativeView(for: slot) === control.view)
        XCTAssertEqual(control.view.layer?.opacity, 0.25)
        set("dimmed", .bool(false), in: view)
        XCTAssertTrue(view.natives.values.first === control)
        XCTAssertEqual(control.view.layer?.opacity, 0.5)
        scrollAndFlush(view, scroll, to: 180)
        XCTAssertEqual(view.natives.values.first?.view.frame.minY, 25); XCTAssertEqual(realizedCount(in: view), 0)
        set("shown", .bool(false), in: view); XCTAssertTrue(view.natives.isEmpty); XCTAssertNil(view.nativeView(for: slot))
        view.updateNow(); flush(view); XCTAssertTrue(view.rustDeferredLayout)
        available = false; set("shown", .bool(true), in: view); XCTAssertTrue(view.natives.isEmpty)
        available = true; view.updateNow(); flush(view)
        XCTAssertEqual(view.natives.values.first?.view.frame.minY, 25)
    }

    func testPinnedOverlayUsesRustRowGeometryWithoutRealizingTheList() throws {
        let size = CGSize(width: 200, height: 160)
        let (list, _) = try makeHostedView("state rows = range(200)\nScrollView { List(spacing: 0) { for i in rows key i { Rect().frame(height: 30 + i % 3) }.rowHeight(30 + i % 3) } }", state: [:], size: size)
        let (pins, _) = try makeHostedView(Self.fixture("rust-page-row-pins"), state: [:], size: size)
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        scrollAndFlush(list, scroll, to: 320)
        let date = try XCTUnwrap(pins.element(withId: "d1"))
        XCTAssertEqual(try XCTUnwrap(pins.rustPage?.pinnedLayer(of: date)).frame.minY, 8); XCTAssertTrue(list.rustDeferredLayout); XCTAssertEqual(realizedCount(in: list), 0)
    }

    func testScrollMovesOnlyTheListAndTheParentOfRestingPins() throws {
        let rows = try LoomCompiler.compile("ScrollView { List(spacing: 0) { for i in range(40) key i { Rect().background(.accent).frame(height: 50) }.rowHeight(50) } }")
        let list = LoomView(document: rows, frame: CGRect(x: 0, y: 0, width: 360, height: 360), trust: .app, rendersInitially: false), images = FakeImageSource()
        windows.append(makeWindow(list)); list.updateNow(); flush(list)
        let pins = LoomView(document: try LoomCompiler.compile(Self.fixture("row-pin-redraw")), frame: list.bounds, images: images, trust: .app, rendersInitially: false)
        list.addSubview(pins); pins.updateNow(); flush(pins); pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll()), root = try XCTUnwrap(list.layer)
        scrollAndFlush(list, scroll, to: 80)
        let photo = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: try XCTUnwrap(pins.element(withId: "p0"))))
        let layers = pieces(root), redraws = RedrawCounter(root)
        var changed = Set<CALayer>()
        let watches = layers.flatMap { layer in [layer.observe(\.sublayerTransform) { l, _ in changed.insert(l) }, layer.observe(\.transform) { l, _ in changed.insert(l) }, layer.observe(\.bounds) { l, _ in changed.insert(l) }] }
        for y in 81...140 {
            changed.removeAll(); scrollAndFlush(list, scroll, to: CGFloat(y)); redraws.sample(root)
            XCTAssertEqual(photo.convert(photo.bounds, to: root), CGRect(x: 12, y: 210 - y, width: 36, height: 36))
            XCTAssertEqual(changed.count, 2); XCTAssertTrue(changed.contains(try XCTUnwrap(photo.superlayer))); XCTAssertFalse(changed.contains(photo))
            XCTAssertEqual(pieces(root), layers); XCTAssertEqual(redraws.count, 0)
        }
        var opened: [Value] = []
        pins.onEmit = { name, args in if name == "openAuthor" { opened += args } }
        for i in 0...1 {
            let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: try XCTUnwrap(pins.element(withId: "p\(i)"))))
            let frame = layer.convert(layer.bounds, to: pins.layer)
            try click(pins, CGPoint(x: frame.midX, y: frame.midY))
        }
        XCTAssertEqual(opened, [.int(0), .int(1)])
        withExtendedLifetime(watches) {}
    }

    func testPinnedMediaLayerFling() throws {
        let size = CGSize(width: 200, height: 300)
        let (list, _) = try makeHostedView(##"ScrollView { List(spacing: 0) { for i in range(30) key i { Rect().fill("#202020").frame(height: 50).fillWidth().id("r\(i)") }.rowHeight(50) } }.fillWidth().fillHeight()"##, state: [:], size: size)
        let movies = (0..<6).map { LoomHostedArtwork(SimpleLayer(), visibleAncestor: "pin:\($0)") }
        let editor = EmptyControl()
        let pins = LoomView(document: try LoomCompiler.compile(Self.fixture("media-layer-pinned")), frame: CGRect(origin: .zero, size: size), media: { e, _ in
            e.style.image == "composer:field" ? editor : nil
        }, layers: { e in
            e.style.image.hasPrefix("layer:movie:") ? Int(e.style.image.suffix(1)).map { movies[$0] } : nil
        }, trust: .app, rendersInitially: false)
        pins.backgroundToken = "clear"
        list.addSubview(pins); pins.updateNow(); flush(pins); pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll()), motion = list.layerScrollMotion
        let root = try XCTUnwrap(list.layer)
        func fills(_ layer: CALayer) -> [CALayer] {
            (layer.backgroundColor == nil ? [] : [layer]) + (layer.sublayers ?? []).flatMap(fills)
        }
        func y(_ layer: CALayer) -> CGFloat { layer.convert(CGPoint.zero, to: root).y }
        var time = CACurrentMediaTime()
        motion.glide.now = { time }
        XCTAssertTrue(motion.startPhysicsGlide(scroll, velocity: 2600))
        defer { motion.stopGlide(touching: true) }
        for frame in 1...60 {
            time += 1.0 / 120
            XCTAssertTrue(motion.tickGlide())
            if frame == 10 || frame == 30 { for movie in movies { movie.layer.backgroundColor = frame == 10 ? NSColor.red.cgColor : nil } }
            if frame == 40 { pins.publish("video", .bool(false)); pins.updateNow(); flush(pins) }
            let pixels = try picture(list)
            XCTAssertTrue(pins.rustDeferredLayout && list.rustDeferredLayout)
            guard pins.renderer.controls.values.map(\.style.image) == ["composer:field"] else { return XCTFail("Layer-backed movies were placed as native controls") }
            pins.renderer.updateInlinePlayback(visible: pins.bounds, attachedViewport: pins.bounds)
            let index = Int(scroll.scrollPosition / 50) + 1
            let bubbles = fills(try XCTUnwrap(list.rustPage?.shownContent)).filter { $0.bounds.height == 50 }
            let bubble = try XCTUnwrap(bubbles.first { abs(y($0) - CGFloat(index * 50) + scroll.scrollPosition) < 1 }, "rows \(bubbles.map(y))")
            let pictures = fills(try XCTUnwrap(pins.rustPage?.shownContent)).filter { $0.backgroundColor?.components == [0, 1, 0, 1] }.sorted { y($0) < y($1) }
            guard pictures.count == movies.count else { return XCTFail("Expected six still pictures, got \(pictures.count)") }
            for (i, picture) in pictures.enumerated() {
                let video = movies[i].layer
                XCTAssertEqual(video.isDescendant(of: root), frame < 40)
                if frame >= 40 { XCTAssertFalse(movies[i].isPlayable) }
                let clip = try XCTUnwrap(sequence(first: picture, next: \.superlayer).first { $0.masksToBounds && $0.cornerRadius == 18 })
                for presented in list.layer?.presentation() == nil ? [false] : [false, true] {
                    func origin(_ layer: CALayer) throws -> CGPoint {
                        let shown = try XCTUnwrap(presented ? layer.presentation() : layer, "frame \(frame), run \(i), \(layer)")
                        return shown.convert(.zero as CGPoint, to: presented ? list.layer?.presentation() : list.layer)
                    }
                    let mask = try XCTUnwrap(presented ? clip.presentation() : clip)
                    let image = try XCTUnwrap(presented ? picture.presentation() : picture)
                    XCTAssertTrue(mask.masksToBounds && mask.cornerRadius == 18 && mask.bounds.size == CGSize(width: 36, height: 36))
                    XCTAssertTrue(!image.isHidden && image.opacity > 0 && (image.backgroundColor?.alpha ?? 0) > 0)
                    let offset = CGFloat(index * 50) - (try origin(bubble)).y
                    let top = max(CGFloat(i * 250) - offset, min(CGFloat(i * 250 + 210) - offset, size.height - 8 - 36))
                    XCTAssertEqual(try origin(picture).y, top, "frame \(frame), run \(i)")
                    if !presented && top >= 0 && top + 36 <= size.height {
                        let center = try XCTUnwrap(pixels.colorAt(x: 18, y: Int(top + 18))?.usingColorSpace(.sRGB))
                        let corner = try XCTUnwrap(pixels.colorAt(x: 2, y: Int(top + 2))?.usingColorSpace(.sRGB))
                        let red = center.redComponent - center.greenComponent
                        XCTAssertGreaterThan((10..<30).contains(frame) ? red : -red, 0.8, "frame \(frame), center \(center)")
                        XCTAssertLessThan(abs(corner.redComponent - corner.greenComponent), 0.1, "frame \(frame), corner \(corner)")
                    }
                    if frame < 40 {
                        if !presented { XCTAssertEqual(movies[i].isPlayable, top < size.height && top > -36) }
                        XCTAssertTrue(video.isDescendant(of: clip)); XCTAssertEqual(try origin(video), try origin(picture))
                    }
                }
            }
        }
    }

    func testPinnedLivePhotosAndTheEditorKeepTheirPageInRust() throws {
        let size = CGSize(width: 200, height: 160)
        let make = { [self] (rust: Bool) throws -> (LoomView, LoomView, [String: LoomViewSlot]) in
            LoomRustPage.isOn = rust
            let slots = try ["live:0", "live:10", "live:30", "composer:field"].reduce(into: [String: LoomViewSlot]()) {
                $0[$1] = LoomViewSlot(LoomView(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))
            }
            let (list, _) = try makeHostedView("ScrollView { List(spacing: 0) { for i in range(200) key i { Rect().frame(height: 30 + i % 3) }.rowHeight(30 + i % 3) } }", state: [:], size: size)
            let (page, _) = try makeHostedView(Self.fixture("media-slot-pinned"), state: [:], size: size, media: { e, _ in slots[e.style.image] })
            page.pinRows(to: list)
            return (list, page, slots)
        }
        let (rows, page, actual) = try make(true)
        let pinned: [[String: CGRect]] = try swiftDrawing("pinned")
        XCTAssertEqual(pinned.count, 60)
        for step in 0..<60 {
            let lift = step / 20 * 7
            if step % 20 == 0 { page.publish("lift", .int(lift)); page.updateNow() }
            scrollAndFlush(rows, try XCTUnwrap(rows.firstScroll()), to: CGFloat(step * 31)); flush(page)
            XCTAssertEqual(actual.mapValues { $0.view.frame }, pinned[step], "at \(step * 31)")
            XCTAssertEqual(actual["composer:field"]?.view.frame.minY, CGFloat(120 - lift))
        }
        XCTAssertGreaterThan(Set(actual.values.map(\.view.frame.minY)).count, 2); XCTAssertTrue(page.rustDeferredLayout)
        XCTAssertEqual(page.layoutMeasures, 0); XCTAssertEqual(page.renderPasses, 0)
    }

    func testSlotsInScrollsAndClipsStayWithRust() throws {
        let frames: [[CGRect]] = try swiftDrawing("clip-frames"), hitsByStep: [[String?]] = try swiftDrawing("clip-hits")
        let shown = try picturesFromSwift("clip")
        try withPageDisplay(trial: true) { rust in
            let slots = try ["card", "plain", "fixed", "over"].map { ($0, LoomViewSlot(LoomView(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))) }
            let (view, window) = try makeHostedView(Self.fixture("media-slot-clipped"), state: [:], size: CGSize(width: 200, height: 160), media: { e, _ in slots.first { $0.0 == e.style.image }?.1 })
            for (step, offset) in [0, 15, 60, 118, 7].enumerated() {
                view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: CGFloat(offset), animated: false); flush(view)
                let hits = [CGPoint(x: 23, y: 62), CGPoint(x: 60, y: 90), CGPoint(x: 60, y: 10), CGPoint(x: 130, y: 90), CGPoint(x: 12, y: 153), CGPoint(x: 188, y: 8), CGPoint(x: 20, y: 143), CGPoint(x: 40, y: 143)].map { point in
                    let hit = window.contentView?.superview?.hitTest(view.convert(point, to: nil)); return slots.first { $0.1.view === hit }?.0
                }
                let now = (slots.map { view.convert($0.1.view.bounds, from: $0.1.view) }, hits, try picture(view))
                XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.layoutMeasures, 0)
                XCTAssertEqual(now.0[2], CGRect(x: 180, y: 2, width: 18, height: 18))
                XCTAssertEqual(now.0, frames[step], "\(offset)"); XCTAssertEqual(now.1, hitsByStep[step], "\(offset)")
                XCTAssertLessThan(try differing(now.2, shown[step]), 12, "\(offset)")
            }
        }
    }

    func testADividerIsDraggedByRust() throws {
        for wakes in [false, true] {
            var values: [[Value?]] = []
            try forEachDisplay { rust in
                let trial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = rust; defer { LoomSwiftTrial.enabled = trial }
                let (view, _) = try makeHostedView(Self.fixture("divider-drag"), state: [:], size: CGSize(width: 240, height: 80)); values.append([])
                for (type, x) in [(.leftMouseDown, 104), (.leftMouseDragged, 105), (.leftMouseDragged, 134), (.leftMouseDragged, 230), (.leftMouseDragged, 150), (.leftMouseUp, 152), (.leftMouseDown, 150), (.leftMouseUp, 150)] as [(NSEvent.EventType, CGFloat)] {
                    if wakes, x == 230 { view.wakeSwiftLayout() }
                    try mouse(view, type, x, 40); view.updateNow(); flush(view)
                    values[values.count - 1] += ["side", "taps", "ends"].map { view.value(of: $0) }
                }
                XCTAssertEqual(view.layoutMeasures == 0 && view.renderPasses == 0, rust)
            }
            XCTAssertEqual(values[0].map { String(describing: $0) }, try swiftDrawing(nextSample()))
            XCTAssertEqual(try XCTUnwrap(values.last).suffix(3), [.double(148), .int(1), .int(1)])
        }
        try checkSameAsSwift(Self.fixture("divider-drag"), size: CGSize(width: 240, height: 80), [("held", true, { for (type, x) in [(.leftMouseDown, 104), (.leftMouseDragged, 150)] as [(NSEvent.EventType, CGFloat)] { try self.mouse($0, type, x, 40) } })])
    }

    func testTheHostTakesARightClickWithoutSwiftLayout() throws {
        try withTrialLog { _ in
            let (view, _) = try makeHostedView("state n = 0\nRect().fillWidth().fillHeight().onMenu { n = n + 1 }", state: [:], size: CGSize(width: 100, height: 100))
            var takes = true; view.onHostSecondaryPointer = { _, _ in takes }
            for expected in [0, 1] { view.rightMouseDown(with: event(view, .rightMouseDown, CGPoint(x: 50, y: 50))); XCTAssertEqual(view.value(of: "n"), .int(expected)); takes = false }
            XCTAssertEqual(view.layoutMeasures, 0)
        }
    }

    func testTokensAndASearchFieldAreEditedOnTheRustPage() throws {
        var values: [[Value?]] = [], pictures: [[NSBitmapImageRep]] = []
        try withPageDisplay(trial: true) { rust in
            let (view, _) = try makeHostedView(Self.fixture("token-field"), state: [:], size: CGSize(width: 260, height: 160))
            var seen: [Value?] = [], shown = [try picture(view)]
            func note() throws { view.updateNow(); flush(view); RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.6)); view.updateNow(); flush(view); seen += ["q", "removed", "count"].map { view.value(of: $0) }; shown.append(try picture(view)) }
            let tokens = try XCTUnwrap(view.natives.values.compactMap { ($0 as? LoomTokenFieldControl)?.field }.first), host = try XCTUnwrap(tokens.input.superview), bob = try XCTUnwrap(tokens.rect(forToken: 2))
            let cross = view.convert(CGPoint(x: tokens.frame.minX + bob.maxX - 12, y: tokens.frame.minY + bob.midY), from: host)
            try mouse(view, .leftMouseDown, cross.x, cross.y); try mouse(view, .leftMouseUp, cross.x, cross.y); try note()
            tokens.input.insertText("ab", replacementRange: tokens.input.selectedRange()); try note()
            view.publish("more", .bool(true)); try note()
            if rust { XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.layoutMeasures, 0) }
            seen += try ["tokens", "find"].map { .double(view.rect(of: try XCTUnwrap(view.element(id: $0))).width) }; XCTAssertEqual(seen.suffix(2), [.double(244), .double(244)]); try note()
            values.append(seen); pictures.append(shown)
        }
        XCTAssertEqual(values[0].map { String(describing: $0) }, try swiftDrawing(nextSample()))
        XCTAssertEqual(try XCTUnwrap(values.last).prefix(4), [.string(""), .int(2), .int(1), .string("ab")])
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, pictures[0].count)
        for (index, pair) in zip(expected, pictures[0]).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)") }
    }

    func testAFieldIsMadeOnceAndFoundUnderThePointerAfterOpening() throws {
        try withPageDisplay(trial: true) { rust in
            let view = LoomView(document: try LoomCompiler.compile(TokenFieldTests.source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 400, height: 200), trust: .app), window = makeWindow(frame: view.frame)
            window.contentView = view; defer { window.close() }
            view.updateNow()
            let fields = view.natives.values.compactMap { ($0 as? LoomTokenFieldControl)?.field }, field = try XCTUnwrap(fields.first)
            XCTAssertEqual(fields.count, 1); XCTAssertTrue(view.tokenField(at: CGPoint(x: field.frame.minX + 20, y: field.frame.minY + 20)) === field); XCTAssertTrue(field.layer.superlayer is FieldLayer || !rust); XCTAssertNotNil(field.layer.superlayer)
        }
    }

    func testSlotsUnderAPathADisabledPanelAndEachOtherLookAsInSwift() throws {
        var pictures: [[NSBitmapImageRep]] = []
        try withPageDisplay(trial: true) { _ in
            pictures.append(try ["ZStack { Media(\"#ff0000\").frame(width: 80, height: 80) }.clip().mask(path: \"M40 0L80 80L0 80Z\")",
                                 "ZStack { Media(\"#ff0000\").frame(width: 80, height: 60) }.disabled(true)",
                                 "ZStack { for c in [\"#ff0000\", \"#00ff00\", \"#0000ff\", \"#ffff00\"] { Media(c).frame(width: c == \"#ff0000\" ? 80 : c == \"#00ff00\" ? 60 : c == \"#0000ff\" ? 40 : 20, height: 60) } }"].map { source in
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 100), media: { e, _ in
                    LoomViewSlot(LoomView(document: try! LoomCompiler.compile("Rect().fill(\"\(e.style.image)\").fillWidth().fillHeight()"), frame: .zero, trust: .app))
                })
                for _ in 0 ..< 2 { view.updateNow(); flush(view) }
                XCTAssertTrue(view.rustDeferredLayout)
                return try picture(view)
            })
        }
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, pictures[0].count)
        for (index, pair) in zip(expected, pictures[0]).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)"); XCTAssertGreaterThan(try differing(pair.0, pictures[0][(index + 1) % 3]), 100) }
    }

    func testAViewOfTheAppTakesItsOwnOpacityOnceAsInSwift() throws {
        final class Icon: EmptyControl { override func update(_ element: Element, theme: LoomTheme, animated: Bool) { view.alphaValue = element.style.opacity } }
        let source = "state volume = 1.0\nZStack { ZStack { Media(\"on\").opacity(volume > 0 ? 1 : 0)\nMedia(\"off\").opacity(volume > 0 ? 0 : 1) }.opacity(0.5) }.frame(width: 60, height: 60)"
        try withPageDisplay(trial: true) { rust in
            for follows in [false, true] {
                let icons = ["on", "off"].map { ($0, Icon(layerBacked: true, followsOpacity: follows)) }
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 60, height: 60), media: { e, _ in icons.first { $0.0 == e.style.image }?.1 })
                for volume in [1.0, 0, 1] {
                    view.publish("volume", .double(volume)); view.updateNow(); flush(view); XCTAssertEqual(view.rustDeferredLayout, rust)
                    XCTAssertEqual(icons.map { $0.1.view.layer?.opacity }, [volume, 1 - volume].map { Float($0 * (follows ? 0.5 : 1)) }, "rust \(rust) \(follows) \(volume)")
                }
            }
        }
    }

    func testSlotsInAPagerMoveWithItsPages() throws {
        try withPageDisplay(trial: true) { rust in
            let slots = try ["one", "two"].map { ($0, LoomViewSlot(LoomView(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app))) }
            let source = "state page = 0\nZStack { Pager(selection: $page) { for tab in [\"one\", \"two\"] key tab { Media(tab).fillWidth().fillHeight().id(\"page.\" + tab) } }.fillWidth().fillHeight()\nMedia(\"\").frame(width: 10, height: 10) }.fillWidth().fillHeight()"
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120), media: { e, _ in slots.first { $0.0 == e.style.image }?.1 })
            func place(_ slot: Int) -> CGRect? { let shown = slots[slot].1.view; return shown.window == nil ? nil : view.convert(shown.bounds, from: shown) }
            for page in [0, 1, 0] {
                view.publish("page", .int(page)); view.updateNow(); flush(view)
                var way: [CGFloat] = []
                for _ in 0 ..< 60 where !rust || way.last != 0 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)); view.updateNow(); flush(view); way.append(place(page)?.minX ?? .infinity) }
                XCTAssertEqual(place(page), CGRect(x: 0, y: 0, width: 200, height: 120)); XCTAssertNotEqual(place(1 - page)?.minX, 0)
                if rust, way.count > 1 { XCTAssertTrue(way.contains { abs($0) > 0 && abs($0) < 200 }) }
            }
            if rust { XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.layoutMeasures, 0) }
        }
    }

    func testAStripScrolledSidewaysTakesTheClick() throws {
        try withPageDisplay(Self.fixture("click-in-scrolled-strip"), state: [:], size: CGSize(width: 200, height: 160)) { view, rust in
            let at = CGPoint(x: 100, y: 50)
            for (dx, tile) in [(Int32(0), 2), (-40, 2), (-60, 4), (-400, 12)] {
                view.scrollWheel(with: wheel(dx: dx), at: at); flush(view)
                view.mouseDown(with: event(view, .leftMouseDown, at)); view.mouseUp(with: event(view, .leftMouseUp, at, pressure: 0)); view.updateNow()
                XCTAssertEqual(view.value(of: "picked"), .int(tile), "rust \(rust) \(dx)")
            }
        }
    }

    func testAPluginThatOnlyListensLeavesTheListWithRustUntilItTakesAPress() throws {
        final class Listener: LoomViewPlugin {
            var renders = 0, scrolls = 0, moves = 0, holds = false
            func mouseMoved(_ view: LoomView, at point: CGPoint?) { if point != nil { moves += 1 } }
            func wantsPress(_ view: LoomView, at point: CGPoint) -> Bool { view.hitID(at: point) { $0.hasPrefix("avatar-") } != nil }
            var blocksScrollFastPath: Bool { holds }
            func detach(_ view: LoomView) {}
            func didRender(_ view: LoomView) { renders += 1 }
            func didScroll(_ view: LoomView, _ scroll: Element) { scrolls += 1 }
        }
        let (view, _) = try makeHostedView(#"state count = 200\#nScrollView { List(spacing: 0) { for i in range(count) key i { Rect().frame(height: 40).id("row\(i)") }.rowHeight(40) } }"#, state: [:], size: CGSize(width: 200, height: 160))
        let listener = Listener()
        view.plugins = [listener]
        view.publish("count", .int(300)); view.updateNow(); flush(view)
        XCTAssertEqual(listener.renders, 1)
        scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: 900)
        XCTAssertEqual(listener.scrolls, 1)
        XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.layoutMeasures, 0); XCTAssertEqual(realizedCount(in: view), 0)
        let frame = try XCTUnwrap(view.rustPage?.frame(of: "row23"))
        try mouse(view, .mouseMoved, frame.midX, frame.midY)
        XCTAssertEqual(listener.moves, 1); XCTAssertEqual(view.layoutMeasures, 0); XCTAssertEqual(realizedCount(in: view), 0)
        try click(view, CGPoint(x: frame.midX, y: frame.midY))
        XCTAssertEqual(view.layoutMeasures, 0); XCTAssertEqual(realizedCount(in: view), 0)
        listener.holds = true
        view.publish("count", .int(400)); view.updateNow(); flush(view)
        XCTAssertFalse(view.rustDeferredLayout); XCTAssertEqual(listener.renders, 2)
    }

    func testLivePageOwnsLazyRowResourceLifetimes() throws {
        let functions = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k"], kind: .pure, access: .app, summary: "")])])
        var active: [Value: LoomLazyRowLifetime] = [:], prepared = Set<LoomLazyRowLifetime>(), retired = Set<LoomLazyRowLifetime>()
        functions.implement("app.rowData") { args in
            XCTAssertNotNil(active[args[0]])
            return .string(args[0].text)
        }
        let source = "import app\nstate rows = []\nScrollView { List(spacing: 0) { for r in rows key r { Text(app.rowData(r)).frame(height: 40) }.rowHeight(40) } }"
        let frame = CGRect(x: 0, y: 0, width: 200, height: 160)
        var context = LoomUIContext(theme: .light, localize: { $0 }); context.libraries = functions
        let view = LoomView(document: try LoomCompiler.compile(source, libraries: functions), theme: .light, initialState: ["rows": .list((0..<200).map(Value.int))], frame: frame, native: context, trust: .app, rendersInitially: false)
        XCTAssertTrue(view.bindLazyRowResources(to: try XCTUnwrap(view.runtime.lazyForEaches.first), prepare: { life, item in
            XCTAssertEqual(life.key, item); XCTAssertTrue(prepared.insert(life).inserted); active[item] = life
        }, retire: { life in
            XCTAssertTrue(retired.insert(life).inserted); if active[life.key] === life { active[life.key] = nil }
        }))
        let window = makeWindow(view); windows.append(window); window.orderFrontRegardless()
        view.updateNow(); flush(view)
        XCTAssertNotNil(active[.int(0)])
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 4000, animated: false); flush(view)
        XCTAssertNotNil(active[.int(100)]); XCTAssertNil(active[.int(0)]); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        XCTAssertFalse(retired.isEmpty); XCTAssertLessThan(active.count, 40)
    }

    func testRustOpeningPlacesTheScrollWithoutRunningSwiftLayout() throws {
        try withTrialLog { url in
            let (view, _) = try makeHostedView("ScrollView { List(spacing: 0) { for i in range(200) key i { Rect().frame(height: 40).id(\"row\" + str(i)) }.rowHeight(40) } }", state: [:], size: CGSize(width: 200, height: 120))
            let scroll = try XCTUnwrap(view.firstScroll())
            XCTAssertEqual(scroll.contentSize.height, 8000)
            scrollAndFlush(view, scroll, to: 200)
            XCTAssertEqual(view.rustPage?.firstVisibleRow()?.index, 5); XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tlayout."))
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testRaisedRustPlanePlacesTheDropShieldFromItsLiveFrame() throws {
        let source = "state visible = true\nstate payload = []\nZStack(alignment: .topLeading) { Rect().fillWidth().fillHeight().belowNatives()\n if visible { Rect().frame(width: 85, height: 40).margin(leading: 12, top: 20).aboveNatives().dropKinds(\"files\").onDrop { payload = files }.id(\"zone\") } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let shield = try XCTUnwrap(view.dropShield), zone = try XCTUnwrap(view.rustPage?.frame(of: "zone"))
        XCTAssertEqual(shield.frame, zone); XCTAssertTrue(view.rustDeferredLayout); XCTAssertTrue(shield.registeredDraggedTypes.contains(.fileURL))
        view.publish("visible", .bool(false)); view.updateNow(); flush(view)
        XCTAssertNil(view.dropShield); XCTAssertTrue(view.rustDeferredLayout)
        view.setFrameSize(CGSize(width: view.bounds.width + 40, height: view.bounds.height + 20)); view.updateNow(); flush(view)
        XCTAssertEqual(view.raisedView?.content.frame.size, view.bounds.size)
    }

    func testDeferredPinOverlayFollowsTheSourceAndChangesItsPin() throws {
        let size = CGSize(width: 200, height: 160)
        let (list, _) = try makeHostedView("state rows = range(200)\nScrollView { List(spacing: 0) { for i in rows key i { Rect().frame(height: 40) }.rowHeight(40) } }", state: [:], size: size)
        let (pins, _) = try makeHostedView(Self.fixture("rust-page-row-pins"), state: [:], size: size)
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        list.scroll(scroll, toOffset: 440, animated: false)
        flush(list); flush(pins)
        XCTAssertTrue(pins.rustDeferredLayout); XCTAssertEqual(try XCTUnwrap(pins.rustPage?.frame(of: "d1")).minY, 8)
        let bytes = try LoomUITests.picture(of: XCTUnwrap(pins.layer), pins.bounds, scale: 1, bytesPerRow: Int(size.width) * 4)
        let pixel = (10 * 200 + 100) * 4
        XCTAssertEqual(Array(bytes[pixel..<pixel + 4]), [170, 170, 255, 255]); XCTAssertTrue(pins.rustDeferredLayout)
    }

    func testOffscreenRowEntersInPlaceOnTheLiveRustList() throws {
        let source = "state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20).fillWidth().background(.accent).id(\"row\" + str(row)) }.rowHeight(20) } }"
        let (view, _) = try makeHostedView(source, state: ["rows": .list((0..<200).map(Value.int))], size: CGSize(width: 100, height: 100))
        view.structuralAnimation = 0.4; view.fadesOffscreenListMoves = true
        view.updateNow(); flush(view)
        XCTAssertTrue(view.rustDeferredLayout); XCTAssertTrue(view.runtime.applyListOps("rows", [.move(key: .int(40), to: 1)]))
        view.updateNow(); flush(view)
        XCTAssertEqual(view.rustPage?.frame(of: "row40")?.minY, 20)
        func enters(_ parent: CALayer) -> Bool {
            guard !parent.isHidden, parent.opacity > 0 else { return false }
            let fades = (parent.animationKeys() ?? []).compactMap { parent.animation(forKey: $0) as? CABasicAnimation }
            if fades.contains(where: { $0.keyPath == "opacity" && $0.fromValue as? NSNumber == 0 && $0.duration == 0.4 }) { return true }
            return (parent.sublayers ?? []).contains(where: enters)
        }
        XCTAssertTrue(enters(try XCTUnwrap(view.layer))); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testANewRowDoesNotStartWhereTheRowWhoseLayersItTookWas() throws {
        let parts = "Rect().background(.accent).frame(width: 20, height: 10); Circle().fill(.accent).frame(width: 10, height: 10); Rect().background(.accent).frame(width: 30, height: 10)"
        let source = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for r in rows key r { VStack(spacing: 0) { \(parts) }.frame(height: 40).id(\"r\" + str(r)) }.rowHeight(40) } }"
        let (view, _) = try makeHostedView(source, state: ["rows": .list((0..<4).map(Value.int))], size: CGSize(width: 100, height: 160))
        flush(view)
        let root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("rust-bottom-spacer"))))
        let removed = Set(view.attachmentLayers(id: "r0"))
        motion.begin(view: view, removing: [0], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(0), at: 0), .insert(at: 2, record: .int(100))]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [0]), view: view, rows: { [:] })
        let added = view.attachmentLayers(id: "r100"), kept = view.attachmentLayers(id: "r1")
        XCTAssertFalse(removed.isDisjoint(with: added)); XCTAssertFalse(kept.isEmpty)
        for layer in added { XCTAssertNil(layer.animation(forKey: LoomRowMotion.positionKey), "\(layer.frame)") }
        for layer in kept { XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: layer, in: root)).minY, layer.convert(layer.bounds, to: root).minY + 40, accuracy: 0.25) }
        let places = added.map { $0.convert($0.bounds, to: root).minY }
        motion.begin(view: view, removing: [19], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.insert(at: 4, record: .int(101))])); view.updateNow()
        motion.end(.init(slides: true), view: view, rows: { [:] })
        XCTAssertEqual(view.attachmentLayers(id: "r100"), added)
        for (layer, place) in zip(added, places) {
            XCTAssertEqual(layer.convert(layer.bounds, to: root).minY, place - 40, accuracy: 0.25)
            XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: layer, in: root)).minY, place, accuracy: 0.25)
        }
        XCTAssertTrue(view.rustDeferredLayout)
    }

    func testANewLastRowStartsBelowTheKeptRowsWhenARowAboveThemLeaves() throws {
        let source = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for r in rows key r { Rect().background(.accent).frame(width: 20, height: 40).id(\"r\" + str(r)) }.rowHeight(40) } }"
        let (view, _) = try makeHostedView(source, state: ["rows": .list((0..<4).map(Value.int))], size: CGSize(width: 100, height: 160))
        flush(view)
        let root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("rust-bottom-spacer"))))
        func shown(_ row: String) throws -> CGFloat { try XCTUnwrap(LoomLayerPresentation.frame(of: try XCTUnwrap(view.attachmentLayers(id: row).first), in: root)).minY }
        let last = try shown("r3")
        motion.begin(view: view, removing: [0], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(0), at: 0), .insert(at: 3, record: .int(100))]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [0]), view: view, rows: { [:] })
        XCTAssertEqual(try shown("r3"), last, accuracy: 0.25)
        XCTAssertEqual(try shown("r100"), last + 40, accuracy: 0.25)
    }

    func testRustListRetiresAtTheOldPositionAndKeepsItsBackdropOnEntry() throws {
        let source = "state rows = [\"rest\": []]\nScrollView { List(spacing: 0) { for r in rows.rest key r { Rect().background(.accent).frame(height: 20).fillWidth().id(\"r\" + str(r)) }.rowHeight(20) } }"
        let (view, _) = try makeHostedView(source, state: ["rows": .record(["rest": .list((0..<200).map(Value.int))])], size: CGSize(width: 100, height: 100))
        view.structuralAnimation = 0.4; view.fadesOffscreenListMoves = true; view.listMoveBackdrop = "card"
        let root = try XCTUnwrap(view.layer)
        XCTAssertTrue(view.runtime.applyListOps("rows", field: "rest", [.move(key: .int(1), to: 40)]))
        view.updateNow(); flush(view)
        XCTAssertEqual(try XCTUnwrap(view.rustPage?.frame(of: "r2")).minY, 20)
        let ghost = try XCTUnwrap(pieces(root).first { $0.animation(forKey: "retire")?.duration == 0.4 && $0.opacity == 0 })
        let copy = try XCTUnwrap(ghost.sublayers?.first)
        XCTAssertEqual(copy.convert(copy.bounds, to: root).minY, 20, accuracy: 0.5); XCTAssertTrue(view.runtime.applyListOps("rows", field: "rest", [.move(key: .int(40), to: 1)]))
        view.updateNow(); flush(view)
        XCTAssertEqual(try XCTUnwrap(view.rustPage?.frame(of: "r40")).minY, 20)
        XCTAssertNotNil(pieces(root).first { layer in layer.animation(forKey: LoomView.listMoveRaiseKey)?.duration == 0.4 && (layer.sublayers ?? []).contains { $0.backgroundColor != nil && $0.animation(forKey: "retire")?.duration == 0.4 } })
        XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testDoubleClickInARustRowTapsOnlyWithoutDragging() throws {
        let source = try Self.fixture("rust-row-double-click")
        try exercisePage(source) { page in
            let frame = try XCTUnwrap(page.frame(ofElement: "r1")), at = CGPoint(x: frame.midX, y: frame.midY)
            try mouse(page, .leftMouseDown, at.x, at.y, clicks: 2)
            try mouse(page, .leftMouseDragged, frame.maxX - 2, at.y, clicks: 2)
            try mouse(page, .leftMouseUp, at.x, at.y, clicks: 2)
            XCTAssertEqual(page.value(of: "twice"), .int(-1)); XCTAssertEqual(page.value(of: "taps"), .int(0))
            try click(page, at)
            try click(page, at, clicks: 2)
            XCTAssertEqual(page.value(of: "twice"), .int(1)); XCTAssertEqual(page.value(of: "taps"), .int(2))
            XCTAssertTrue(page.rustDeferredLayout); XCTAssertEqual(realizedCount(in: page), 0)
        }
    }

    func testLongPressInARustRowHonoursDelayMovementAndRelease() throws {
        let source = try Self.fixture("rust-row-long-press")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 180))
        let page = try XCTUnwrap(view.rustPage), schedule = LoomView.scheduleLongPressWork
        defer { LoomView.scheduleLongPressWork = schedule }
        var now = Date().timeIntervalSince1970, work: DispatchWorkItem?
        page.clock = { now }
        LoomView.scheduleLongPressWork = { delay, item in XCTAssertEqual(delay, 0.25); work = item }
        scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: 440)
        let frame = try XCTUnwrap(view.rowRect(id: "r11")), measures = view.layoutMeasures
        for gesture in ["tap", "drag", "hold"] {
            work = nil
            try mouse(view, .leftMouseDown, frame.midX, frame.midY)
            let check = try XCTUnwrap(work, gesture)
            if gesture == "drag" { try mouse(view, .leftMouseDragged, frame.maxX - 2, frame.midY) }
            if gesture == "tap" { try mouse(view, .leftMouseUp, frame.midX, frame.midY) }
            now += 0.25
            check.perform()
            if gesture != "tap" { try mouse(view, .leftMouseUp, frame.midX, frame.midY) }
            flush(view)
            XCTAssertEqual(view.value(of: "held"), .int(gesture == "hold" ? 11 : -1), gesture); XCTAssertEqual(view.value(of: "taps"), .int(1), gesture)
            XCTAssertTrue(view.rustDeferredLayout, gesture); XCTAssertEqual(view.layoutMeasures, measures, gesture)
        }
    }

    func testLazyPointerRoutesHoverAndPressToTheVisibleRustRow() throws {
        let source = try Self.fixture("rust-page-pointer-rows")
        for document in [source, "meta hitTestDepthContainer = \"rowStack\"\n\(source).id(\"rowStack\")"] {
            let hover = try XCTUnwrap(picturesFromSwift("hover-\(document == source)").first)
            try exercisePage(document) { page in
                scrollAndFlush(page, try XCTUnwrap(page.firstScroll()), to: 200)
                let frame = try XCTUnwrap(page.frame(ofElement: "row5"))
                page.renderer.nativeKinds.insert(.toggle)
                XCTAssertTrue(page.hitsControl(at: CGPoint(x: frame.midX, y: frame.midY)))
                var cursorRow: Value?
                page.pointerCursor = { [weak page] point in XCTAssertEqual(page?.runtime.value(of: "over"), .int(-1)); cursorRow = page?.renderedRow(at: point)?.key; return nil }
                try mouse(page, .mouseMoved, frame.midX, frame.midY)
                XCTAssertEqual(cursorRow, .int(5))
                XCTAssertEqual(page.runtime.value(of: "over"), .int(5))
                XCTAssertEqual(try differing(hover, picture(page)), 0)
                let point = CGPoint(x: frame.midX, y: frame.midY), owner = try XCTUnwrap(page.pressHit(at: point)?.identity)
                try mouse(page, .leftMouseDown, frame.midX, frame.midY)
                XCTAssertEqual(page.runtime.value(of: "picked"), .int(5))
                XCTAssertEqual(page.pressHit(at: point)?.identity, owner)
                try mouse(page, .leftMouseUp, frame.midX, frame.midY)
                flush(page)
                XCTAssertEqual(page.runtime.value(of: "activations"), .int(1)); XCTAssertEqual(page.runtime.value(of: "phases"), .string("downup"))
                scrollAndFlush(page, try XCTUnwrap(page.firstScroll()), to: 240)
                XCTAssertNotEqual(page.pressHit(at: point)?.identity, owner)
                XCTAssertTrue(page.rustDeferredLayout); XCTAssertEqual(realizedCount(in: page), 0)
            }
        }
    }

    func testAFieldInAScrollViewTakesEveryLetter() throws {
        for (projected, quick) in [(true, false), (true, true), (false, false), (false, true)] {
            try withRustUI() {
                let step = "projected \(projected), quick \(quick)"
                let (view, window) = try makeHostedView(Self.fixture("rust-page-scrolled-fields"), state: [:], size: CGSize(width: 240, height: 200))
                if projected { XCTAssertTrue(view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true, step) }
                func type(_ text: String) throws {
                    for letter in text {
                        let editor = try XCTUnwrap(window.firstResponder as? NSTextView, step)
                        editor.insertText(String(letter), replacementRange: editor.selectedRange())
                        if quick { RunLoop.main.run(mode: .default, before: .distantPast) } else { settle() }
                    }
                    settle()
                }
                XCTAssertTrue(view.focusField(id: "name"))
                let field = try XCTUnwrap(view.textField(for: element(view, id: "name")))
                try type("abcd")
                XCTAssertEqual(view.runtime.value(of: "name"), .string("abcd"), step)
                XCTAssertEqual(view.rustPage?.returnFields(), view.rustDeferredLayout, step)
                XCTAssertTrue(view.textField(for: element(view, id: "name")) === field, step)
                XCTAssertTrue(view.focusField(id: "about")); try type("ef")
                XCTAssertEqual(view.runtime.value(of: "about"), .string("ef"), step); XCTAssertTrue(view.focusField(id: "name"))
                try XCTUnwrap(window.firstResponder as? NSTextView).deleteBackward(nil)
                settle()
                XCTAssertEqual(view.runtime.value(of: "name"), .string("abc"), step)
            }
        }
    }

    private func pageWithSearch(_ look: String) throws -> (view: LoomView, input: () -> SearchInput?, scroll: (String) -> Void) {
        weak var input: SearchInput?
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, changed in
            let made = SearchInput(changed)
            input = made
            return made
        })
        let (view, _) = try makeHostedView(Self.fixture("rust-page-search-scroll").replacingOccurrences(of: ".lineLimit(1)", with: look), state: [:], size: CGSize(width: 200, height: 160), native: context)
        return (view, { input }, { [unowned self] in view.handle($0); view.updateNow(); flush(view); settle() })
    }

    func testLettersStayInAFieldWhenThePageScrolls() throws {
        for look in [".lineLimit(1)", ".lineLimit(3)", ".secure(true)"] {
            let (view, input, scroll) = try pageWithSearch(look)
            for text in ["a", "ab", "abc"] {
                try XCTUnwrap(input()).type(String(XCTUnwrap(text.last))); view.updateNow(); flush(view); settle()
                scroll("find")
                XCTAssertEqual(input()?.text, text, look); XCTAssertEqual(view.value(of: "query"), .string(text), look)
            }
            XCTAssertEqual(input()?.writes, [], look)
        }
    }

    func testTextSetByThePageWinsOverLettersWhenThePageScrolls() throws {
        for (event, text) in [("clear", ""), ("pick", "picked"), ("move", "a"), ("replace", "other")] { for isDrawn in [true, false] {
            let step = "\(event), drawn \(isDrawn)"
            let (view, input, scroll) = try pageWithSearch(".lineLimit(1)")
            try XCTUnwrap(input()).type("a")
            if isDrawn { view.updateNow(); flush(view); settle() }
            scroll(event)
            XCTAssertEqual(input()?.text, text, step)
            try XCTUnwrap(input()).type("b"); view.updateNow(); flush(view); settle()
            scroll("find")
            XCTAssertEqual(input()?.text, text + "b", step)
        } }
    }

    func testASearchOrTokenFieldThatAppearsLaterIsUsedWithTheMouse() throws {
        let fields = ["SearchField(\"Find\", text: $words)", "TokenField(\"Add\", text: $words, tokens: [[\"id\": 1, \"title\": \"Alice\"]])"]
        for (field, other) in fields.flatMap({ [($0, ""), ($0, "TextField(\"Other\", text: $other).frame(width: 200, height: 30)")] }) {
            for (rust, opensLater) in [(false, true), (true, true), (true, false)] {
                try withRustUI(rust) {
                    let step = "\(field), other field \(!other.isEmpty), rust \(rust), later \(opensLater)"
                    let source = "state words = \"\"\nstate other = \"\"\nstate open = \(!opensLater)\nVStack(spacing: 0) { Rect().frame(width: 200, height: 40)\nif open { \(field).frame(width: 200, height: 40).id(\"late\") }\n\(other)\nSpacer() }"
                    let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 160))
                    if opensLater { view.runtime.set("open", .bool(true)); view.updateNow(); flush(view); settle() }
                    if rust { XCTAssertTrue(view.rustDeferredLayout, step) }
                    func drag(from start: CGPoint, to end: CGPoint) {
                        let now = ProcessInfo.processInfo.systemUptime, isInEditor = window.contentView?.hitTest(view.convert(start, to: nil)) is NSTextView
                        let moves = [event(view, .leftMouseDragged, end, at: now + 0.02), event(view, .leftMouseUp, end, pressure: 0, at: now + 0.04)]
                        if isInEditor { moves.forEach { NSApp.postEvent($0, atStart: false) } }
                        window.sendEvent(event(view, .leftMouseDown, start, at: now)); settle()
                        if !isInEditor { moves.forEach { window.sendEvent($0); settle() } }
                    }
                    let place = CGPoint(x: 50, y: 60)
                    XCTAssertTrue(window.contentView?.hitTest(view.convert(place, to: nil)) === view, step)
                    drag(from: place, to: CGPoint(x: place.x + 2, y: place.y))
                    let editor = try XCTUnwrap(window.firstResponder as? NSTextView, step)
                    for (letter, text) in [("a", "a"), ("b", "ab"), ("c", "abc")] {
                        editor.insertText(letter, replacementRange: editor.selectedRange()); settle()
                        XCTAssertTrue(window.firstResponder === editor, "\(step): the focus is lost after \(text)")
                        XCTAssertEqual([editor.string, view.runtime.value(of: "words")?.asString], [text, text], step)
                    }
                    let box = view.convert(editor.bounds, from: editor)
                    drag(from: CGPoint(x: box.minX + 1, y: box.midY), to: CGPoint(x: box.minX + 100, y: box.midY))
                    XCTAssertEqual(editor.selectedRange(), NSRange(location: 0, length: 3), step)
                    editor.insertText("d", replacementRange: editor.selectedRange()); settle()
                    XCTAssertTrue(window.firstResponder === editor, step)
                    XCTAssertEqual([editor.string, view.runtime.value(of: "words")?.asString], ["d", "d"], step)
                }
            }
        }
    }

    func testQueuedSwiftPrefetchStopsWhenTheRustPageTakesTheRows() throws {
        let (view, _) = try makeHostedView("state rows = range(200)\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 40) }.rowHeight(40) } }", state: [:], size: CGSize(width: 200, height: 160))
        view.animatesEnteringListMoves = true
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 2800, animated: false)
        XCTAssertTrue(view.hasPendingPrefetch)
        view.animatesEnteringListMoves = false
        view.updateNow()
        XCTAssertTrue(view.rustDeferredLayout)
        let passes = view.metrics.idlePasses
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertEqual(view.metrics.idlePasses, passes); XCTAssertFalse(view.hasPendingPrefetch); XCTAssertEqual(view.rustPage?.firstVisibleRow()?.index, 70)
    }

    func testASwiftTreeBuiltAfterTheRustPageIsLaidOutWhole() throws {
        let child = LoomView(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child)
        let (view, _) = try makeHostedView(Self.fixture("media-slot-late-size"), state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.style.image == "history" ? control : nil })
        view.nativesFollowPaintOrder = true
        XCTAssertTrue(view.runtime.usesPlatformNodes)
        view.setFrameSize(CGSize(width: 220, height: 110)); view.updateNow(); flush(view)
        view.publish("size", .list([.int(180), .int(90)])); view.publish("member", .string("history")); view.updateNow(); flush(view)
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertTrue(view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true); flush(view)
        XCTAssertFalse(view.runtime.usesPlatformNodes)
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertEqual(view.runtime.root.children.first?.frame.size, CGSize(width: 180, height: 90))
    }

    func testDetachedScrollMeasurementFollowsResizes() throws {
        _ = try makeHostedView(Self.fixture("scroll-before-window"), state: [:], size: CGSize(width: 320, height: 300), configure: { view in
            view.updateNow()
            XCTAssertEqual(view.firstScroll()?.frame.height, 200)
            view.setFrameSize(CGSize(width: 320, height: 236))
            XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertEqual(view.firstScroll()?.frame.height, 136)
        })
    }

    func testTheHeightBesideAScrollIsCurrentInTheUpdateOfAnAttachedPage() throws {
        let (view, _) = try makeHostedView(Self.fixture("scroll-beside-growing-field"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        var heights: [CGFloat] = []
        view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll().map(view.heightOutside) ?? 0) }
        view.set("field", .int(55))
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
        view.setFrameSize(CGSize(width: 320, height: 315))
        XCTAssertEqual(view.firstScroll().map(view.heightOutside), 115)
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
    }

    func testAPageThatResizesItsHostWhileItUpdatesIsLaidOutAtTheNewSize() throws {
        let (view, _) = try makeHostedView(Self.fixture("scroll-beside-growing-field"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.heightOutside(scroll) + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [55, 72, 89, 40] {
            view.set("field", .int(field))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            XCTAssertEqual(view.frame.height, CGFloat(field) + 260)
            XCTAssertEqual(view.rustPage?.laidOutSize, view.bounds.size)
        }
    }

    func testAnAnimatedBoxKeepsItsNewSizeWhenThePageGrowsDuringTheAnimation() throws {
        let assumed = LoomFrameClock.assumeVisible
        defer { LoomFrameClock.assumeVisible = assumed }
        LoomFrameClock.assumeVisible = true
        let (view, _) = try makeHostedView(Self.fixture("animated-box-in-growing-page"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.heightOutside(scroll) + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [57, 74, 91, 40] {
            view.set("field", .int(field))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.5))
            for id in ["box", "inner"] {
                let layer = try XCTUnwrap(view.rustPage?.layers(id: id).first), frame = layer.convert(layer.bounds, to: view.layer)
                XCTAssertEqual(layer.bounds.height, CGFloat(field), "\(id) \(field)")
                XCTAssertEqual(frame.maxY, view.bounds.height - 8, "\(id) \(field)")
            }
        }
    }

    func testMediaSizedBeforeJoiningTheWindowKeepsItsBounds() throws {
        for (fixture, rows) in [("media-slot-before-window", false), ("media-slot-beside-rows", false), ("media-slot-beside-rows", true)] {
            var mounts = 0
            let (view, _) = try makeHostedView(Self.fixture(fixture), state: [:], size: CGSize(width: 360, height: 480), configure: { view in
                if rows { view.set("ready", .bool(true)) }
                view.updateNow()
            }, media: { _, _ in mounts += 1; return EmptyControl(layerBacked: true) })
            XCTAssertEqual(mounts, 1, fixture)
            XCTAssertTrue(view.rustDeferredLayout, fixture)
            XCTAssertEqual(view.rustMediaSlots, !rows, fixture)
            XCTAssertEqual(view.natives.count, 1, fixture)
            XCTAssertEqual(view.natives.values.first?.view.frame, view.bounds.insetBy(dx: 24, dy: 24), fixture)
        }
    }

    func testNamedMediaSlotsSurviveEveryTurnBetweenRustAndSwift() throws {
        let child = LoomView(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let aux = LoomView(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child), extra = LoomViewSlot(aux)
        let (view, _) = try makeHostedView(Self.fixture("media-slot-placement"), state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.style.image == "history" ? control : e.style.image == "aux" ? extra : nil })
        for width in [110, 120, 130, 140, 150] {
            view.publish("width", .int(width)); view.updateNow(); flush(view)
            XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))
            view.nativesFollowPaintOrder = true
            XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true)); flush(view)
            XCTAssertEqual(view.runtime.root.descendant(id: "history")?.frame, child.frame)
            XCTAssertTrue(child.superview === view && aux.superview === view)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
        }
    }

    func testATabGroupDrawnByRustKnowsItsAreaAndTakesThePress() throws {
        LoomTabGroup.install()
        let (view, window) = try makeHostedView(Self.fixture("rust-tab-group"), state: [:], size: CGSize(width: 240, height: 60))
        XCTAssertTrue(view.rustPage?.isLive == true)
        XCTAssertEqual(view.pageRect(id: "tabs"), CGRect(x: 20, y: 6, width: 200, height: 48))
        view.allowsHitTest = { [weak view] in view?.pageRect(id: "tabs")?.contains($0) == true }
        for (type, press) in [(NSEvent.EventType.leftMouseDown, view.mouseDown), (.leftMouseUp, view.mouseUp)] {
            let point = view.convert(NSPoint(x: 170, y: 30), to: nil)
            XCTAssertTrue(window.contentView?.superview?.hitTest(point) === view)
            press(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        }
        XCTAssertEqual(view.value(of: "picked"), .int(1))
    }

    func testAColumnInsertedAtAnyMomentStaysInTheWindow() throws {
        let steps: [(String, (LoomView) -> Void)] = [
            ("wake", { $0.wakeSwiftLayout() }), ("render", { $0.updateNow() }), ("sync", { self.flush($0) }),
            ("resize", { $0.setFrameSize(CGSize(width: $0.frame.width + 10, height: $0.frame.height)) }),
            ("force", { $0.update(force: true) }), ("display", { $0.window?.displayIfNeeded() }),
        ]
        for (first, before) in steps { for (second, after) in steps { for (third, last) in steps {
            let split = LoomSplit(frame: CGRect(x: 0, y: 0, width: 900, height: 500)), window = makeWindow(split.view)
            window.orderFrontRegardless(); windows.append(window)
            split.setProportion(LoomSplitProportion(min: 300, max: 2000), state: .dual)
            let list = SplitTestPane(), chat = SplitTestPane(), folders = SplitTestPane()
            split.add(pane: list, proportion: LoomSplitProportion(min: 300, max: 300))
            split.add(pane: chat, proportion: LoomSplitProportion(min: 380, max: 2000))
            split.layout(); flush(split.view); before(split.view)
            split.insert(pane: folders, proportion: LoomSplitProportion(min: 90, max: 90), at: 0)
            split.setSidebarAccessory(pane: folders, side: .leading, width: 90, collapsedWidth: 90)
            after(split.view); split.layout(); last(split.view); flush(split.view)
            for pane in [folders, list, chat] { XCTAssertTrue(pane.splitPaneView.superview === split.view, "\(first) \(second) \(third) \(pane === folders ? "folders" : pane === list ? "list" : "chat")") }
            XCTAssertEqual(folders.splitPaneView.frame.width, 90, "\(first) \(second) \(third)")
            window.close(); windows.removeAll()
        } } }
    }

    func testTheLivePagePlacesAndRetiresItsNamedMediaSlot() throws {
        let source = try Self.fixture("media-slot-placement")
        try forEachDisplay { mode in
            let child = LoomView(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
            let aux = LoomView(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
            let control = LoomViewSlot(child), extra = LoomViewSlot(aux)
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.style.image == "history" ? control : e.style.image == "aux" ? extra : nil })
            XCTAssertTrue(child.superview === view && aux.superview === view)
            XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomView }, [child, aux])
            XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 90, height: 32))
            if mode { XCTAssertTrue(view.rustDeferredLayout) }
            view.nativesFollowPaintOrder = true
            view.publish("width", .int(140)); view.updateNow(); flush(view)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 140, height: 32))
            XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))
            if mode { XCTAssertTrue(view.rustDeferredLayout) }
            view.publish("member", .string("")); view.updateNow(); flush(view)
            XCTAssertNil(child.superview)
            XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomView }, [])
            XCTAssertTrue(view.natives.isEmpty && aux.superview == nil)
            if mode { XCTAssertTrue(view.rustDeferredLayout) }
            view.publish("member", .string("history")); view.updateNow()
            XCTAssertTrue(child.superview === view && aux.superview === view)
            view.childDocuments["detail"] = LoomChildDocument(document: child.runtime.document)
            view.publish("member", .string("detail")); view.updateNow(); flush(view)
            XCTAssertNil(child.superview)
            XCTAssertTrue(view.childView(id: "detail")?.isDescendant(of: view) == true && aux.superview === view)
        }
    }

    func testRustOpeningBuildsOnlyItsPlatformScrollHandles() throws {
        let source = try Self.fixture("platform-scroll-eager")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 210, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll()), list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        view.runtime.refreshEnvironment()
        XCTAssertTrue(view.runtime.usesPlatformNodes); XCTAssertNotNil(view.rustPage?.frame(of: "badge7"))
        XCTAssertNil(view.element(id: "badge7", within: view.runtime.root))
        XCTAssertEqual(realizedCount(in: view), 0)
        view.scroll(scroll, toOffset: 300, animated: false)
        XCTAssertEqual(scroll.scrollOffset.y, 300)
        view.wakeSwiftLayout()
        XCTAssertTrue(view.firstScroll() === scroll)
        XCTAssertTrue(view.runtime.lazyForEaches.first === list)
        XCTAssertNotNil(view.element(id: "badge7", within: view.runtime.root))
        XCTAssertEqual(scroll.scrollOffset.y, 300)
    }

    func testPathFollowsReducedMotionWithoutAnEnvironmentSlot() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let view = try rendered(#"Text("AB").alongPath(rect: [0, 0, 80, 40], speed: 10)"#, width: 80, height: 40, trust: .app)
        XCTAssertEqual(view.rustPage?.isLive, true)
        XCTAssertEqual(view.frameClock?.subscriberCount ?? 0, 0)
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.refresh()
        flush(view)
        XCTAssertEqual(view.frameClock?.subscriberCount, 1)
    }

    func testSpoilerDustStopsWhenThePageJoinsAnInactiveWindow() throws {
        let view = try rendered(#"Rect().frame(width: 80, height: 40).particles(style: "spoiler", stationary: true, revealed: false)"#, width: 80, height: 40, trust: .app)
        XCTAssertEqual(view.frameClock?.subscriberCount, 1)
        windows.append(makeWindow(view, style: .titled))
        flush(view)
        XCTAssertEqual(view.frameClock?.subscriberCount, 0)
    }

    func testParticlesAndSpoilerDustLeaveSwiftLayoutAsleep() throws {
        hold(LoomView.framesIgnoreOcclusion, true) { LoomView.framesIgnoreOcclusion = $0 }
        let (view, _) = try makeHostedView(Self.fixture("rust-page-particles"), state: [:], size: CGSize(width: 100, height: 100))
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout)
        let emitters = pieces(try XCTUnwrap(view.rustPage?.shownContent)).compactMap { $0 as? CAEmitterLayer }
        XCTAssertEqual(emitters.count, 1)
        let emitter = try XCTUnwrap(emitters.first), scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(emitter.speed, 1); XCTAssertEqual(emitter.emitterCells?.count, 1)
        scrollAndFlush(view, scroll, to: 10); XCTAssertEqual(emitter.speed, 1)
        scrollAndFlush(view, scroll, to: 50); XCTAssertEqual(emitter.speed, 0)
        scrollAndFlush(view, scroll, to: 0); XCTAssertEqual(emitter.speed, 1)
        view.isHidden = true; XCTAssertEqual(emitter.speed, 0); view.isHidden = false
        view.effectBudget = .plugin
        view.updateNow(); flush(view)
        XCTAssertFalse(view.rustDeferredLayout)
    }

    private func exercisePage(_ source: String, state: [String: Value] = [:], _ body: (LoomView) throws -> Void) throws {
        let page = try makeHostedView(source, state: state, size: CGSize(width: 300, height: 240)).0
        func stays() { XCTAssertEqual(page.rustPage?.isLive, true); XCTAssertTrue(page.rustDeferredLayout) }
        stays(); try body(page); stays()
        XCTAssertEqual(realizedCount(in: page), 0)
    }

    func testBorrowedRowUsesTheListPublishedToTheLivePage() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-borrowed-list"), state: [:], size: CGSize(width: 180, height: 120))
        for first in [5, 2] {
            view.publish("rows", .list((first..<50).map(Value.int)))
            view.updateNow(); flush(view)
            scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: CGFloat(first * 40))
            let start = try XCTUnwrap(view.renderedRows().first { $0.rect.minY == 0 })
            let key = try XCTUnwrap(start.key.asInt)
            XCTAssertEqual(key, first + start.index)
            XCTAssertEqual(view.renderedRow(at: CGPoint(x: start.rect.midX, y: start.rect.midY))?.key, start.key)
            XCTAssertEqual(view.visibleRows().first?.key, start.key)
            XCTAssertEqual(view.rowPart(key: start.key, id: "m\(key)")?.frame, start.rect)
            let item = try XCTUnwrap(view.rowElement(id: "m\(key)", index: start.index))
            XCTAssertEqual(view.rect(of: item), start.rect)
            XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertEqual(realizedCount(in: view), 0)
        }
    }

    private final class FixtureList: LoomListHost {
        let root: LoomView, rowScope: String?
        init(_ root: LoomView, _ scope: String? = nil) { (self.root, rowScope) = (root, scope) }
        func rowLocation(key: Int) -> (index: Int, count: Int, id: String)? { (key, 60, "m\(key)") }
    }

    func testBorrowedMotionUsesTheSelectedList() throws {
        let (view, _) = try makeHostedView(Self.fixture("row-owners"), state: ["rows": .list((0..<60).map(Value.int))], size: CGSize(width: 200, height: 90))
        let list = FixtureList(view, "right"), scroll = try XCTUnwrap(view.scrollElement(id: "right"))
        let row = try XCTUnwrap(list.realizedRowElement(key: 1, forMotion: true))
        XCTAssertEqual(view.rect(of: row).minX, 100)
        XCTAssertEqual(list.realizedRowFrames(key: 1).first?.1, view.rect(of: try XCTUnwrap(list.realizedRowPart(key: 1, id: "part"))))
        XCTAssertTrue(row.children.isEmpty && row.locals.isEmpty && view.showsRustRows)
        scrollAndFlush(view, scroll, to: 900)
        XCTAssertTrue(view.captureLayers(of: row)?.isEmpty != false)
        XCTAssertNil(list.realizedRowElement(key: 1, forMotion: true))
        XCTAssertEqual(realizedCount(in: view), 0)
    }

    func testBorrowedControlsWithRepeatedIDsPressOnlyTheirOwnLayers() throws {
        let source = try Self.fixture("rust-repeated-press")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 180, height: 120))
        let page = try XCTUnwrap(view.rustPage)
        let list = FixtureList(view)
        scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: 400)
        let row = try XCTUnwrap(list.realizedRowElement(key: 11))
        let parts = try [10, 11].map { i in try XCTUnwrap(list.realizedRowPart(key: i) { $0.style.id == "action" }) }
        XCTAssertNotEqual(view.rect(of: parts[0]), view.rect(of: parts[1]))
        XCTAssertEqual(view.rect(of: parts[1]), parts[1].frame)
        let layers = page.layers(of: parts + [row])
        func first(_ element: Element) throws -> CALayer { try XCTUnwrap(layers[ObjectIdentifier(element)]?.first) }
        let other = try first(parts[0]), button = try first(parts[1])
        XCTAssertTrue(try first(row) === button)
        let motion = try XCTUnwrap(list.realizedRows([AnyHashable(11)], id: \.self, key: { $0.base as? Int })[11])
        XCTAssertTrue(motion.children.isEmpty && motion.locals.isEmpty)
        XCTAssertEqual(view.rect(of: motion), view.rect(of: row))
        XCTAssertTrue(view.captureLayers(of: motion)?.first === button)
        XCTAssertFalse(other === button)
        XCTAssertTrue(view.pressScale(parts[1], on: true))
        XCTAssertNil(other.animation(forKey: LoomView.pressScaleKey))
        XCTAssertEqual(button.animation(forKey: LoomView.pressScaleKey)?.isRemovedOnCompletion, false)
        XCTAssertTrue(view.pressScale(parts[1], on: false))
        XCTAssertEqual(button.animation(forKey: LoomView.pressScaleKey)?.isRemovedOnCompletion, true)
        XCTAssertTrue(view.rustDeferredLayout)
    }

    func testAPlacedRowKnowsWhereItsPartsAre() throws {
        let page = try makeHostedView(Self.fixture("rust-placed-row"), state: [:], size: CGSize(width: 300, height: 240)).0
        let frames: [[CGRect]] = try swiftDrawing("placed")
        let list = FixtureList(page)
        for (step, offset) in ([0, 35, 700] as [CGFloat]).enumerated() {
            try scrollAndFlush(page, XCTUnwrap(page.firstScroll()), to: offset)
            for (index, wakes) in (Int(offset / 70) ... Int(offset / 70) + 2).flatMap({ [($0, false), ($0, true)] }) {
                if wakes { page.wakeSwiftLayout() }
                let row = try XCTUnwrap(page.rowElement(id: "m\(index)", index: index))
                let expected = frames[step * 3 + index - Int(offset / 70)]
                var placed: [CGRect] = []
                row.forEachDescendant { if !$0.style.id.isEmpty { placed.append(page.rect(of: $0)) } }
                XCTAssertEqual(placed, Array(expected.dropLast(2)), "row \(index) at \(offset)")
                XCTAssertGreaterThan(placed.count, 0)
                XCTAssertTrue(page.showsRustRows, "the page stays with Rust")
                let rect = try XCTUnwrap(expected.dropLast().last)
                XCTAssertEqual(page.rowRect(id: "m\(index)"), rect, "row \(index) at \(offset), awake \(wakes)")
                XCTAssertEqual(list.realizedRowRect(key: index), rect)
                XCTAssertEqual(try XCTUnwrap(list.realizedRowElement(key: index)).style.id, "m\(index)")
                let reply = try XCTUnwrap(list.realizedRowPart(key: index) { $0.style.id == "reply-\(index)" })
                XCTAssertEqual(page.rect(of: reply), expected.last)
                XCTAssertFalse(page.runtime.hasPendingChanges)
            }
        }
    }

    func testARoundVideoLayerIsCutRound() throws {
        try forEachDisplay { isOn in
            let face = TestPlayer(key: "face")
            let source = #"ZStack { Media("face").frame(width: 36, height: 36).cornerRadius(18, curve: "continuous").clip().id("face") }"#
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 100), layers: { _ in face })
            XCTAssertEqual(view.rustDeferredLayout, isOn)
            let cut = sequence(first: face.layer, next: \.superlayer).prefix(4).first { $0.cornerRadius == 18 && $0.masksToBounds }
            XCTAssertEqual(cut?.bounds.size, CGSize(width: 36, height: 36), "Rust \(isOn)")
        }
    }

    func testButtonAndContextMenuKeepThePageDeferred() throws {
        for menu in [false, true] {
            try exercisePage(Self.fixture("rust-page-button-menu")) { page in
                let frame = page.rect(of: try XCTUnwrap(page.element(id: "button"))), point = CGPoint(x: frame.midX, y: frame.midY)
                let location = try page.requiredPopoverLocation("button")
                XCTAssertThrowsError(try page.requiredPopoverLocation("missing")) { XCTAssertEqual($0 as? LoomPageFailure, .absent) }
                if menu { page.rightMouseDown(with: event(page, .rightMouseDown, point)) } else { try click(page, point) }
                XCTAssertEqual(location(), frame)
                XCTAssertEqual(page.runtime.value(of: "picked"), .int(menu ? 2 : 1))
            }
        }
    }

    func testSegmentsContextMenuAndNaturalSizeStayOnTheRustPage() throws {
        let wasTrial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = true; defer { LoomSwiftTrial.enabled = wasTrial }
        try exercisePage(Self.fixture("rust-page-measure")) { page in
            let slots = page.segmentFrames(id: "s"), frame = page.rect(of: try XCTUnwrap(page.element(id: "s")))
            XCTAssertEqual(slots.count, 3)
            XCTAssertEqual(slots, try swiftDrawing("segments"))
            guard slots.count == 3 else { return }
            for index in [1, 2] {
                let point = CGPoint(x: frame.minX + slots[index].midX, y: frame.midY)
                page.rightMouseDown(with: event(page, .rightMouseDown, point))
                XCTAssertEqual(page.runtime.value(of: "picked"), .int(index))
                XCTAssertTrue(page.rustDeferredLayout)
            }
            LoomRustPage.isOn = true
            page.rightMouseDown(with: event(page, .rightMouseDown, CGPoint(x: frame.midX, y: frame.maxY + 20)))
            XCTAssertTrue(page.rustDeferredLayout); XCTAssertNil(page.element(id: "s", within: page.runtime.root)?.renderObject)
            page.set("hint", .string("Hold to record voice. Click to switch to video."))
            let want: CGSize = try swiftDrawing("menu-size"), got = LoomMenuLayout.naturalSize(page)
            XCTAssertGreaterThan(got.width, 0); XCTAssertGreaterThan(got.height, 0)
            XCTAssertEqual(got.width, want.width, accuracy: 0.5); XCTAssertEqual(got.height, want.height, accuracy: 0.5)
        }
    }

    private func wordPoint(in view: LoomView, id: String) throws -> CGPoint {
        let text = try XCTUnwrap(view.element(id: id)), box = try XCTUnwrap(view.textBox(text)), frame = view.rect(of: text)
        let origin = TextLayer.origin(box, bounds: frame, inset: text.style.padding, align: text.style.textAlign)
        let x = CTLineGetOffsetForStringIndex(try XCTUnwrap(box.lines.first), 2, nil)
        return CGPoint(x: frame.minX + origin.x + box.origins[0].x + x, y: frame.minY + origin.y + box.size.height / 2)
    }

    func testTextSelectionAndHoverKeepThePageDeferred() throws {
        try exercisePage(#"Text("label").selectable().id("title")"#) { page in
            let point = try wordPoint(in: page, id: "title")
            page.mouseMoved(with: event(page, .mouseMoved, point))
            XCTAssertTrue(page.rustDeferredLayout)
            try click(page, point, clicks: 2)
            XCTAssertEqual(page.selectedText, "label")
        }
    }

    private func key(_ view: LoomView, _ code: UInt16, _ text: String = "", flags: NSEvent.ModifierFlags = []) throws {
        view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0,
                                                          context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)))
    }

    func testRoutedKeyKeepsThePageDeferred() throws {
        for body in ["Text(total)", "ScrollView { List { for n in range(100) key n { Text(total).frame(height: 40) }.rowHeight(40) } }"] {
            try exercisePage("state total = 0\n\(body)\non key(name) { total += 1 }") { page in
                let before = page.layoutMeasures
                page.routesKeys = true; try key(page, 124, "\u{f703}")
                XCTAssertEqual(page.runtime.value(of: "total"), .int(1))
                XCTAssertEqual(page.layoutMeasures, before)
            }
        }
    }

    func testLivePageAnswersHitFrameAndStyleAfterADeferredChange() throws {
        try exercisePage(#"VStack { Rect().frame(width: 20, height: 10).hidden(true).id("hidden") }"#) { page in
            XCTAssertNil(page.pageRect(id: "hidden", skipHidden: true))
        }
        try exercisePage(Self.fixture("rust-page-changing-width")) { page in
            for wide in [false, true] {
                set("wide", .bool(wide), in: page)
                let frame = try XCTUnwrap(page.frame(ofElement: "target"))
                XCTAssertEqual(frame.size, CGSize(width: wide ? 120 : 40, height: 30))
                if page.rustOnly { XCTAssertEqual(page.element(id: "target")?.frame.size, frame.size) }
                XCTAssertEqual(frame, try swiftDrawing("wide-\(wide)"))
                XCTAssertEqual(page.renderedImage(ofElement: "target", scale: 2)?.frame, frame)
                XCTAssertEqual(page.visualStyle(ofElement: "target")?.opacity, (wide ? 0.75 : 0.25))
                for x in [frame.minX - 2, frame.midX, frame.maxX + 2] {
                    let point = CGPoint(x: x, y: frame.midY)
                    XCTAssertEqual(page.rustPage?.hasControl(at: point), frame.contains(point))
                    XCTAssertEqual(page.hasControl(at: point), frame.contains(point))
                }
                XCTAssertTrue(page.rustDeferredLayout)
            }
        }
    }

    func testRenderedRowFramesFollowTheRustViewport() throws {
        let source = #"ScrollView { List(spacing: 0) { for i in range(100) key i { Rect().fillWidth().frame(height: 30).id("r\(i)") }.rowHeight(30) } }"#
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll())
        for (theme, index) in [(LoomTheme.light, 0), (.dark, 12)] {
            view.theme = theme
            view.updateNow()
            scrollAndFlush(view, scroll, to: CGFloat(index * 30))
            let layout = try XCTUnwrap(view.listLayout(in: scroll))
            XCTAssertEqual(layout.count, 100)
            XCTAssertEqual(layout.index(of: .int(index)), index)
            XCTAssertEqual(layout.rowOffsets[index], CGFloat(index * 30))
            let row = try XCTUnwrap(view.renderedRows().first { $0.key == .int(index) })
            XCTAssertEqual(row.rect, view.pageRect(id: "r\(index)"))
            XCTAssertEqual(row.rect.minY, 0)
            let target = try XCTUnwrap(view.element(id: "r\(index)"))
            for other in index + 1 ... index + 3 { XCTAssertNotNil(view.element(id: "r\(other)")) }
            XCTAssertTrue(view.rustPage?.lends(target) == true && view.element(id: "r\(index)") === target)
            XCTAssertEqual(view.deepestElement(at: CGPoint(x: row.rect.midX, y: row.rect.midY)) { $0.style.id.hasPrefix("r") }?.style.id, "r\(index)")
            XCTAssertEqual(layout.displayedKeys[index], .int(index))
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testHitsUseDisplayedNamesAndPressStyles() throws {
        let source = #"VStack { Rect().frame(width: 60, height: 20).fill(.accent).id("child").onTap {} }.id("outer").onDrag {}"#
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 80))
        let point = CGPoint(x: 100, y: 40)
        for theme in [LoomTheme.light, .dark] {
            apply(theme, to: view)
            XCTAssertEqual(view.hitID(at: point) { _ in true }, "child")
            XCTAssertEqual(view.hitID(at: point) { $0 == "outer" }, "outer")
            XCTAssertNil(view.hitID(at: .zero) { $0 == "child" })
            XCTAssertNil(view.pressTarget(at: point))
            let hit = try XCTUnwrap(view.pressTarget(at: point, includingTaps: true))
            XCTAssertEqual(hit.style.id, "child")
            XCTAssertNotNil(hit.layer)
            XCTAssertTrue(view.hitsDrag(at: point))
            XCTAssertFalse(view.hitsHorizontalScroll(at: point))
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testNamedLookupsStayOnTheDisplayedPage() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-page-named-control"), state: [:], size: CGSize(width: 200, height: 80))
        for (theme, locked) in [(LoomTheme.light, false), (.light, true), (.dark, false), (.dark, true)] {
            apply(theme, to: view)
            set("locked", .bool(locked), in: view)
            let child = view.rustOnly ? view.element(id: "child") : view.rustPage?.lendRow([.string("child")])
            XCTAssertEqual(child?.style.disabled, locked)
            XCTAssertEqual(view.pageRect(id: "child"), CGRect(x: 85, y: 35, width: 30, height: 10))
            XCTAssertNotNil(view.attachmentLayer(id: "child"))
            XCTAssertNil(view.visualStyle(ofElement: "absent"))
            XCTAssertNil(view.pageRect(id: "absent"))
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testScaledAncestorsDoNotReturnUnscaledControlBounds() throws {
        let source = #"VStack { Rect().frame(width: 60, height: 20).id("child") }.scale(0.5)"#
        let size = CGSize(width: 300, height: 240)
        let expected: CGRect = try swiftDrawing("scaled")
        let (page, _) = try makeHostedView(source, state: [:], size: size)
        XCTAssertTrue(page.rustDeferredLayout)
        XCTAssertNil(page.rustPage?.frame(of: "child"))
        XCTAssertEqual(page.frame(ofElement: "child"), expected)
        XCTAssertTrue(page.rustDeferredLayout)
    }

    func testLivePageAnswersKeyframesFromUpdatedState() throws {
        try exercisePage(Self.fixture("rust-page-updated-keyframes")) { page in
            set("change", .bool(true), in: page)
            let expected = try XCTUnwrap(page.keyframes(of: "flight"))
            XCTAssertEqual(expected.values["opacity"], [1, 0.2])
            XCTAssertEqual(String(describing: expected), try swiftDrawing("flight"))
            let layer = CALayer()
            XCTAssertTrue(page.mirrorKeyframes(of: "flight", onto: layer))
            XCTAssertEqual(page.keyframeMirrors.first?.applied, expected)
        }
    }

    func testVisibleRowsIncludePartialRowsAndExcludeSpacing() throws {
        try exercisePage(Self.fixture("rust-page-partial-rows"), state: ["rows": Self.rows]) { page in
            let scroll = try XCTUnwrap(firstScroll(in: page.runtime.root))
            for y: CGFloat in [0, 12, 42, 920, 931, 2] {
                try scrollAndFlush(page, XCTUnwrap(firstScroll(in: page.runtime.root)), to: y)
                let expected: [Int] = try swiftDrawing("partial-\(Int(y))")
                XCTAssertEqual(Array(try XCTUnwrap(page.rustPage?.visibleRows(in: scroll)).range), expected, "offset \(y)")
            }
        }
    }

    func testLazyTapUsesTheRustRowAndKeepsSwiftRowsAsleep() throws {
        try exercisePage(Self.fixture("rust-page-keyed-buttons"), state: ["rows": Self.rows]) { page in
            try scrollAndFlush(page, XCTUnwrap(firstScroll(in: page.runtime.root)), to: 920)
            let frame = try XCTUnwrap(page.frame(ofElement: "r25")), point = CGPoint(x: frame.midX, y: frame.midY)
            let other = try XCTUnwrap(page.frame(ofElement: "r26"))
            XCTAssertEqual(frame.minY, 80); XCTAssertEqual(other.minY, 120)
            XCTAssertEqual(frame, try swiftDrawing("r25"))
            page.mouseDown(with: event(page, .leftMouseDown, point))
            page.mouseUp(with: event(page, .leftMouseUp, CGPoint(x: other.midX, y: other.midY), pressure: 0))
            XCTAssertEqual(page.runtime.value(of: "picked"), .int(-1))
            XCTAssertTrue(page.rustDeferredLayout)
            page.mouseDown(with: event(page, .leftMouseDown, point))
            XCTAssertTrue(page.rustDeferredLayout)
            page.mouseUp(with: event(page, .leftMouseUp, point, pressure: 0))
            XCTAssertEqual(page.runtime.value(of: "picked"), .int(25))
        }
    }

    func testRustTextHitAndFindUseTheSameWordAndGlyphRects() throws {
        try exercisePage(#"VStack { Text("alpha beta").selectable().id("a"); Text("beta").id("b") }"#) { page in
            let point = try wordPoint(in: page, id: "a")
            let hit = try XCTUnwrap(page.rustPage?.text(at: point))
            let actual = page.renderedTextSnapshot(), matches = actual.matches("beta")
            XCTAssertEqual(hit.element.style.id, "a")
            XCTAssertEqual(matches.count, 2)
            let location: CGPoint = try swiftDrawing("text-hit")
            XCTAssertEqual(page.selectableText(at: point)?.2, location)
            XCTAssertEqual(actual.segments.map(\.text), try swiftDrawing("text-segments"))
            XCTAssertEqual(actual.omissions.map { String(describing: $0) }.sorted(), try swiftDrawing("text-omissions"))
            XCTAssertEqual(matches.map(page.rects(for:)), try swiftDrawing("text-matches"))
            XCTAssertTrue(matches.allSatisfy { !page.rects(for: $0).isEmpty })
        }
    }

    func testALongListIsReadOnceUntilItChanges() throws {
        let source = "state rows = []\nstate name = \"\"\nScrollView { List { for item in rows key item.id { Text(item.body).frame(height: 40) } } }\non add(id) { rows.append([\"id\": id, \"body\": \"added\"]) }"
        func row(_ id: Int, _ body: String) -> Value { .record(["id": .int(id), "body": .string(body)]) }
        var rows = (0..<300).map { row($0, "row \($0)") }
        let (view, _) = try makeHostedView(source, state: ["rows": .list(rows)], size: CGSize(width: 300, height: 400))
        let runtime = view.runtime
        XCTAssertNotNil(runtime.pageSession)
        func check(_ step: String) {
            XCTAssertEqual(runtime.value(of: "rows"), .list(rows), step)
            XCTAssertEqual(runtime.slots[0], .list(rows), step)
            guard let first = runtime.value(of: "rows")?.asList, let second = runtime.value(of: "rows")?.asList else { return XCTFail(step) }
            XCTAssertTrue(LazyEdit.sameListStorage(first, second), "\(step): the list was copied again")
        }
        check("open")
        runtime.set("name", .string("other")); check("another value")
        runtime.handle("add", [.int(900)]); rows.append(row(900, "added")); check("handler")
        runtime.handle("add", [.int(901)]); rows.append(row(901, "added")); check("handler again")
        rows[20] = row(20, "changed"); rows[250] = row(250, "changed"); runtime.set("rows", .list(rows)); check("two rows")
        XCTAssertNotNil(runtime.request([.string("suspend")])); check("suspended")
        XCTAssertNotNil(runtime.accept([.string("resume")])); runtime.handle("add", [.int(902)]); rows.append(row(902, "added")); check("resumed")
        view.updateNow(); check("drawn")
        rows.remove(at: 0); rows.insert(row(1_000, "new"), at: 100); rows.insert(row(1_001, "new"), at: 101); runtime.set("rows", .list(rows)); check("moved rows")
        rows.reverse(); runtime.set("rows", .list(rows)); view.updateNow(); check("reversed")
        rows = []; runtime.set("rows", .list(rows)); XCTAssertEqual(runtime.value(of: "rows"), .list([]))
    }

    func testReadingVisibleRowsDoesNotHydrateTheSwiftList() throws {
        let source = try Self.fixture("rust-page-keyed-buttons")
        for body in [source, source.replacingOccurrences(of: ".onTap", with: #".tooltip(item.body).hoverColor(.accent).accessibilityAction(["Choose"]) { picked = item.id + 10 }.onTap"#)] {
            try exercisePage(body, state: ["rows": Self.rows]) { page in
                func spoken(_ view: LoomView) throws -> [NSAccessibilityElement] {
                    let area = try XCTUnwrap(view.accessibilityChildren()?.first as? NSAccessibilityElement)
                    XCTAssertEqual(area.accessibilityRole(), .scrollArea)
                    return try XCTUnwrap(area.accessibilityChildren() as? [NSAccessibilityElement]).filter { !$0.accessibilityFrame().isEmpty }
                }
                let measures = page.layoutMeasures
                let actual = try spoken(page)
                XCTAssertFalse(actual.isEmpty)
                XCTAssertEqual(actual.map { $0.accessibilityLabel() }, try swiftDrawing("labels-\(body == source)"))
                XCTAssertEqual(actual.map { $0.accessibilityRole()?.rawValue }, try swiftDrawing("roles-\(body == source)"))
                XCTAssertEqual(actual.map { $0.accessibilityFrame().size }, try swiftDrawing("sizes-\(body == source)"))
                let first = try XCTUnwrap(actual.first), frame = first.accessibilityFrame()
                let item = page.accessibilityHitTest(CGPoint(x: frame.midX, y: frame.midY)) as? NSAccessibilityElement
                XCTAssertTrue(first === item); XCTAssertEqual(page.layoutMeasures, measures)
                if body != source {
                    let action = try XCTUnwrap(first.accessibilityCustomActions()?.first)
                    XCTAssertEqual(action.handler?(), true); XCTAssertEqual(page.value(of: "picked"), .int(10))
                }
                XCTAssertTrue(first.accessibilityPerformPress())
                XCTAssertEqual(page.runtime.value(of: "picked"), .int(0))
            }
        }
    }

    func testAButtonThatComesLaterIsFoundUnderThePointer() throws {
        let source = "state shown = false\nstate n = 0\nZStack(alignment: .topLeading) {\n Text(\"title\").margin(leading: 90, top: 10)\n if shown { Button { Text(\"<\") }.frame(width: 30, height: 30).pressScale(1.03).id(\"late\").margin(leading: 10, top: 10).transition(\"fade|fade\").onTap { n += 1 } }\n}"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 60))
        view.backgroundToken = "clear"
        let point = CGPoint(x: 25, y: 25)
        XCTAssertFalse(view.takesClick(at: point)); XCTAssertNil(view.interactiveElement(at: point))
        view.publish("shown", .bool(true)); view.updateNow(); flush(view)
        XCTAssertTrue(view.takesClick(at: point)); XCTAssertEqual(view.interactiveElement(at: point)?.style.id, "late")
        view.publish("shown", .bool(false)); view.updateNow(); flush(view)
        XCTAssertFalse(view.takesClick(at: point)); XCTAssertNil(view.interactiveElement(at: point))
    }

    func testAFlightIsMirroredWhileTheSwiftLayoutStillSleeps() throws {
        let (view, _) = try makeHostedView("Rect().frame(width: 40, height: 20).keyframes(opacity: [1, 0], duration: 0.3).id(\"flight\")", state: [:], size: CGSize(width: 100, height: 60))
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout)
        let layer = CALayer()
        XCTAssertTrue(view.mirrorKeyframes(of: "flight", onto: layer))
        let track = try XCTUnwrap(layer.animation(forKey: "loom.mirror.opacity") as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [1, 0])
        XCTAssertEqual(track.duration, 0.3, accuracy: 0.000_001)
        XCTAssertTrue(view.rustDeferredLayout)
        XCTAssertNotNil(view.element(id: "flight"))
        XCTAssertFalse(view.rustDeferredLayout)
    }

    func testCancelEntranceStopsTheFadeOnRustLayers() throws {
        let (view, _) = try makeHostedView(#"Text("message").id("row")"#, state: [:], size: CGSize(width: 160, height: 40))
        let row = try XCTUnwrap(view.element(id: "row")), layer = try XCTUnwrap(view.rustPage?.layers(of: [row])[ObjectIdentifier(row)]?.first)
        let motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile("state entryDirectives = map(range(128), bits => 4)\nSpacer()")))
        motion.begin(view: view, rows: { [:] })
        motion.end(LoomRowMotionPlan(fadeIn: [1]), view: view, rows: { [1: row] })
        XCTAssertNotNil(layer.animation(forKey: LoomRowMotion.fadeKey))
        LoomRowMotion.cancelEntrance(of: row, in: view)
        XCTAssertNil(layer.animation(forKey: LoomRowMotion.fadeKey))
    }

    @available(macOS 26, *)
    private func glassContext(_ theme: LoomTheme, created: @escaping (NSGlassEffectContainerView) -> Void = { _ in }) -> LoomUIContext {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.makeGlass = { spec in
            let glass = NSGlassEffectView()
            glass.cornerRadius = spec.radius
            glass.appearance = NSAppearance(named: theme.isDark ? .darkAqua : .aqua)
            return LoomDocumentModalView.HostedControl(view: glass)
        }
        context.makeGlassGroup = { spacing in
            let group = NSGlassEffectContainerView()
            group.wantsLayer = true; group.spacing = spacing
            group.contentView = LoomGlassHostView(frame: .zero)
            created(group)
            return LoomDocumentModalView.HostedControl(view: group)
        }
        return context
    }

    func testMaskedGlassDuringPanelOpeningAndCollapse() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        let source = try Self.fixture("rust-masked-glass")
        for theme in [LoomTheme.light, .dark] {
            for behind in [false, true] {
                let state: [String: Value] = ["dark": .bool(theme.isDark), "behindWindow": .bool(behind)]
                let steps = ["open", "opening", "appeared", "collapsing", "collapsed"]
                let images = try picturesFromSwift("glass-\(theme.isDark)-\(behind)")
                let reference = Dictionary(uniqueKeysWithValues: zip(steps, images))
                try withPageDisplay { rust in
                    let (view, window) = try makeHostedView(source, state: state, size: CGSize(width: 340, height: 60), native: glassContext(theme))
                    view.theme = theme
                    window.isOpaque = !behind
                    window.backgroundColor = behind ? .clear : theme.isDark ? .black : .white
                    func compare(_ step: String, after delay: Double = 0.05) throws {
                        view.updateNow()
                        RunLoop.main.run(until: Date(timeIntervalSinceNow: delay))
                        let image = try picture(view)
                        XCTAssertEqual(view.rustPage?.isLive == true, rust)
                        let swift = try XCTUnwrap(reference[step])
                        XCTAssertLessThan(try differing(swift, image), 12, "\(step), dark \(theme.isDark), behindWindow \(behind)")
                    }
                    try compare("open")
                    view.setFrameSize(CGSize(width: 340, height: 60 + LoomMenuPresenter.topPanelOverlap))
                    XCTAssertTrue(view.handle("appearFrom", [.int(86), .int(60)]))
                    view.set("size", .list([.int(300), .int(60)]))
                    try compare("opening", after: 0.75)
                    XCTAssertTrue(view.handle("finishOpening"))
                    view.setFrameSize(CGSize(width: 300, height: 60))
                    view.set("size", .list([.int(300), .int(60)]))
                    try compare("appeared")
                    XCTAssertTrue(view.handle("expand"))
                    view.set("collapseMs", .int(20))
                    try compare("collapsing")
                    view.set("collapseMs", .int(40))
                    XCTAssertTrue(view.handle("change", [.string("collapseMs")]))
                    try compare("collapsed")
                    XCTAssertEqual(view.value(of: "bubble"), .bool(false))
                    XCTAssertGreaterThan(try differing(images[2], images[4]), 80)
                }
            }
        }
    }

    func testLiveGlassGroupMatchesSwiftDuringStretchAndMembershipChanges() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        func frames(_ rust: Bool) throws -> [[CGRect]] {
            try withRustUI(rust) {
                var snapshots: [[CGRect]] = []
                var groups: [NSGlassEffectContainerView] = []
                let context = glassContext(.light) { groups.append($0) }
                let (view, _) = try makeHostedView(Self.fixture("rust-page-glass"), state: [:], size: CGSize(width: 240, height: 64), native: context)
                let group = try XCTUnwrap(groups.first { $0.layer?.isDescendant(of: view.rustPage?.shownContent ?? view.content) == true }), parent = try XCTUnwrap(group.contentView)
                let first = try XCTUnwrap(parent.subviews.first)
                func capture(_ count: Int) throws {
                    XCTAssertEqual(view.rustPage?.isLive == true, rust)
                    XCTAssertTrue(group.layer?.isDescendant(of: view.rustPage?.shownContent ?? view.content) == true)
                    XCTAssertEqual(group.spacing, 5)
                    XCTAssertEqual(parent.subviews.count, count)
                    XCTAssertTrue(parent.subviews.first === first && parent.subviews.allSatisfy { $0 is NSGlassEffectView && $0.superview === parent })
                    let layer = try XCTUnwrap(group.layer)
                    snapshots.append([layer.convert(layer.bounds, to: view.layer)] + parent.subviews.compactMap { $0.layer?.frame })
                }
                try capture(3)
                XCTAssertTrue(view.hostedGlassView(id: "clip") === first)
                XCTAssertTrue(view.isGlassGrouped(id: "clip"))
                XCTAssertTrue(view.hostedGlassGroup(id: "clip")?.view === group)
                XCTAssertNotNil(view.hostedGlassFrame(id: "clip"))
                if rust { XCTAssertTrue(view.rustDeferredLayout) }
                let stretch = LoomView.glassPressTransform(size: first.frame.size, stretch: CGPoint(x: 16, y: 0))
                XCTAssertTrue(view.pressGlass(id: "clip", transform: stretch, motion: .liftOn))
                try capture(3)
                XCTAssertNotEqual(snapshots[0], snapshots[1])
                XCTAssertTrue(view.pressGlass(id: "clip", transform: nil, motion: .liftOff))
                for middle in [false, true] {
                    view.publish("middle", .bool(middle)); view.updateNow(); flush(view)
                    try capture(middle ? 3 : 2)
                }
                XCTAssertEqual(snapshots.first, snapshots.last)
                return snapshots
            }
        }
        XCTAssertEqual(try frames(true), try swiftDrawing("glass-frames"))
    }

    func testTheHostHearsTheNewHeightOfAListThatRustLaidOut() throws {
        let (view, _) = try makeHostedView("state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 30) } } }.id(\"list\")", state: [:], size: CGSize(width: 200, height: 60))
        var heights: [CGFloat] = []; view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll()?.contentSize.height ?? -1) }
        for count in [4, 9] { view.publish("rows", .list((0 ..< count).map(Value.int))); view.updateNow(); flush(view); view.rustPage?.flushPendingSync(); XCTAssertEqual(heights.last, CGFloat(count * 30)) }
        for (count, theme) in [(18, LoomTheme.light), (6, .dark)] {
            apply(theme, to: view)
            view.publish("rows", .list((0 ..< count).map(Value.int))); view.update(force: false)
            view.rustPage?.sync(.motion); flush(view)
            XCTAssertEqual(heights.last, CGFloat(count * 30))
            XCTAssertTrue(view.element(id: "list") === view.firstScroll())
        }
    }

    func testAHostedViewFollowsAJumpOfItsPage() throws {
        let source = "ScrollView { VStack(spacing: 0) { Rect().frame(height: 100); Media(\"test\").frame(width: 70, height: 30); Rect().frame(height: 400); Rect().frame(height: 30).id(\"target\"); Rect().frame(height: 400) } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 500), media: { _, _ in EmptyControl() }), hosted = try XCTUnwrap(view.natives.values.first?.view)
        XCTAssertEqual(hosted.frame.minY, 100); XCTAssertTrue(view.reveal(id: "target", animated: false, flash: false)); flush(view)
        let offset = try XCTUnwrap(view.firstScroll()).scrollOffset.y; XCTAssertGreaterThan(offset, 30); XCTAssertEqual(view.convert(hosted.bounds, from: hosted).minY, 100 - offset)
    }

    func testAHostedViewFadesWithEveryViewAroundIt() throws {
        let slot = { (name: String) in "Media(\"\(name)\").frame(width: 40, height: 40)" }
        let source = """
        state a = 1\nstate b = 1\nstate own = 1\non fade(to) { withAnimation(0.4) { a = to } }
        VStack(spacing: 0) { ZStack { ZStack { \(slot("one")).opacity(own) }.opacity(a) }.opacity(b); ScrollView { VStack(spacing: 0) { ZStack { \(slot("two")) }.opacity(a); \(slot("three")).opacity(own); Rect().frame(height: 300) } }.frame(height: 100).opacity(b); \(slot("own")); ZStack { \(slot("top")) }.opacity(a).aboveNatives() }
        """
        func play(_ isRust: Bool) throws -> [String] {
            try withRustUI(isRust) {
                var made: [String: NSView] = [:]
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 240), configure: { $0.hostedViewsFollowScroll = true; $0.mediaFollowsScroll = true }, media: { element, _ in let control = EmptyControl(layerBacked: true, followsOpacity: true); made[element.style.image ?? ""] = control.view; return control })
                XCTAssertEqual(view.rustPage?.isLive == true, isRust)
                func seen(_ layer: CALayer?) -> Float { sequence(first: layer, next: { $0?.superlayer }).prefix { $0 != nil && $0 !== view.layer }.reduce(1) { $0 * ($1?.presentation()?.opacity ?? $1?.opacity ?? 1) } }
                func look(_ step: String) -> String { view.updateNow(); flush(view); return step + ["one", "two", "three", "own", "top"].map { String(format: " %.2f", seen(made[$0]?.layer)) }.joined() + (made["one"].map { view.hitTest(view.convert(CGPoint(x: 50, y: 20), to: view.superview)) === $0 } == true ? " hit" : "") }
                made["own"]?.layer?.opacity = 0.7; var steps = [look("start")]
                for (name, value) in [("a", 0.0), ("a", 1), ("b", 0.5), ("a", 0.5), ("own", 0.5), ("own", 0), ("b", 1), ("own", 1), ("a", 1)] { view.publish(name, .double(value)); steps.append(look("\(name) \(value)")) }
                XCTAssertTrue(view.handle("fade", [.double(0)])); var between = 0
                for _ in 0 ..< 12 { _ = look(""); if case 0.05 ..< 0.95 = seen(made["one"]?.layer) { between += 1 }; RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)) }
                steps += [look("faded"), "between \(between > 2)"]
                return steps
            }
        }
        let rust = try play(true)
        XCTAssertEqual(rust, try swiftDrawing("fade"))
        XCTAssertEqual(rust.filter { $0.hasSuffix(" hit") }.count, rust.count - 1, "\(rust)")
    }

    func testARevealAskedBeforeItsRowExistsComesWithTheRow() throws {
        let source = "state rows = []\nScrollView { VStack(spacing: 0) { for row in rows key row { Rect().frame(height: 30).id(\"r\" + str(row)) } } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 90))
        view.revealWhenReady(id: "r30", flash: false); view.publish("rows", .list((0 ..< 60).map(Value.int))); view.updateNow()
        let end = Date(timeIntervalSinceNow: 2); while view.firstScroll()?.scrollOffset.y == 0, Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 0)
    }

    func testACallBarWaveIsDrawnOnTheRustPageAndKeepsItsMotion() throws {
        let (view, _) = try makeHostedView("state level = 0\nZStack { GlassWave(level: level, max: 1.5, rest: 32, colors: [\"#33c659\", \"#0078ff\"], flat: false).frame(width: 200, height: 80); Text(\"02:14\") }", state: [:], size: CGSize(width: 200, height: 80))
        let page = try XCTUnwrap(view.rustPage), root = try XCTUnwrap(page.shownContent)
        let shapes = pieces(root).flatMap { [$0, $0.mask].compactMap { $0 as? CAShapeLayer } }
        let paths = shapes.compactMap(\.path); XCTAssertFalse(paths.isEmpty)
        var now = Date().timeIntervalSince1970; page.clock = { now }
        view.publish("level", .double(1)); view.updateNow(); flush(view)
        now += 0.25; page.sync(.motion); flush(view)
        XCTAssertTrue(shapes.contains { $0.superlayer != nil }); XCTAssertNotEqual(shapes.compactMap(\.path), paths)
    }

    func testAPictureThatArrivesLaterIsShownWithoutTheSwiftRenderer() throws {
        try withTrialLog { url in
            let images = FakeImageSource(); images.synchronous = false
            let (view, _) = try makeHostedView("state n = 1\nImage(\"peer:\\(n)\").frame(width: 40, height: 40)", state: [:], size: CGSize(width: 60, height: 60), images: images)
            func shown(_ layer: CALayer) -> [CGImage] { (layer.contents.map { [$0 as! CGImage] } ?? []) + (layer.sublayers ?? []).flatMap(shown) }
            let root = try XCTUnwrap(view.rustPage?.shownContent), first = FakeImageSource.image("a"), old = try XCTUnwrap(images.loads.last); XCTAssertTrue(shown(root).isEmpty)
            old.update(first, false); XCTAssertTrue(shown(root).last === first)
            view.publish("n", .int(2)); view.updateNow(); flush(view); view.rustPage?.flushPendingSync(); XCTAssertEqual(images.cancelled, ["peer:1"])
            let second = FakeImageSource.image("bb"); old.update(second, false); XCTAssertTrue(shown(root).last === first)
            XCTAssertEqual(images.loads.last?.name, "peer:2"); images.loads.last?.update(second, false); XCTAssertTrue(shown(root).last === second)
            images.ready = true; images.synchronous = true; view.publish("n", .int(3)); view.updateNow(); flush(view); view.rustPage?.flushPendingSync()
            XCTAssertEqual(images.loads.filter { $0.name == "peer:3" }.count, 1)
            XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("draw.piece.image"))
        }
    }

    func testAClickAfterAResizeOrAChangeLeavesTheSwiftLayoutAsleep() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-page-clicks"), state: [:], size: CGSize(width: 200, height: 60)), measures = view.layoutMeasures
        func check(_ sum: Int) throws {
            for id in ["scaled", "plain"] { view.updateNow(); flush(view); let at = try XCTUnwrap(view.frame(ofElement: id)); try mouse(view, .mouseMoved, at.midX, at.midY); try click(view, CGPoint(x: at.midX, y: at.midY)) }
            XCTAssertEqual(view.value(of: "n"), .int(sum)); XCTAssertEqual(view.layoutMeasures, measures, "\(sum)")
        }
        view.setFrameSize(CGSize(width: 260, height: 90)); try check(11)
        view.publish("wide", .bool(true)); try check(22)
    }

    func testRustGlassPressTracksTheSelectedLayerUntilRelease() throws {
        hold(LoomControlTimeline.reducesMotion, { false }) { LoomControlTimeline.reducesMotion = $0 }
        let (view, _) = try makeHostedView(Self.fixture("rust-page-glass-press"), state: [:], size: CGSize(width: 80, height: 100), media: { _, _ in EmptyControl() })
        var calls: [LoomGlassPressMotion] = []
        view.externalGlassPress = { element, _, motion in
            XCTAssertEqual(element.style.id, "voice"); XCTAssertEqual(element.parent?.style.id, "voice.box")
            calls.append(motion); return true
        }
        let page = try XCTUnwrap(view.rustPage), point = try XCTUnwrap(view.frame(ofElement: "hit")).origin
        let x = point.x + 4, y = point.y + 30, measures = view.layoutMeasures
        func press() -> CABasicAnimation? { page.layers(id: "pane").compactMap { $0.animation(forKey: LoomGlassTouch.key) as? CABasicAnimation }.first }
        for end in ["outside", "cancel", "escape", "reduced", "tap"] {
            LoomControlTimeline.reducesMotion = { end == "reduced" }
            try mouse(view, .leftMouseDown, x, y)
            XCTAssertTrue(view.rustPress && view.rustDeferredLayout, end)
            XCTAssertEqual(press()?.isRemovedOnCompletion == false, end != "reduced")
            switch end {
            case "outside":
                try mouse(view, .leftMouseDragged, x + 100, y)
                XCTAssertGreaterThan((press()?.toValue as? NSValue)?.caTransform3DValue.m41 ?? 0, 0)
            case "cancel": view.cancelPressForReorder()
            case "escape": try key(view, 53)
            default: break
            }
            try mouse(view, .leftMouseUp, end == "outside" ? x + 100 : x, y)
            XCTAssertFalse(view.rustPress || press()?.isRemovedOnCompletion == false, end)
            XCTAssertEqual(view.value(of: "taps"), .int(end == "tap" ? 2 : end == "reduced" ? 1 : 0), end)
            XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(view.layoutMeasures, measures)
        }
        let voice = try XCTUnwrap(view.frame(ofElement: "voice"))
        for count in 3...4 {
            try drag(view, from: CGPoint(x: voice.midX, y: voice.midY), to: CGPoint(x: voice.midX + 1, y: voice.midY))
            XCTAssertEqual(calls, count == 3 ? [] : [.liftOn, .immediate, .immediate, .liftOff])
            XCTAssertEqual(view.value(of: "taps"), .int(count)); XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testAPressMovesTheLayersTheRustPageShows() throws {
        hold(LoomControlTimeline.reducesMotion, { false }) { LoomControlTimeline.reducesMotion = $0 }
        let source = try Self.fixture("rust-page-press")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 60))
        let page = try XCTUnwrap(view.rustPage)
        var now = Date().timeIntervalSince1970
        page.clock = { now }
        for (id, key) in [("glass", LoomGlassTouch.key), ("scale", LoomView.pressScaleKey), ("dim", "loom.pressDim")] {
            let element = try XCTUnwrap(view.element(id: id)), frame = view.rect(of: element); XCTAssertEqual(view.rustPage?.isLive, true)
            func shown() -> [CALayer] { page.layers(of: [element])[ObjectIdentifier(element)] ?? [] }
            func check(_ down: Bool) {
                if id == "glass" || !view.rustDeferredLayout {
                    XCTAssertTrue(shown().allSatisfy { ($0.animation(forKey: key)?.isRemovedOnCompletion == false) == down }, id)
                    return
                }
                flush(view)
                now += 0.4
                page.sync(.motion)
                flush(view)
                let layers = shown()
                XCTAssertFalse(layers.isEmpty, id)
                for layer in layers {
                    XCTAssertEqual(layer.transform.m11, down && id == "scale" ? 0.9 : 1, accuracy: 0.0001, id)
                    XCTAssertEqual(layer.transform.m22, layer.transform.m11, id)
                    XCTAssertEqual(layer.opacity, down && id == "dim" ? 0.5 : 1, accuracy: 0.0001, id)
                }
            }
            XCTAssertEqual(frame, view.pageRect(id: id))
            XCTAssertFalse(shown().isEmpty, id)
            try mouse(view, .leftMouseDown, frame.midX + 4, frame.midY)
            check(true)
            try mouse(view, .leftMouseUp, frame.midX + 4, frame.midY)
            check(false)
            guard id == "glass" else { continue }
            XCTAssertTrue(view.pressGlass(id: id, transform: LoomView.glassPressTransform(size: frame.size, stretch: .zero), motion: .liftOn))
            XCTAssertTrue(shown().allSatisfy { $0.animation(forKey: key)?.isRemovedOnCompletion == false }, id)
            let target = try XCTUnwrap((shown().first?.animation(forKey: key) as? CABasicAnimation)?.toValue as? NSValue).caTransform3DValue
            XCTAssertGreaterThan(target.m11, 1)
        }
    }

    func testPinnedPicturesStandAtTheirRowsOnTheRustPage() throws {
        let size = CGSize(width: 200, height: 300)
        let (list, _) = try makeHostedView("state rows = range(40)\nScrollView { List(spacing: 0) { for row in rows key row { Rect().fill(\"#808080\").frame(height: 50).fillWidth().id(\"r\\(row)\") }.rowHeight(50) } }.fillWidth().fillHeight()", state: [:], size: size)
        let pins = LoomView(document: try LoomCompiler.compile(Self.fixture("rust-page-row-pins")), theme: .light, initialState: [:], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        list.addSubview(pins); pins.updateNow(); flush(pins)
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        let dates = (0 ..< 4).map { LoomSpanPin(start: CGFloat($0 * 500), end: CGFloat($0 * 500 + 500), height: 20, line: 8) }
        let topic = LoomSpanPin(start: 100, end: 2000, height: 20, line: 8)
        func check(_ step: String, prepended: Int = 0, line: UInt = #line) throws {
            flush(list)
            XCTAssertEqual(pins.rustPage?.isLive, true, step, line: line)
            let index = Int(scroll.clampedScrollOffset(scroll.scrollPosition) / 50) + 1 - prepended
            let row = "r\(index)", page = try XCTUnwrap(list.rustPage)
            XCTAssertTrue(page.isLive, step, line: line); XCTAssertNotNil(page.rect(of: row, skipHidden: true), step, line: line)
            let drawn = try XCTUnwrap(page.layers(id: row).first, step)
            let top = CGFloat(index * 50), height = scroll.frame.height
            let model = top - drawn.convert(CGPoint.zero, to: list.layer).y
            let shown = top - (try XCTUnwrap(drawn.presentation())).convert(CGPoint.zero, to: list.layer?.presentation()).y
            func pin(_ id: String, _ expected: (CGFloat) -> CGFloat) throws {
                let element = try XCTUnwrap(pins.element(withId: id))
                let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: element), "\(step) \(id)", line: line)
                XCTAssertEqual(layer.convert(layer.bounds, to: list.layer).minY, expected(model), "\(step) \(id) model", line: line)
                XCTAssertEqual(try XCTUnwrap(layer.presentation()).convert(layer.bounds, to: list.layer?.presentation()).minY, expected(shown), "\(step) \(id) shown", line: line)
            }
            for (g, date) in dates.enumerated() {
                try pin("p\(g)") { max(date.start - $0, min(date.end - 34 - $0, height - 38)) }
                try pin("d\(g)") { date.top(at: $0) - $0 }
            }
            try pin("topic") { topic.top(at: $0, below: dates, viewport: height) - $0 }
        }
        try check("open")
        for offset in [CGFloat(260), 730, 1400] {
            list.scroll(scroll, by: offset - scroll.scrollOffset.y)
            try check("at \(offset)")
        }
        pins.publish("groups", .list([.int(0), .int(2), .int(1), .int(3)])); pins.updateNow()
        try check("changed")
        list.scroll(scroll, by: -500); try check("back")
        pins.holdRowPins()
        list.scroll(scroll, toOffset: 180, animated: false)
        pins.releaseRowPins(duration: 0.2)
        var time = CACurrentMediaTime()
        let motion = list.layerScrollMotion
        motion.glide.now = { time }
        XCTAssertTrue(motion.startPhysicsGlide(scroll, velocity: 2600))
        for frame in 1 ... 60 {
            time += 1.0 / 120
            XCTAssertTrue(motion.tickGlide())
            XCTAssertNil(list.glidePath(of: scroll))
            try check("fling \(frame)")
        }
        motion.stopGlide(touching: true)
        for y in [-24, 0, scroll.maxScrollOffset, scroll.maxScrollOffset + 24, scroll.maxScrollOffset] {
            motion.place(scroll, y); try check("edge \(y)")
        }
        list.publish("rows", .list((0 ... 40).map(Value.int))); list.updateNow()
        try check("append")
        list.setFrameSize(CGSize(width: 240, height: 360)); list.updateNow()
        try check("resize")
        list.publish("rows", .list((-5 ... 40).map(Value.int))); list.updateNow()
        try check("earlier rows", prepended: 5)
        list.setFrameSize(CGSize(width: 240, height: 276)); list.updateNow()
        try check("growing composer", prepended: 5)
    }

    func testTheRowUnderThePointerIsColouredOnTheRustPage() throws {
        let source = "state n = 0\nVStack(spacing: 0) { for i in range(0, 3) { HStack { Rect().fill(\"#0000ff\").frame(width: 12, height: 12); Text(\"row \\(i) \\(n)\") }.padding(4).fillWidth().hoverColor(\"#ff0000\").cornerRadius(6).onTap { n += 1 }.id(\"r\\(i)\") } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 90))
        func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor?.components == [1, 0, 0, 1] && layer.cornerRadius == 6 ? [layer] : []) + (layer.sublayers ?? []).flatMap(fills) }
        let root = try XCTUnwrap(view.layer), row = try XCTUnwrap(view.element(id: "r1")), frame = view.rect(of: row)
        try mouse(view, .mouseMoved, frame.midX, frame.midY, clicks: 0)
        XCTAssertEqual(view.rustPage?.isLive, true)
        let shown = fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }
        XCTAssertEqual(shown.map { view.content.convert($0.bounds, from: $0) }, [frame])
        view.runtime.set("n", .int(5)); view.updateNow(); flush(view)
        XCTAssertFalse(fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }.isEmpty)
    }

    func testAPageWithAFieldStaysAtItsEndBelowATallElement() throws {
        let (view, _) = try makeHostedView("state tall = 900\nstate draft = \"\"\nVStack(spacing: 0) { ScrollView(anchor: .bottom) { VStack(spacing: 0) { List(spacing: 0) { for i in range(200) key i { Rect().frame(width: 50, height: 90) } }; Rect().frame(width: 50, height: tall) } }.grow(); TextField(text: $draft) }", state: [:], size: CGSize(width: 300, height: 400))
        for height in [950.0, 1000, 1050] { view.runtime.set("tall", .double(height)); view.updateNow(); flush(view); XCTAssertEqual(view.rustPage?.firstVisibleRow()?.index, 200) }
    }

    func testAScrollAfterSwiftsLayoutWokeEndsWhereItDoesWithoutThat() throws {
        let lists: [(name: String, words: (Int) -> Int)] = [("short", { _ in 1 }), ("tall", { _ in 160 }), ("short, then tall", { $0 < 60 ? 1 : 160 }), ("tall, then short", { $0 < 60 ? 160 : 1 })]
        let scrolls: [(name: String, scroll: (LoomView, Element) throws -> Void)] = [
            ("an update", { view, scroll in let y = view.restingScrollOffset(of: scroll); view.updateNow(); XCTAssertEqual(scroll.scrollPosition, y, accuracy: 0.5) }),
            ("an offset", { $0.scroll($1, toOffset: 800, animated: false) }), ("the top", { $0.scroll($1, toOffset: 0, animated: false) }),
            ("the end", { $0.scroll($1, toOffset: $1.maxScrollOffset, animated: false) }), ("a step", { $0.moveScroll($1, by: -500) }),
            ("a page", { view, _ in
                view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 1, windowNumber: view.window?.windowNumber ?? 0, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: true, keyCode: 116)))
            }),
        ]
        var isBelow = false, isAbove = false
        for (list, words) in lists {
            let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: words($0)))]) })
            for (name, scrollIt) in scrolls {
                var ends: [(position: CGFloat, index: Int, place: CGFloat)] = []
                for wakes in [false, true] {
                    let (view, window) = try makeHostedView("state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }", state: ["rows": items], size: CGSize(width: 300, height: 240))
                    defer { window.close() }
                    let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), what = "\(list), \(name), wakes \(wakes)"
                    view.scroll(scroll, toOffset: 3000, animated: false); flush(view); XCTAssertTrue(view.rustDeferredLayout, what)
                    let before = scroll.scrollPosition, row = try XCTUnwrap(view.rustPage?.firstVisibleRow(), what)
                    if wakes {
                        XCTAssertNotNil(view.element(id: "r\(row.index)"), what); XCTAssertFalse(view.rustDeferredLayout, what)
                        isBelow = isBelow || scroll.scrollPosition < before - 1; isAbove = isAbove || scroll.scrollPosition > before + 1
                    }
                    try scrollIt(view, scroll); flush(view); XCTAssertTrue(view.rustDeferredLayout, what)
                    let shown = try XCTUnwrap(view.rustPage?.firstVisibleRow(), what)
                    ends.append((scroll.scrollPosition, shown.index, shown.place))
                    if name == "the top" { XCTAssertEqual(scroll.scrollPosition, 0, accuracy: 0.5, what) }
                    if name == "the end" { XCTAssertGreaterThan(scroll.scrollPosition, before + 100, what) }
                    if name == "a page" { XCTAssertLessThan(scroll.scrollPosition, before - 100, what) }
                }
                XCTAssertEqual(ends[0].position, ends[1].position, accuracy: 0.5, "\(list), \(name)")
                XCTAssertEqual(ends[0].index, ends[1].index, "\(list), \(name)"); XCTAssertEqual(ends[0].place, ends[1].place, accuracy: 0.5, "\(list), \(name)")
            }
        }
        XCTAssertTrue(isBelow); XCTAssertTrue(isAbove)
    }

    func testAScrollOfOneListLeavesTheOtherInPlaceAfterSwiftsLayoutWoke() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", names = ["left", "right"]
        let rows = Value.list((0 ..< 300).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let lists = names.map { "ScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).padding(8).fillWidth().id(\"\($0)\\(item.id)\") } } }.frame(width: 300, height: 360).id(\"\($0)\")" }
        var ends: [[CGFloat]] = []
        for wakes in [false, true] {
            let (view, window) = try makeHostedView("state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); HStack { \(lists.joined(separator: "; ")) } }", state: ["rows": rows], size: CGSize(width: 600, height: 400))
            defer { window.close() }
            let scrolls = try names.map { try XCTUnwrap(view.element(id: $0)) }
            view.scroll(scrolls[0], toOffset: 3000, animated: false); view.scroll(scrolls[1], toOffset: 2000, animated: false); flush(view)
            XCTAssertTrue(view.rustDeferredLayout); XCTAssertTrue(scrolls.allSatisfy { $0.scrollPosition > 1000 })
            if wakes { XCTAssertNotNil(view.element(id: "left\(try XCTUnwrap(view.rustPage?.firstVisibleRow()).index)")); XCTAssertFalse(view.rustDeferredLayout) }
            view.runtime.set("n", .int(1)); view.updateNow()
            view.moveScroll(scrolls[0], by: -100); flush(view)
            XCTAssertTrue(view.rustDeferredLayout)
            ends.append(scrolls.map(\.scrollPosition))
        }
        for (list, name) in names.enumerated() { XCTAssertEqual(ends[0][list], ends[1][list], accuracy: 0.5, name) }
    }

    private func removeGlidingCard(_ view: LoomView, _ isRust: Bool) throws {
        let first = try XCTUnwrap(view.element(id: "card 1")), second = try XCTUnwrap(view.element(id: "card 2"))
        scrollAndFlush(view, first, to: 120)
        XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(second, velocity: 3000), "rust \(isRust)"); flush(view)
        set("cards", Self.cards(1), in: view)
        view.layerScrollMotion.tick(1.0 / 120)
        XCTAssertEqual(first.scrollPosition, 120, accuracy: 0.01, "rust \(isRust)")
    }

    func testAListUnderACardKeepsItsPlaceWhenTheCardGoes() throws {
        let source = "state rows = []\nstate cards = []\nZStack(alignment: .topLeading) { for card in cards key card.id { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(card.name).fillWidth().fillHeight().background(.background) } }"
        try withPageDisplay(source, state: ["rows": Self.rows, "cards": Self.cards(1, 2)], size: CGSize(width: 300, height: 400), removeGlidingCard)
    }

    func testAScrollToAnOffsetShowsTheRowsOfSwiftAfterItsLayoutWoke() throws {
        let rows = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: 1 + ($0 % 5) * 6))]) })
        let swiftRows: [(offset: CGFloat, index: Int)] = [(1600, 39), (2400, 55), (800, 17)]
        func shown(wakes: Bool) throws -> [(index: Int, place: CGFloat)] {
            let (view, window) = try makeHostedView("state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { HStack { Text(item.body) }.padding(8).fillWidth().id(\"r\\(item.id)\") } } }", state: ["rows": rows], size: CGSize(width: 300, height: 240))
            defer { window.close() }
            let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
            return try swiftRows.map { offset, _ in
                view.scroll(scroll, toOffset: offset, animated: false); flush(view)
                let row = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                if wakes { XCTAssertNotNil(view.element(id: "r\(row.index)")); XCTAssertFalse(view.rustDeferredLayout) }
                return (row.index, row.place)
            }
        }
        let resting = try shown(wakes: false), woken = try shown(wakes: true)
        for (turn, swift) in swiftRows.enumerated() {
            XCTAssertEqual(woken[turn].index, resting[turn].index, "\(swift.offset)"); XCTAssertEqual(woken[turn].place, resting[turn].place, accuracy: 0.5, "\(swift.offset)")
            XCTAssertLessThanOrEqual(abs(woken[turn].index - swift.index), 2, "\(swift.offset): \(woken[turn])")
        }
    }

    private func scrollByHand(_ view: LoomView, _ dy: Int32, times: Int, at point: CGPoint = CGPoint(x: 100, y: 200)) throws {
        try sendWheel(view, 0, phase: 1, at: point)
        for _ in 0 ..< times { try sendWheel(view, dy, phase: 2, at: point) }
        try sendWheel(view, 0, phase: 4, at: point)
        view.layerScrollMotion.stopGlide(touching: false); flush(view)
    }

    private func moveMouse(_ view: LoomView) throws {
        view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: CGPoint(x: 100, y: 200), modifierFlags: [], timestamp: 1,
                                                               windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
        flush(view)
    }

    func testAScrolledListStaysInPlaceWhenARowAnswersTheMouse() throws {
        let rows = Value.list((0 ..< 300).map { .record(["id": .int($0), "h": .double(Double(30 + $0 % 5 * 10))]) })
        let list = "ScrollView { List(spacing: 4) { for row in rows key row.id { Rect().fill(\"#3a86ff\").fillWidth().frame(height: row.h).onTap { n = n + 1 }.onHover { h = h + 1 } } } }"
        let pages: [(name: String, body: String, x: CGFloat)] = [
            ("alone", list, 100),
            ("below a text", "VStack { Text(\"n \\(n)\")\n\(list).fillWidth().fillHeight() }.fillHeight()", 100),
            ("beside a sidebar", "HStack { VStack { Text(\"side\") }.frame(width: 80)\n\(list).fillWidth().fillHeight() }.fillWidth().fillHeight()", 250),
            ("in a sheet", "ZStack { Rect().fill(\"#eeeeee\").fillWidth().fillHeight()\nVStack { Text(\"sheet\")\n\(list).fillWidth().frame(height: 260) }.frame(width: 300).background(\"#ffffff\") }.fillWidth().fillHeight()", 210)
        ]
        for page in pages {
            try withPageDisplay("state rows = []\nstate n = 0\nstate h = 0\n" + page.body, state: ["rows": rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                let name = "\(page.name), rust \(isRust)"
                func offset() throws -> CGFloat { try XCTUnwrap(firstScroll(in: view.runtime.root), name).scrollPosition }
                try scrollByHand(view, -50, times: 10, at: CGPoint(x: page.x, y: 200))
                XCTAssertEqual(try offset(), 500, accuracy: 1, name)
                let row = view.rustPage?.firstVisibleRow()
                try mouse(view, .mouseMoved, page.x, 200, clicks: 0); flush(view)
                XCTAssertEqual(view.runtime.value(of: "h"), .int(1), name)
                XCTAssertEqual(try offset(), 500, accuracy: 1, name)
                try mouse(view, .leftMouseDown, page.x, 200); flush(view)
                try mouse(view, .leftMouseUp, page.x, 200); flush(view)
                XCTAssertEqual(view.runtime.value(of: "n"), .int(1), name)
                if isRust {
                    XCTAssertEqual(row?.index, 10, name); XCTAssertEqual(view.rustPage?.firstVisibleRow()?.index, row?.index, name)
                    XCTAssertEqual(view.rustPage?.firstVisibleRow()?.place, row?.place, name)
                } else { XCTAssertEqual(try offset(), 500, accuracy: 1, name) }
                try scrollByHand(view, -50, times: 2, at: CGPoint(x: page.x, y: 200))
                XCTAssertEqual(try offset(), 600, accuracy: 1, name)
            }
        }
    }

    func testAListScrolledByHandStaysInPlaceAfterTheMouseMoved() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let changes: [(name: String, moved: CGFloat, change: (LoomView) throws -> Void)] = [
            ("a value", 0, { $0.runtime.set("n", .int(1)); $0.updateNow() }),
            ("one row", 0, { _ = $0.runtime.applyListOps("rows", [.patch(key: .int(5), fields: ["body": .string("changed 5")], at: 5)]); $0.updateNow() }),
            ("wheel", 20, { try self.scrollByHand($0, -10, times: 2) }),
            ("host listens", 0, { $0.onScroll = { _ in }; $0.runtime.set("n", .int(1)); $0.updateNow() }),
            ("host stops", 0, { $0.onScroll = { _ in }; $0.runtime.set("n", .int(1)); $0.updateNow(); self.flush($0); $0.onScroll = nil; $0.runtime.set("n", .int(2)); $0.updateNow() })
        ]
        for (anchor, dy) in [("", Int32(-100)), ("anchor: .bottom", 100)] {
            let source = "state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); ScrollView\(anchor.isEmpty ? "" : "(\(anchor))") { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.id(\"list\").fillWidth().fillHeight() }.fillHeight()"
            for test in changes {
                try withPageDisplay(source, state: ["rows": rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                    let name = "\(anchor) \(test.name), rust \(isRust)", opened = try firstRow(view, count: count)
                    XCTAssertNotNil(view.element(id: "list"), name)
                    try scrollByHand(view, dy, times: 30)
                    try moveMouse(view)
                    let before = try firstRow(view, count: count)
                    XCTAssertGreaterThan(abs(before.index - opened.index), 20, name)
                    try test.change(view); flush(view)
                    let after = try firstRow(view, count: count)
                    if test.moved == 0 {
                        XCTAssertEqual(before.index, after.index, name)
                        XCTAssertEqual(before.place, after.place, accuracy: 1, name)
                    } else {
                        XCTAssertLessThanOrEqual(after.index - before.index, 1, name)
                        XCTAssertGreaterThanOrEqual(after.index, before.index, name)
                        if after.index == before.index { XCTAssertEqual(before.place - after.place, test.moved, accuracy: 1, name) }
                    }
                }
            }
        }
    }

    func testAListScrolledByHandStaysInPlaceWhenTheTextSizeChanges() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let source = "state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.id(\"list\")"
        for isMouseMoved in [false, true] {
            try withPageDisplay(source, state: ["rows": rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                try scrollByHand(view, -100, times: 30)
                if isMouseMoved { try moveMouse(view) }
                let before = try firstRow(view, count: count), theme = view.theme
                XCTAssertGreaterThan(before.index, 20, "rust \(isRust), mouse \(isMouseMoved)")
                view.theme = LoomTheme(colors: theme.colors, fontSizes: theme.fontSizes.mapValues { ($0.0 + 4, $0.1) }, isDark: theme.isDark)
                flush(view); view.updateNow(); flush(view)
                XCTAssertLessThanOrEqual(abs(try firstRow(view, count: count).index - before.index), 1, "rust \(isRust), mouse \(isMouseMoved)")
            }
        }
    }

    func testAListStaysAtTheRevealedRowWhenAValueChanges() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        for anchor in ["", "(anchor: .bottom)"] {
            let source = "state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); ScrollView\(anchor) { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.fillWidth().fillHeight() }.fillHeight()"
            try withPageDisplay(source, state: ["rows": rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                for (turn, target) in [150, 260, 42].enumerated() {
                    let name = "\(anchor) \(target), rust \(isRust)"
                    XCTAssertTrue(view.reveal(id: "r\(target)", animated: false, flash: false), name); flush(view)
                    let before = try firstRow(view, count: count)
                    XCTAssertTrue((target - 15 ... target).contains(before.index), "\(name): \(before)")
                    view.runtime.set("n", .int(turn + 1)); view.updateNow(); flush(view)
                    let after = try firstRow(view, count: count)
                    XCTAssertEqual(before.index, after.index, name)
                    XCTAssertEqual(before.place, after.place, accuracy: 1, name)
                }
            }
        }
    }

    func testTheRowUnderTheMouseIsTheShownOneWhenItIsHigherThanTheWindow() throws {
        for anchor in ["", "(anchor: .bottom)"] {
            let source = "state rows = []\nstate n = 0\nScrollView\(anchor) { List(spacing: 4) { for item in rows key item.id { VStack { Text(item.body); Spacer() }.frame(height: 700 + (item.id * 7 % 5) * 150).fillWidth().id(\"r\\(item.id)\") } } }"
            let (view, window) = try makeHostedView(source, state: ["rows": Self.rows], size: CGSize(width: 420, height: 400))
            defer { window.close() }
            try scrollByHand(view, anchor.isEmpty ? -100 : 100, times: 126)
            for turn in 0 ..< 3 {
                let shown = try XCTUnwrap(view.rustPage?.firstVisibleRow(), anchor)
                XCTAssertLessThan(shown.place, 0, anchor)
                try moveMouse(view)
                let row = view.rect(of: try XCTUnwrap(view.element(id: "r\(shown.index)"), anchor))
                XCTAssertEqual(row.minY, shown.place, accuracy: 1, "\(anchor) \(turn)")
                view.runtime.set("n", .int(turn + 1)); view.updateNow(); flush(view)
                let after = try XCTUnwrap(view.rustPage?.firstVisibleRow(), anchor)
                XCTAssertEqual(after.index, shown.index, anchor)
                XCTAssertEqual(after.place, shown.place, accuracy: 1, anchor)
            }
        }
    }

    func testSpokenCommandsExpireAcrossAReorderAndRemoval() throws {
        let (view, _) = try makeHostedView("state rows = [1,2]\nstate count = 0\nVStack(spacing: 0) { for row in rows key row { Text(\"Same\").frame(width: 100, height: 40).accessibilityAction(count == 0 ? [\"Choose\"] : [\"Delete\"]) { count += row } }; Text(\"hidden value\").accessibility(role: \"sensitive\"); Spacer() }", state: [:], size: CGSize(width: 100, height: 120))
        func rows() throws -> [LoomAccessibilityElement] {
            view.updateNow(); flush(view); XCTAssertEqual(view.rustPage?.isLive, true)
            return try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement]).filter { $0.accessibilityLabel() == "Same" }
        }
        var calls = 0
        view.hostAccessibilityActions[#selector(NSAccessibilityProtocol.accessibilityPerformPress)] = { calls += 1; return false }
        XCTAssertFalse(view.accessibilityPerformPress()); XCTAssertEqual(calls, 1)
        let old = try rows(), second = try XCTUnwrap(old.last), held = try XCTUnwrap(second.accessibilityCustomActions()?.first)
        XCTAssertEqual(old.count, 2)
        view.runtime.set("rows", .list([.int(2), .int(1)]))
        let moved = try XCTUnwrap(rows().first), removed = try XCTUnwrap(moved.accessibilityCustomActions()?.first)
        XCTAssertTrue(moved === second); XCTAssertEqual(held.handler?(), false)
        view.runtime.set("rows", .list([.int(1)]))
        let fresh = try XCTUnwrap(rows().first)
        XCTAssertEqual(removed.handler?(), false); XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
        let choose = try XCTUnwrap(fresh.accessibilityCustomActions()?.first)
        XCTAssertEqual(choose.handler?(), true); XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
        XCTAssertEqual(choose.handler?(), false); XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
    }

    func testDeferredSwiftLayoutSupportsClickAccessibilityAndText() throws {
        let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: 1 + ($0 % 5) * 6))]) })
        func labels(_ items: [Any]) -> [String] { items.flatMap { ($0 as? NSAccessibilityElement).map { [$0.accessibilityLabel(), $0.accessibilityValue() as? String].compactMap { $0 } + labels($0.accessibilityChildren() ?? []) } ?? [] } }
        let src = "state rows = []\nstate picked = -1\nScrollView { List(spacing: 4) { for item in rows key item.id { HStack { Text(item.body).id(\"t\\(item.id)\") }.padding(8).fillWidth().onTap { picked = item.id }.id(\"r\\(item.id)\") } } }"
        let (view, _) = try makeHostedView(src, state: ["rows": items], size: CGSize(width: 300, height: 240))
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
        view.scroll(scroll, toOffset: 1600, animated: false); flush(view)
        _ = view.runtime.applyListOps("rows", [.patch(key: .int(5), fields: ["body": .string("updated 5")], at: 5)])
        view.updateNow(); flush(view)
        XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
        let shown = try XCTUnwrap(view.rustPage?.firstVisibleRow()); XCTAssertGreaterThan(shown.index, 10)
        try click(view, CGPoint(x: 150, y: shown.place + 14))
        XCTAssertEqual(view.runtime.value(of: "picked"), .int(shown.index))
        view.scroll(scroll, toOffset: 2400, animated: false); flush(view); XCTAssertTrue(view.rustDeferredLayout)
        let shownForText = try XCTUnwrap(view.rustPage?.firstVisibleRow())
        XCTAssertNotNil(view.element(id: "t\(shownForText.index)"))
        XCTAssertTrue(labels(view.accessibilityChildren() ?? []).contains { $0.hasPrefix("row \(shownForText.index) ") })
        view.scroll(scroll, toOffset: 800, animated: false); flush(view); XCTAssertTrue(view.rustDeferredLayout)
        let shownForAx = try XCTUnwrap(view.rustPage?.firstVisibleRow())
        XCTAssertTrue(labels(view.accessibilityChildren() ?? []).contains { $0.hasPrefix("row \(shownForAx.index) ") })
    }

    private func fieldLayers(_ view: LoomView) throws -> [(name: String, layer: CALayer)] {
        try ["search", "tokens"].map { id in
            let element = try XCTUnwrap(view.element(id: id)), control = view.nativeControl(for: element)
            let layer = (control as? LoomSearchFieldControl)?.search.layer ?? (control as? LoomTokenFieldControl)?.field.layer
            return (id, try XCTUnwrap(layer))
        }
    }

    private func assertFieldsAreSeen(_ view: LoomView, live: Bool = true, _ step: String, line: UInt = #line) throws {
        XCTAssertEqual(view.rustPage?.isLive, live, step, line: line)
        for (name, layer) in try fieldLayers(view) {
            let above = Array(sequence(first: layer, next: \.superlayer))
            XCTAssertTrue(above.contains { $0 === view.layer }, "\(step): \(name) is outside of the view", line: line)
            XCTAssertTrue(above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, "\(step): \(name) is hidden", line: line)
            XCTAssertEqual(layer.superlayer is FieldLayer, live, "\(step): \(name) is in the wrong layer", line: line)
            let shown = layer.convert(layer.bounds, to: view.content), place = view.rect(of: try XCTUnwrap(view.element(id: name)))
            XCTAssertEqual(shown.minY, place.minY, accuracy: 1, "\(step): \(name)", line: line)
        }
    }

    func testFieldsStayInTheRustLayerWhileThePageIsLive() throws {
        let size = CGSize(width: 300, height: 240)
        let (view, _) = try makeHostedView(Self.fixture("rust-page-fields"), state: [:], size: size), (other, _) = try makeHostedView(Self.fixture("rust-page-fields"), state: [:], size: size)
        XCTAssertEqual(view.renderPasses, LoomSwiftTrial.enabled ? 0 : 1)
        if LoomSwiftTrial.enabled { XCTAssertEqual(view.layoutMeasures, 0) }
        func update(_ step: String, live: Bool = true, line: UInt = #line) throws {
            for turn in 1 ... 2 { view.updateNow(); flush(view); try assertFieldsAreSeen(view, live: live, "\(step), update \(turn)", line: line) }
        }
        try assertFieldsAreSeen(view, "opened")
        try update("no change")
        let list = try XCTUnwrap(view.element(id: "list"))
        for offset in [3.0, 17, 0] {
            view.scroll(list, toOffset: offset, animated: false); flush(view)
            try assertFieldsAreSeen(view, "scrolled to \(offset)")
            try update("scrolled to \(offset)")
        }
        view.runtime.set("count", .int(1)); try update("a value")
        view.theme = .dark; flush(view); try assertFieldsAreSeen(view, "dark"); try update("dark")
        other.updateNow(); flush(other); try assertFieldsAreSeen(other, "the other page")
        view.runtime.set("dashed", .bool(true)); try update("refused", live: false)
        view.runtime.set("dashed", .bool(false)); try update("still refused", live: false)
        view.theme = .light; flush(view); try update("live again")
        try assertFieldsAreSeen(other, "the other page")
    }

    func testAHalfTypedQueryOutlivesUpdatesAndARefusal() throws {
        let (view, window) = try makeHostedView(Self.fixture("rust-page-fields"), state: [:], size: CGSize(width: 300, height: 240))
        let field = try XCTUnwrap(view.searchField(for: try XCTUnwrap(view.element(id: "search"))))
        field.focus()
        let input = try XCTUnwrap(field.input), none = NSRange(location: NSNotFound, length: 0)
        input.insertText("abc", replacementRange: none)
        input.setMarkedText("ni", selectedRange: NSRange(location: 1, length: 1), replacementRange: none)
        func check(_ step: String, line: UInt = #line) {
            XCTAssertTrue(window.firstResponder === input, step, line: line)
            XCTAssertEqual(input.string, "abcni", step, line: line)
            XCTAssertEqual(input.markedRange(), NSRange(location: 3, length: 2), step, line: line)
            XCTAssertEqual(input.selectedRange(), NSRange(location: 4, length: 1), step, line: line)
        }
        check("typed")
        for _ in 0 ..< 2 { view.updateNow(); flush(view); try assertFieldsAreSeen(view, "typed"); check("updated") }
        view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
        try assertFieldsAreSeen(view, live: false, "refused"); check("refused")
        view.runtime.set("dashed", .bool(false)); view.theme = .dark; view.updateNow(); flush(view)
        try assertFieldsAreSeen(view, "live again"); check("live again")
    }

    func testAPresentedFieldIsSeenInItsHost() throws {
        let source = "state query = \"\"\nZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { SearchField(\"Search\", text: $query).id(\"search\").frame(width: 160, height: 32) }.frame(width: 200, height: 120).background(\"#ffffff\").margin(leading: 50, top: 40).id(\"container\") }.frame(width: 300, height: 240)"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 300, height: 240))
        let container = try XCTUnwrap(view.element(id: "container")), host = LoomPresentationHost(frame: view.layoutFrame(of: container))
        view.addSubview(host)
        view.setPresentationHosts([(container, host)])
        let field = try XCTUnwrap(view.searchField(for: try XCTUnwrap(view.element(id: "search"))))
        for turn in 1 ... 3 {
            view.updateNow(); flush(view)
            XCTAssertEqual(view.rustPage?.isLive, true)
            let above = Array(sequence(first: field.layer, next: \.superlayer))
            XCTAssertTrue(above.contains { $0 === host.layer }, "update \(turn)")
            XCTAssertTrue(above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, "update \(turn)")
        }
    }

    private func withHostedPicture(_ body: (LoomView, @escaping (Bool, String) -> Void) throws -> Void) throws {
        let art = CALayer(), picture = CALayer(), hosted = LoomHostedArtwork(art, playsMedia: false)
        art.addSublayer(picture)
        let source = "state shown = true\nstate dashed = false\nstate count = 0\nZStack { if shown { Media(\"own:picture\").frame(width: 40, height: 40) }\nText(\"count \\(count)\")\nif dashed { Rect().border(.red, 2, dash: [4, 2]).frame(width: 40, height: 20) } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 120, height: 80), layers: { $0.style.image == "own:picture" ? hosted : nil })
        try body(view) { shown, step in
            XCTAssertTrue(art.sublayers?.first === picture, "\(step): the layer of the host is empty")
            let above = Array(sequence(first: picture as CALayer, next: \.superlayer))
            XCTAssertEqual(above.contains { $0 === view.layer } && above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, shown, step)
        }
    }

    func testLateHostedPictureFactoryReplacesTheMissingAnswerOnce() throws {
        var asks = 0
        let (view, _) = try makeHostedView(#"Media("still").frame(width: 40, height: 40)"#, state: [:], size: CGSize(width: 44, height: 44), layers: { _ in asks += 1; return nil })
        let picture = CALayer()
        view.hostedLayers = { _ in asks += 1; return LoomHostedArtwork(picture, playsMedia: false) }
        view.updateNow(); flush(view)
        XCTAssertEqual(view.rustPage?.isLive, true)
        XCTAssertNotNil(picture.superlayer)
        XCTAssertEqual(asks, 2)
    }

    func testHostedMediaDoesNotRequestSwiftDrawing() throws {
        try withTrialLog { url in
            try withHostedPicture { view, check in
                XCTAssertEqual(view.rustPage?.isLive, true)
                check(true, "opened")
                XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tdraw.piece.media"))
            }
        }
    }

    func testAHostedLayerComesBackWithItsPicture() throws {
        try forEachDisplay { isOn in
            try withHostedPicture { view, check in
                XCTAssertEqual(view.rustPage?.isLive ?? false, isOn)
                check(true, "opened, rust \(isOn)")
                for turn in 1 ... 2 {
                    view.runtime.set("shown", .bool(false)); view.updateNow(); flush(view); check(false, "left \(turn), rust \(isOn)")
                    view.runtime.set("shown", .bool(true)); view.updateNow(); flush(view); check(true, "back \(turn), rust \(isOn)")
                    view.runtime.set("count", .int(turn)); view.updateNow(); flush(view); check(true, "another value \(turn), rust \(isOn)")
                }
            }
        }
    }

    func testTheHandOverButtonsFollowsTheHostsSetting() throws {
        let old = LoomView.buttonPointer
        defer { LoomView.buttonPointer = old }
        try exercisePage(Self.fixture("rust-page-changing-width")) { page in
            let frame = try XCTUnwrap(page.frame(ofElement: "target"))
            let point = CGPoint(x: frame.midX, y: frame.midY)
            for hand in [false, true, false] {
                LoomView.buttonPointer = hand
                LoomRustPage.isOn = true
                let answer = try XCTUnwrap(page.rustPage?.pointer(2, at: point, window: point, flags: 0, extra: [.null, .bool(false)]))
                XCTAssertEqual(answer.cursor, hand ? "pointingHand" : "")
            }
        }
    }

    func testAHostedLayerStaysInTheRustPageWhenSwiftDrawsAgain() throws {
        try withHostedPicture { view, check in
            let filter = view.hostedLayerFilter
            for turn in 1 ... 2 {
                view.hostedLayerFilter = filter; flush(view)
                XCTAssertEqual(view.rustPage?.isLive, true); check(true, "drawn again \(turn)")
                view.runtime.set("count", .int(turn)); view.updateNow(); flush(view); check(true, "another value \(turn)")
            }
            view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
            XCTAssertEqual(view.rustPage?.isLive, false); check(true, "refused after it was drawn again")
        }
    }

    func testAHostedLayerIsSeenAfterARefusalAndAfterIt() throws {
        try withHostedPicture { view, check in
            view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
            XCTAssertEqual(view.rustPage?.isLive, false); check(true, "refused")
            view.runtime.set("count", .int(1)); view.updateNow(); flush(view); check(true, "refused, another value")
            view.runtime.set("dashed", .bool(false)); view.theme = .dark; view.updateNow(); flush(view)
            XCTAssertEqual(view.rustPage?.isLive, true); check(true, "live again")
        }
    }

    private func mouse(_ view: LoomView, _ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1) throws {
        send(type, to: view, CGPoint(x: x, y: y), clicks: clicks, at: ProcessInfo.processInfo.systemUptime)
    }
    private func click(_ view: LoomView, _ at: CGPoint, clicks: Int = 1) throws { for type in [.leftMouseDown, .leftMouseUp] as [NSEvent.EventType] { try mouse(view, type, at.x, at.y, clicks: clicks) } }

    private func drag(_ view: LoomView, from: CGPoint, to: CGPoint) throws {
        try mouse(view, .leftMouseDown, from.x, from.y)
        try mouse(view, .leftMouseDragged, (from.x + to.x) / 2, (from.y + to.y) / 2)
        try mouse(view, .leftMouseDragged, to.x, to.y)
        try mouse(view, .leftMouseUp, to.x, to.y)
    }

    private func picture(_ view: LoomView) throws -> NSBitmapImageRep {
        flush(view)
        return try coreAnimationImage(of: try XCTUnwrap(view.layer))
    }

    private func differing(_ a: NSBitmapImageRep, _ b: NSBitmapImageRep) throws -> Int {
        XCTAssertEqual([a.pixelsWide, a.pixelsHigh], [b.pixelsWide, b.pixelsHigh])
        var count = 0
        for y in 0 ..< min(a.pixelsHigh, b.pixelsHigh) {
            for x in 0 ..< min(a.pixelsWide, b.pixelsWide) {
                let one = try XCTUnwrap(a.colorAt(x: x, y: y)), other = try XCTUnwrap(b.colorAt(x: x, y: y))
                let most = max(abs(one.redComponent - other.redComponent), abs(one.greenComponent - other.greenComponent), abs(one.blueComponent - other.blueComponent))
                if most > 0.06 { count += 1 }
            }
        }
        return count
    }

    func testRaisedGridHeaderStaysAboveNativeMediaDuringScroll() throws {
        try withPageDisplay { _ in
            let scene = EmptyControl(layerBacked: true); scene.view.layer?.backgroundColor = NSColor.white.cgColor
            let (view, _) = try makeHostedView(Self.fixture("rust-raised-grid"), state: [:], size: CGSize(width: 400, height: 520), configure: {
                $0.animatesEnteringListMoves = true; $0.aboveNativesInScrolls = true; $0.setScrollInsets(top: 56, bottom: 0)
            }, media: { _, _ in scene })
            XCTAssertTrue(view.rustDeferredLayout)
            let scroll = try XCTUnwrap(view.firstScroll())
            for (i, offset) in [0, 60, 200, scroll.maxScrollOffset].enumerated() {
                scrollAndFlush(view, scroll, to: offset)
                let header = try LoomUITests.picture(of: XCTUnwrap(view.layer), CGRect(x: 0, y: 0, width: 384, height: 200), scale: 1)
                XCTAssertEqual(header, try swiftPixels("raised-\(i)", count: header.count), "offset \(offset)")
            }
            XCTAssertEqual(view.rustPage?.isLive, true)
            let root = try XCTUnwrap(view.rustPage?.shownContent)
            scrollAndFlush(view, scroll, to: 0); scrollAndFlush(view, scroll, to: 4)
            for step in 1...60 {
                let old = pieces(root).map { ($0, $0.position, $0.bounds, $0.contents as AnyObject?) }
                scrollAndFlush(view, scroll, to: CGFloat(4 + step))
                XCTAssertEqual(old.filter { $0.0.bounds != $0.2 || $0.0.position != $0.1 }.count, 1)
                XCTAssertTrue(old.allSatisfy { $0.0.contents as AnyObject? === $0.3 })
            }
            XCTAssertEqual(scroll.scrollPosition, 64)
        }
    }

    private func checkSameAsSwift(_ source: String, state: [String: Value] = [:], size: CGSize = CGSize(width: 240, height: 160), theme: LoomTheme = .light,
                                  _ steps: [(name: String, marks: Bool?, body: (LoomView) throws -> Void)]) throws {
        let swift = try picturesFromSwift(nextSample())
        var rust: [NSBitmapImageRep] = []
        try withPageDisplay { isRust in
            let (view, window) = try makeHostedView(source, state: state, size: size)
            view.theme = theme
            view.setDeveloperRasterScale(1)
            view.updateNow()
            window.backgroundColor = theme.isDark ? .black : .white
            rust.append(try picture(view))
            for step in steps { try step.body(view); rust.append(try picture(view)) }
            XCTAssertEqual(view.rustPage?.isLive == true, isRust)
        }
        XCTAssertEqual(swift.count, rust.count)
        XCTAssertLessThan(try differing(swift[0], rust[0]), 12, "open")
        for (index, step) in steps.enumerated() {
            XCTAssertLessThan(try differing(swift[index + 1], rust[index + 1]), 12, step.name)
            if let marks = step.marks { XCTAssertEqual(try differing(rust[index + 1], rust[0]) > 100, marks, step.name) }
        }
    }

    func testCardGradientFollowsItsHostSpace() throws {
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(Self.fixture("rust-card-space"), theme: theme, [
                ("unbound", nil, { self.set("colored", .bool(true), in: $0) }),
                ("bound", true, { $0.setGradientSpace("card", offset: 0) { theme.color(nil, default: $0 < 60 ? "accent" : "text") } }),
                ("moved", true, { $0.setGradientSpaceOffset("card", -40) }),
                ("removed", nil, { $0.removeGradientSpace("card") }),
                ("plain", false, { self.set("colored", .bool(false), in: $0) })
            ])
        }
    }

    func testAPageThatFallsBackToSwiftIsShownAtOnce() throws {
        try withRustUI {
            let (view, _) = try makeHostedView("VStack { Rect().fill(\"#3399ff\").frame(height: 60); Text(\"Row\") }.frame(height: 120)", state: [:], size: CGSize(width: 200, height: 120))
            let before = try picture(view)
            XCTAssertTrue(LoomRustFree(try XCTUnwrap(view.runtime.pageSession?.handle).id))
            for height in [130.0, 120] { view.setFrameSize(CGSize(width: 200, height: height)); view.updateNow(); flush(view) }
            let after = try picture(view)
            XCTAssertEqual(view.rustPage?.hasFailed, true)
            XCTAssertEqual(try differing(before, after), 0)
        }
    }

    func testSelectedLettersAreMarkedAsInSwift() throws {
        let words = "Some words to select in a text that needs more than one line"
        let page = { (text: String) in "state body = \"\(text)\"\nVStack(alignment: .leading) { Text(body).size(15).selectable().padding(6).background(\"#8080ff40\").id(\"t\") }.padding(12).fillWidth()" }
        func point(_ view: LoomView, _ x: CGFloat, _ y: CGFloat) throws -> CGPoint {
            let frame = view.absoluteFrame(try XCTUnwrap(view.element(id: "t")))
            return CGPoint(x: frame.minX + x, y: frame.minY + y)
        }
        let whole = { (view: LoomView) in try self.drag(view, from: point(view, 18, 14), to: point(view, 110, 40)) }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page(words), theme: theme, [
                ("drag over two lines", true, whole),
                ("press elsewhere", false, { try self.drag($0, from: CGPoint(x: 200, y: 156), to: CGPoint(x: 200, y: 156)) }),
                ("two clicks", true, {
                    let place = try point($0, 60, 14)
                    for clicks in 1 ... 2 { try self.click($0, place, clicks: clicks) }
                }),
                ("another text", true, { $0.runtime.set("body", .string("Other words")); $0.updateNow() }),
            ])
        }
        try checkSameAsSwift(page("\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD} abc \u{5D8}\u{5E7}\u{5E1}\u{5D8} \u{5D0}\u{5E8}\u{5D5}\u{5DA} \u{5DE}\u{5D0}\u{5D5}\u{5D3} \u{5DC}\u{5D1}\u{5D7}\u{5D9}\u{5E8}\u{5D4}"), [("right to left", true, whole)])
        for place in ["Text(\"Some words\").size(15).selectable().id(\"t\").hoverColor(\"#ffd000\")", "VStack { Text(\"Some words\").size(15).selectable().id(\"t\") }.padding(6).hoverColor(\"#ffd000\")"] {
            try checkSameAsSwift("VStack(alignment: .leading) { \(place) }.padding(12).fillWidth()", [
                ("selected without the pointer", true, { $0.setTextSelection(try XCTUnwrap($0.element(id: "t")), NSRange(location: 0, length: 4)) }),
                ("the pointer colours what is below it", true, { view in
                    let over = try point(view, 20, 8)
                    try self.mouse(view, .mouseMoved, over.x, over.y)
                    RunLoop.main.run(until: Date().addingTimeInterval(0.3))
                }),
            ])
        }
        try checkSameAsSwift(page(words), [("selected", true, whole), ("narrower", nil, { $0.setFrameSize(CGSize(width: 200, height: 160)); $0.updateNow() })])
    }

    func testTheMarkOfSelectedLettersMovesWithItsRow() throws {
        let rows = Value.list((0 ..< 60).map { .record(["id": .int($0), "body": .string("row \($0) with some words")]) })
        let source = "state rows = []\nScrollView { List(spacing: 4) { for row in rows key row.id { VStack { Text(row.body).selectable().id(\"t\\(row.id)\") }.padding(8).fillWidth().background(\"#e0f0e0\") } } }"
        let scroll = { (by: CGFloat) in { (view: LoomView) in view.scroll(try XCTUnwrap(self.firstScroll(in: view.runtime.root)), toOffset: by, animated: false) } }
        try checkSameAsSwift(source, state: ["rows": rows], [
            ("selected", true, {
                let frame = $0.absoluteFrame(try XCTUnwrap($0.element(id: "t1")))
                try self.drag($0, from: CGPoint(x: frame.minX + 2, y: frame.midY), to: CGPoint(x: frame.minX + 80, y: frame.midY))
            }),
            ("scrolled", true, scroll(20)),
            ("back", true, scroll(0)),
            ("away", true, scroll(900)),
            ("cleared", false, { $0.clearTextSelection(); try scroll(0)($0) }),
        ])
    }

    func testFocusedSegmentsKeepArrowsBeforeWindowShortcuts() throws {
        let (view, _) = try makeHostedView(#"""
        state tab = 0
        Segments(titles: ["One", "Two"], binding: $tab).onChange { emit("pick", newValue) }
        on key(name) { emit("shortcut", name) }
        """#, state: [:], size: CGSize(width: 200, height: 56))
        var calls: [String] = []
        view.routesKeys = true
        view.onEmit = { name, _ in calls.append(name) }
        try key(view, 48, "\t")
        XCTAssertTrue(view.reservesNavigationKey("right"))
        XCTAssertFalse(view.reservesNavigationKey("up"))
        try key(view, 124, "\u{f703}")
        try key(view, 126, "\u{f700}")
        XCTAssertEqual(calls, ["pick", "shortcut"])
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(1))
        XCTAssertEqual(view.rustPage?.isLive, true)
    }

    func testBackTabAndDeletionDoNotChangeKeyRecipients() throws {
        let source = #"""
        state rows = [1, 2, 3]
        VStack { for i in rows key i { Rect().frame(width: 80, height: 40).onTap { emit("pick", i) }.disabled(i == 2).id("same") } }
        """#
        let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 160, height: 180))
        var calls: [Value] = []
        view.onEmit = { _, args in calls += args }
        try key(view, 48, "\t")
        let first = try XCTUnwrap(view.rustPage?.tabRing()?.frame)
        try key(view, 48, "\t")
        XCTAssertGreaterThan(try XCTUnwrap(view.rustPage?.tabRing()?.frame.minY), first.maxY)
        try key(view, 48, "\t", flags: .shift)
        window.setContentSize(CGSize(width: 180, height: 220)); view.updateNow(); flush(view)
        try key(view, 36, "\r")
        view.set("rows", .list([.int(2), .int(3)])); view.updateNow(); flush(view)
        try key(view, 53, "\u{1b}")
        XCTAssertNil(view.focused)
        XCTAssertEqual(calls, [.int(1)])
        XCTAssertEqual(view.rustPage?.isLive, true)
    }

    func testFocusAVisibleRowWithoutRealizingItsList() throws {
        let trial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = true; defer { LoomSwiftTrial.enabled = trial }
        try exercisePage(Self.fixture("rust-page-tab-reveal"), state: ["rows": Self.rows]) { page in
            let before = page.layoutMeasures, expected = try picturesFromSwift("focus")
            for i in 0...6 {
                if i == 0 { scrollAndFlush(page, try XCTUnwrap(page.firstScroll()), to: 34) }
                try key(page, 48, "\t"); page.updateNow(); page.rustPage?.flushPendingSync(); XCTAssertEqual(page.focused?.style.id, "r\(i)")
                if i == 0 { XCTAssertEqual(page.value(of: "y")?.asDouble, 25) }
                XCTAssertLessThan(try differing(expected[i], picture(page)), 12, "row \(i)")
            }
            try key(page, 36, "\r"); XCTAssertEqual(page.value(of: "picked"), .int(6))
            try key(page, 53, "\u{1b}"); XCTAssertNil(page.focused)
            try key(page, 48, "\t"); XCTAssertNotNil(page.focused)
            page.set("rows", .list([])); page.updateNow(); XCTAssertNil(page.focused)
            XCTAssertEqual(page.layoutMeasures, before)
        }
    }

    func testTheFocusRingIsShownAsInSwift() throws {
        let page = try Self.fixture("rust-page-focus")
        let tab = { (forward: Bool) in { (view: LoomView) in view.moveFocus(forward: forward) } }
        let scroll = { (by: CGFloat) in { (view: LoomView) in view.scroll(try XCTUnwrap(self.firstScroll(in: view.runtime.root)), toOffset: by, animated: false) } }
        func move(_ id: String, _ flags: NSEvent.ModifierFlags = []) -> (LoomView) throws -> Void {
            { view in
                try self.key(view, 48, "\t", flags: flags); view.updateNow()
                XCTAssertEqual(view.focused?.style.id, id)
                XCTAssertEqual(view.rustDeferredLayout, view.rustPage?.isLive == true)
            }
        }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page, theme: theme, [
                ("tab", true, move("b0")), ("next", true, move("b1")), ("shift-tab", true, move("b0", .shift)),
                ("return", true, { try self.key($0, 36, "\r"); XCTAssertEqual($0.value(of: "taps"), .int(1)) }),
                ("escape", false, { try self.key($0, 53, "\u{1b}"); XCTAssertNil($0.focused) }),
                ("first", true, tab(true)),
                ("second", true, tab(true)),
                ("first again", true, tab(false)),
                ("scrolled", true, scroll(30)),
                ("cut by the scroll view", true, scroll(16)),
                ("out of sight", true, scroll(200)),
                ("back", true, scroll(0)),
                ("lower", true, { $0.runtime.set("high", .int(25)); $0.updateNow() }),
                ("higher", true, { $0.runtime.set("high", .int(0)); $0.updateNow() }),
                ("no focus", false, { $0.focus(nil) }),
            ])
        }
        let (view, _) = try makeHostedView(page, state: [:], size: CGSize(width: 240, height: 160))
        view.moveFocus(forward: true); flush(view)
        XCTAssertFalse(view.focusRing.superlayer == nil || view.focusRing.superlayer === view.content)
        view.scroll(try XCTUnwrap(firstScroll(in: view.runtime.root)), toOffset: 20, animated: false); flush(view)
        XCTAssertTrue(view.rustDeferredLayout)
        view.focus(nil); view.updateNow(); flush(view)
        XCTAssertTrue(view.focusRing.isHidden)
        view.scroll(try XCTUnwrap(firstScroll(in: view.runtime.root)), toOffset: 0, animated: false); flush(view)
        XCTAssertTrue(view.rustDeferredLayout)
    }

    func testTheScrollBarIsShownAsInSwift() throws {
        let rows = "List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth().background(i % 2 == 0 ? \"#8080ff40\" : \"#ffffff00\") } }"
        let page = "state high = 20\nZStack(alignment: .topTrailing) { VStack(spacing: 0) { Rect().fill(\"#30a030\").frame(height: high).fillWidth(); ScrollView { \(rows) }.fillWidth().fillHeight() }.fillWidth().fillHeight(); Rect().fill(\"#ff8000\").frame(width: 30, height: 40) }.fillWidth().fillHeight()"
        let hold = ScrollLayer.scheduleIndicatorWork
        defer { ScrollLayer.scheduleIndicatorWork = hold }
        ScrollLayer.scheduleIndicatorWork = { _, _ in }
        func scroll(_ to: CGFloat) -> (LoomView) throws -> Void {
            { view in
                let scroll = try XCTUnwrap(self.firstScroll(in: view.runtime.root))
                let from = scroll.scrollOffset.y
                for y in Array(stride(from: from, to: to, by: to < from ? -80 : 80)) + [to] {
                    view.scroll(scroll, toOffset: y, animated: false)
                    settle()
                }
                view.didAutoscroll(scroll)
                settle()
            }
        }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page, theme: theme, [
                ("wheel", true, { view in
                    view.scrollWheel(with: wheel(dy: -30, phase: 1), at: CGPoint(x: 100, y: 100))
                    for _ in 0 ..< 3 { view.scrollWheel(with: wheel(dy: -30, phase: 2), at: CGPoint(x: 100, y: 100)) }
                    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                }),
                ("under what lies above the list", true, scroll(60)),
                ("middle", true, scroll(700)),
                ("lower list", true, { $0.runtime.set("high", .int(50)); $0.updateNow() }),
                ("moved again", true, scroll(760)),
            ])
            try checkSameAsSwift(page, theme: theme, [
                ("smaller", nil, { $0.setFrameSize(CGSize(width: 200, height: 140)); $0.updateNow() }),
                ("moved", nil, scroll(60)),
                ("pointer over it", nil, { view in
                    view.layerScrollMotion.hover(at: CGPoint(x: 196, y: 100))
                    RunLoop.main.run(until: Date().addingTimeInterval(0.4))
                }),
            ])
        }
        try checkSameAsSwift("ScrollView { \(rows) }.scrollIndicators(false)", [("switched off", true, scroll(60))])
        let lined = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Spacer(); Rect().fill(\"#ff8000\").frame(width: 12, height: 20) }.frame(height: 30).fillWidth().background(\"#c0c0ff\").border(\"#000000\", bottom: 1) } } }.fillWidth().fillHeight()"
        try checkSameAsSwift(lined, [("over the last row with a line", true, scroll(1700))])
        try checkSameAsSwift("ScrollView { \(rows) }", [("page down", true, { try self.pageDown($0) })])
        try checkSameAsSwift("ScrollView { \(rows) }", [
            ("knob held", nil, { try self.mouse($0, .leftMouseDown, 236, 12); RunLoop.main.run(until: Date().addingTimeInterval(0.4)) }),
            ("knob dragged", true, { try self.mouse($0, .leftMouseDragged, 236, 80); settle() }),
            ("knob released", true, { try self.mouse($0, .leftMouseUp, 236, 80); settle() }),
        ])
    }

    private func pageDown(_ view: LoomView) throws {
        try key(view, 121)
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
    }

    func testKeysAndDragsShowTheScrollBarAtThePlacesOfSwift() throws {
        let schedule = ScrollLayer.scheduleIndicatorWork
        defer { ScrollLayer.scheduleIndicatorWork = schedule }
        ScrollLayer.scheduleIndicatorWork = { _, _ in }
        let source = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth() } } }"
        let keys: [(String, CGFloat, CGRect, (LoomView) throws -> Void)] = [
            ("page down", 136, CGRect(x: 235, y: 11.28, width: 3, height: 24), { try self.pageDown($0) }),
            ("page down again", 272, CGRect(x: 235, y: 22.56, width: 3, height: 24), { try self.pageDown($0) }),
        ]
        let pointer: [(String, CGFloat, CGRect, (LoomView) throws -> Void)] = [
            ("knob held", 0, CGRect(x: 231, y: 0, width: 7, height: 24), { try self.mouse($0, .leftMouseDown, 236, 12); settle() }),
            ("knob dragged", 820, CGRect(x: 231, y: 68, width: 7, height: 24), { try self.mouse($0, .leftMouseDragged, 236, 80); settle() }),
            ("knob released", 820, CGRect(x: 231, y: 68, width: 7, height: 24), { try self.mouse($0, .leftMouseUp, 236, 80); settle() }),
            ("press below the knob", 956, CGRect(x: 231, y: 79.28, width: 7, height: 24), {
                try self.mouse($0, .leftMouseDown, 236, 150); settle(); try self.mouse($0, .leftMouseUp, 236, 150)
                RunLoop.main.run(until: Date().addingTimeInterval(0.6))
            }),
        ]
        try withPageDisplay { isRust in
            for steps in [keys, pointer] {
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 160))
                let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), layer: () throws -> ScrollLayer = { try XCTUnwrap(view.scrollBar(of: scroll)) }
                XCTAssertEqual(try layer().indicator.opacity, 0)
                for (name, offset, knob, step) in steps {
                    try layer().indicator.opacity = 0
                    try step(view)
                    flush(view)
                    let place = "\(name), Rust: \(isRust)", bar = try layer(), shown = bar.indicator.frame
                    XCTAssertEqual(view.rustPage?.isLive == true, isRust, place)
                    XCTAssertEqual(bar.indicator.opacity, name == "press below the knob" ? 0 : 1, place)
                    XCTAssertEqual(scroll.scrollOffset.y, offset, accuracy: 0.5, place)
                    XCTAssertEqual([shown.minX, shown.width, shown.height], [knob.minX, knob.width, knob.height], place)
                    XCTAssertEqual(shown.minY, knob.minY, accuracy: 0.5, place)
                }
            }
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 160))
            let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
            XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(scroll, velocity: 900))
            try XCTUnwrap(view.scrollBar(of: scroll)).indicator.opacity = 0
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            view.layerScrollMotion.stopGlide(touching: true)
            XCTAssertGreaterThan(scroll.scrollOffset.y, 0)
            XCTAssertEqual(try XCTUnwrap(view.scrollBar(of: scroll)).indicator.opacity, 1, "glide, Rust: \(isRust)")
        }
    }

    func testTheScrollBarOfARustPageFadesOut() throws {
        let schedule = ScrollLayer.scheduleIndicatorWork, clock = ScrollLayer.indicatorClock
        defer { (ScrollLayer.scheduleIndicatorWork, ScrollLayer.indicatorClock) = (schedule, clock) }
        var now = 100.0, work: [() -> Void] = []
        ScrollLayer.indicatorClock = { now }
        ScrollLayer.scheduleIndicatorWork = { _, body in work.append(body) }
        let source = "state shown = true\nVStack { if shown { ScrollView { List(spacing: 0) { for i in range(120) key i { Text(\"Row \\(i)\").frame(height: 30) } } }.fillWidth().fillHeight() } }.fillWidth().fillHeight()"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 160))
        let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
        view.scroll(scroll, toOffset: 300, animated: false); view.didAutoscroll(scroll); flush(view)
        let layer = try XCTUnwrap(view.scrollBar(of: scroll)), holder = try XCTUnwrap(layer.indicator.superlayer)
        XCTAssertFalse(holder === layer)
        var top: CALayer = holder
        while let next = top.superlayer, next !== view.content.superlayer { top = next }
        XCTAssertFalse(top === view.content)
        XCTAssertEqual(layer.indicator.opacity, 1)
        let spent = LoomRustTimes.spent
        now += 5
        let due = work; work = []; due.forEach { $0() }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertEqual(layer.indicator.opacity, 0)
        XCTAssertNotNil(layer.indicator.animation(forKey: "flash"))
        XCTAssertEqual(LoomRustTimes.spent, spent)
        view.runtime.set("shown", .bool(false)); view.updateNow(); flush(view)
        XCTAssertNil(holder.superlayer)
    }

    private static let nestedLists = """
    state high = 60
    ScrollView { VStack(spacing: 0) {
        Rect().fill("#30a030").frame(height: high).fillWidth()
        ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text("Row \\(i)") }.frame(height: 30).fillWidth().onTap {} } } }.fillWidth().frame(height: 120)
        Rect().fill("#8080ff").frame(height: 900).fillWidth()
    } }.fillWidth().fillHeight()
    """

    private func scrollViews(_ view: LoomView) -> [Element] {
        func found(_ e: Element) -> [Element] { (e.kind.isScroll ? [e] : []) + e.children.flatMap(found) }
        return found(view.runtime.root)
    }

    private func checkBars(_ source: String, _ steps: [(name: String, body: (LoomView) throws -> Void)]) throws -> [[CGFloat]] {
        let asleep = try checkBars(source, awake: false, steps)
        XCTAssertEqual(asleep, try checkBars(source, awake: true, steps))
        return asleep
    }

    private func checkBars(_ source: String, awake: Bool, _ steps: [(name: String, body: (LoomView) throws -> Void)]) throws -> [[CGFloat]] {
        let schedule = ScrollLayer.scheduleIndicatorWork, clock = ScrollLayer.indicatorClock
        defer { (ScrollLayer.scheduleIndicatorWork, ScrollLayer.indicatorClock) = (schedule, clock) }
        var taken: [[[CGFloat]]] = []
        try withPageDisplay { isRust in
            var now = 100.0, work: [() -> Void] = []
            ScrollLayer.indicatorClock = { now }
            ScrollLayer.scheduleIndicatorWork = { _, body in work.append(body) }
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 240, height: 160))
            var states: [[CGFloat]] = []
            for step in steps {
                if step.name == "later" {
                    now += 5
                    let due = work; work = []; due.forEach { $0() }
                    RunLoop.main.run(until: Date().addingTimeInterval(0.3))
                }
                try step.body(view)
                flush(view)
                if awake { view.wakeSwiftLayout() }
                XCTAssertEqual(view.rustPage?.isLive == true, isRust, step.name)
                states.append(try scrollViews(view).flatMap { scroll -> [CGFloat] in
                    let place = view.rect(of: scroll), bar = try XCTUnwrap(view.scrollBar(of: scroll)).indicator
                    let shown = bar.convert(bar.bounds, to: view.layer)
                    return [place.minY, place.height, scroll.scrollOffset.y] + (bar.opacity > 0 ? [shown.minX, shown.minY, shown.width, shown.height] : [])
                })
            }
            taken.append(states)
        }
        let reference: [[CGFloat]] = try swiftDrawing(nextSample())
        XCTAssertEqual(reference.count, steps.count)
        for (index, step) in steps.enumerated() {
            let (swift, rust) = (reference[index], taken[0][index])
            let isSame = swift.count == rust.count && zip(swift, rust).allSatisfy { abs($0 - $1) < 0.51 }
            XCTAssertTrue(isSame, "\(step.name), awake \(awake): Swift \(swift), Rust \(rust)")
        }
        return taken[0]
    }

    private func leaveWindow(_ view: LoomView) throws {
        view.mouseExited(with: try XCTUnwrap(NSEvent.enterExitEvent(with: .mouseExited, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                     windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)))
    }

    func testTheScrollBarClockDoesNotWaitForAnotherList() throws {
        let (view, _) = try makeHostedView(Self.nestedLists, state: [:], size: CGSize(width: 240, height: 160))
        let layer = try XCTUnwrap(view.scrollBar(of: scrollViews(view)[0]))
        let schedule = ScrollLayer.scheduleIndicatorWork
        defer { ScrollLayer.scheduleIndicatorWork = schedule }
        var pending: (() -> Void)?
        ScrollLayer.scheduleIndicatorWork = { _, body in pending = body }
        layer.flashIndicator()
        let fade = try XCTUnwrap(pending)
        _ = try checkBars(Self.nestedLists, awake: false, [("other list", { _ in fade() }), ("later", { _ in })])
        XCTAssertEqual(layer.indicator.opacity, 1)
    }

    func testTheScrollBarGetsWiderUnderThePointer() throws {
        func move(_ x: CGFloat, _ y: CGFloat) -> (LoomView) throws -> Void { { try self.mouse($0, .mouseMoved, x, y) } }
        let list = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth()TAP } } }.fillWidth().fillHeight()"
        for tap in ["", ".onTap {}"] {
            let shown = try checkBars(list.replacingOccurrences(of: "TAP", with: tap), [
                ("on a row", move(100, 80)), ("on the bar", move(236, 80)), ("lower on the bar", move(236, 100)), ("on a row again", move(100, 100)),
                ("later", { _ in }), ("on the hidden bar", move(236, 60)), ("out of the window", leaveWindow), ("later", { _ in }),
            ])
            XCTAssertEqual(shown.map { $0.count > 3 ? $0[5] : 0 }, [0, 7, 7, 3, 0, 7, 3, 0])
        }
        let scrolled: (LoomView) throws -> Void = { view in self.scrollAndFlush(view, self.scrollViews(view)[0], to: 20) }
        let nested = try checkBars(Self.nestedLists, [
            ("inner bar", move(236, 100)), ("outer bar", move(236, 40)), ("inner bar again", move(236, 100)), ("scrolled", scrolled),
            ("moved off", move(100, 100)), ("just above the inner bar", move(236, 38)), ("on the inner bar", move(236, 42)), ("last line of the inner bar", move(236, 158)),
            ("out of the window", leaveWindow), ("later", { _ in }),
        ])
        XCTAssertEqual(nested.map { $0.contains(7) }, [true, true, true, true, false, true, true, true, false, false])
    }

    func testTheBarOfAnInnerListIsDraggedWhereThePageShowsIt() throws {
        let outer = 0, inner = 1
        func scroll(_ index: Int, _ to: CGFloat) -> (LoomView) throws -> Void { { view in view.scroll(self.scrollViews(view)[index], toOffset: to, animated: false) } }
        func press(_ type: NSEvent.EventType, _ y: CGFloat) -> (LoomView) throws -> Void { { try self.mouse($0, type, 236, y); settle() } }
        let shown = try checkBars(Self.nestedLists, [
            ("open", { _ in }), ("inner scrolled", scroll(inner, 90)), ("outer scrolled", scroll(outer, 20)),
            ("pressed", press(.leftMouseDown, 52)), ("dragged", press(.leftMouseDragged, 72)), ("released", press(.leftMouseUp, 72)),
            ("header changed", { $0.runtime.set("high", .int(40)); $0.updateNow() }),
            ("pressed again", press(.leftMouseDown, 45)), ("dragged again", press(.leftMouseDragged, 55)), ("released again", press(.leftMouseUp, 55)),
            ("both scrolled", { try scroll(inner, 300)($0); try scroll(outer, 10)($0) }),
        ])
        XCTAssertEqual(shown[2], [0, 160, 20, 40, 120, 90])
        XCTAssertGreaterThan(shown[4][5], 300)
        for look in [".offset(y: 12)", ".scale(0.5)"] {
            let moved = Self.nestedLists.replacingOccurrences(of: ".frame(height: 120)\n", with: ".frame(height: 120)\(look)\n")
            XCTAssertNotEqual(moved, Self.nestedLists)
            _ = try checkBars(moved, [
                ("open \(look)", { _ in }), ("outer scrolled \(look)", scroll(outer, 20)), ("inner scrolled \(look)", { view in
                    let inner = self.scrollViews(view)[inner]
                    view.scroll(inner, toOffset: 90, animated: false); view.didAutoscroll(inner)
                }), ("on the bar \(look)", { try self.mouse($0, .mouseMoved, look.contains("scale") ? 176 : 236, 80) }),
            ])
        }
    }

    func testAPointerThatMovesOnARustPageDoesNotStepThePage() throws {
        try withRustUI {
            let (view, _) = try makeHostedView(Self.nestedLists, state: [:], size: CGSize(width: 240, height: 160))
            try mouse(view, .mouseMoved, 100, 20); flush(view)
            XCTAssertTrue(view.rustDeferredLayout)
            let spent = LoomRustTimes.spent
            for x in [CGFloat(100), 236] { for y in stride(from: CGFloat(10), to: 150, by: 10) { try mouse(view, .mouseMoved, x, y); flush(view) } }
            XCTAssertEqual(LoomRustTimes.spent, spent)
        }
    }

    func testAClosedSheetGivesItsScrollBarBack() throws {
        let schedule = ScrollLayer.scheduleIndicatorWork
        defer { ScrollLayer.scheduleIndicatorWork = schedule }
        ScrollLayer.scheduleIndicatorWork = { _, _ in }
        func scroll(_ id: String, _ to: CGFloat) -> (LoomView) throws -> Void {
            { view in
                let list = try XCTUnwrap(view.element(id: id))
                view.scroll(list, toOffset: to, animated: false); view.didAutoscroll(list); settle()
            }
        }
        func open(_ on: Bool) -> (LoomView) throws -> Void { { $0.runtime.set("open", .bool(on)); $0.updateNow(); settle() } }
        try checkSameAsSwift(Self.covered, state: ["rows": Self.rows], size: CGSize(width: 300, height: 400), [
            ("sheet scrolled", true, scroll("sheet", 300)), ("sheet closed", nil, open(false)), ("list behind scrolled", true, scroll("back", 500)),
            ("sheet open again", nil, open(true)), ("sheet scrolled again", true, scroll("sheet", 200)),
        ])
        let (view, _) = try makeHostedView(Self.covered, state: ["rows": Self.rows], size: CGSize(width: 300, height: 400))
        try scroll("sheet", 300)(view); flush(view)
        let sheet = try XCTUnwrap(view.element(id: "sheet")), holder = try XCTUnwrap(view.scrollBar(of: sheet)?.indicator.superlayer)
        XCTAssertNotNil(holder.superlayer)
        try open(false)(view); flush(view)
        XCTAssertNil(holder.superlayer)
        try scroll("back", 500)(view); flush(view)
        let back = try XCTUnwrap(view.scrollBar(of: XCTUnwrap(view.element(id: "back")))).indicator
        XCTAssertNotNil(back.superlayer?.superlayer)
        XCTAssertEqual(back.opacity, 1)
    }

    func testTheScrollBarStaysWhenTheSwiftTreeIsBuiltLater() throws {
        let schedule = ScrollLayer.scheduleIndicatorWork
        defer { ScrollLayer.scheduleIndicatorWork = schedule }
        ScrollLayer.scheduleIndicatorWork = { _, _ in }
        let source = "state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Text(\"Row \\(row)\").frame(height: 30).fillWidth() } } }"
        let (view, _) = try makeHostedView(source, state: ["rows": .list((0 ..< 60).map { .int($0) })], size: CGSize(width: 240, height: 160))
        let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
        XCTAssertTrue(view.runtime.usesPlatformNodes)
        view.scroll(scroll, toOffset: 300, animated: false); view.didAutoscroll(scroll); flush(view)
        let bar = try XCTUnwrap(view.scrollBar(of: scroll)), knob = bar.indicator.frame, holder = try XCTUnwrap(bar.indicator.superlayer)
        XCTAssertEqual(bar.indicator.opacity, 1)
        XCTAssertTrue(view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true); flush(view)
        XCTAssertFalse(view.runtime.usesPlatformNodes)
        XCTAssertTrue(firstScroll(in: view.runtime.root) === scroll)
        XCTAssertTrue(view.scrollBar(of: scroll) === bar)
        XCTAssertNotNil(holder.superlayer)
        XCTAssertEqual(bar.indicator.opacity, 1)
        XCTAssertEqual(bar.indicator.frame, knob)
    }

    func testALongerSelectionLeavesThePageAsItIs() throws {
        let (view, _) = try makeHostedView("VStack { Text(\"Some words to select\").selectable().id(\"t\") }.padding(20)", state: [:], size: CGSize(width: 240, height: 80))
        let element = try XCTUnwrap(view.element(id: "t"))
        view.setTextSelection(element, NSRange(location: 0, length: 4)); flush(view)
        func marks(_ layer: CALayer) -> [CAShapeLayer] { (layer.sublayers ?? []).flatMap { ($0 as? CAShapeLayer).map { [$0] } ?? marks($0) } }
        let root = try XCTUnwrap(view.content.superlayer?.sublayers?.first { $0 !== view.content && !marks($0).isEmpty })
        let mark = try XCTUnwrap(marks(root).first), first = try XCTUnwrap(mark.path?.boundingBox)
        let spent = LoomRustTimes.spent
        view.setTextSelection(element, NSRange(location: 0, length: 15))
        XCTAssertTrue(marks(root).first === mark)
        XCTAssertGreaterThan(try XCTUnwrap(mark.path?.boundingBox).width, first.width * 2)
        XCTAssertEqual(LoomRustTimes.spent, spent)
        view.clearTextSelection()
        XCTAssertTrue(marks(root).isEmpty)
    }

    private func lastText(_ view: LoomView) throws -> [CGImage] {
        func picture(_ layer: CALayer) -> CGImage? { layer.contents.flatMap { CFGetTypeID($0 as CFTypeRef) == CGImage.typeID ? ($0 as! CGImage) : nil } }
        func texts(_ layer: CALayer) -> [[CGImage]] {
            guard layer.opacity > 0, !layer.isHidden else { return [] }
            if let own = picture(layer) { return [[own]] }
            let layers = layer.sublayers ?? [], strips = layers.filter { picture($0) != nil }.sorted { $0.frame.minY < $1.frame.minY }.compactMap(picture)
            return strips.count > 2 && Set(strips.map(\.width)).count == 1 ? [strips] : layers.flatMap(texts)
        }
        return try XCTUnwrap(view.layer.map(texts)?.last)
    }

    private func whole(_ pictures: [CGImage]) throws -> (width: Int, height: Int, bytes: Data) {
        let image = try XCTUnwrap(StreamedText.join(pictures, space: LoomRasterSpace.sRGB))
        return (image.width, image.height, try XCTUnwrap(image.dataProvider?.data) as Data)
    }

    private func words(_ text: String, _ style: [String: Value] = [:]) -> Value { .record(LoomRecord(style.merging(["text": .string(text)]) { $1 })) }

    private let answerPage = "state answer = []\nScrollView(anchor: .bottom) { VStack(spacing: 8) { Text(\"above\") Text(spans: answer).markdown(.rich).font(size: 14) } }"

    func testOnlyChangedHostTextPaintsWhenRegistrationsAreReplaced() throws {
        let scope = UUID().uuidString, registry = LoomHostText.shared, palette = LoomTheme.light.identity
        defer { registry.removeScope(scope) }
        func layout(_ text: String) throws -> LoomHostTextLayout {
            try XCTUnwrap(TextSystem.prepareParagraph(NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 13)]), maxWidth: 240, centered: false)).withPaletteIdentity(palette)
        }
        let caption = try layout("Read   more").withEmojis([(NSRange(location: 5, length: 1), "123", CGRect(x: 33, y: 0, width: 14, height: 14))])
        let date = try layout("edited   13:48")
        try withPageDisplay { rust in
            func row(_ tick: Int, highlight: Bool = false) throws -> Value {
                let link = "\(scope)/\(rust).\(tick).\(highlight)"
                let body = caption.withLinks([(NSRange(location: 0, length: 4), link)], paletteIdentity: palette)
                let stamp = highlight ? date.withFills([(CGRect(x: 0, y: 0, width: 20, height: 2), NSColor.red.cgColor)]) : date
                return .list(try [layout(String(format: "00:%02d", 11 - tick)), body, stamp].enumerated().map { i, text in
                    let id = "\(link).\(i)"
                    return .record(["id": .int(i), "morph": .bool(i > 0), "spans": LoomHostText.spans(id: id, generation: registry.register(id, text), text: text.string as String)])
                })
            }
            let (view, _) = try makeHostedView(Self.fixture("rust-page-host-tick"), state: ["row": row(0)], size: CGSize(width: 260, height: 180), images: FakeImageSource())
            let root = try XCTUnwrap(view.layer), counter = RedrawCounter(root)
            let point = try wordPoint(in: view, id: "caption")
            for tick in 1...10 {
                set("row", try row(tick), in: view)
                counter.sample(root)
                XCTAssertEqual(counter.count, tick, "Rust \(rust)")
                XCTAssertEqual(view.textLink(at: point)?.target, "\(scope)/\(rust).\(tick).false")
            }
            set("row", try row(10, highlight: true), in: view)
            counter.sample(root)
            XCTAssertEqual(counter.count, 11)
            XCTAssertEqual(view.rustPage?.isLive == true, rust)
        }
    }

    func testAGrowingTextDrawsOnlyItsNewEndUnderRust() throws {
        let long = (0 ..< 170).map { words("the answer goes on with more words and a mark ", ["weight": .string($0 % 5 == 0 ? "bold" : "regular")]) }
        var grown = [long]
        for n in 0 ..< 13 { grown.append(grown[n] + [n % 4 == 3 ? words("code ", ["code": .bool(true)]) : words("more words ")]) }
        var changed = grown[13]
        changed[120] = words("another part in the middle ", ["italic": .bool(true)])
        let steps = grown + [changed, Array(changed.prefix(140)), [words("short")], long]
        let ours = try withRustUI { () -> [[CGImage]] in
            TextRasterizer.shared.purge()
            let (view, _) = try makeHostedView(answerPage, state: ["answer": .list(steps[0])], size: CGSize(width: 320, height: 400))
            return try steps.enumerated().map { n, step in
                if n > 0 { view.runtime.set("answer", .list(step)); view.updateNow(); flush(view) }
                XCTAssertEqual(view.rustPage?.isLive, true, "step \(n)")
                return try lastText(view)
            }
        }
        let dimensions: [[Int]] = try swiftDrawing("grown")
        var first = Data()
        for n in steps.indices {
            let image = try whole(ours[n]), shared = dimensions[n][2]
            XCTAssertEqual([image.width, image.height], Array(dimensions[n].prefix(2)))
            let recorded = try first.prefix(shared) + swiftPixels("grown-\(n)", count: image.bytes.count - shared)
            XCTAssertEqual(image.bytes, recorded, "step \(n)")
            if n == 0 { first = recorded }
        }
        for n in 2 ..< grown.count {
            let drawn = ours[n].filter { new in !ours[n - 1].contains { $0 === new } }
            XCTAssertGreaterThan(ours[n].reduce(0) { $0 + $1.height }, 4 * StreamedText.bandHeight, "step \(n)")
            XCTAssertLessThanOrEqual(drawn.reduce(0) { $0 + $1.height }, 2 * StreamedText.bandHeight, "step \(n)")
        }
    }

    func testATextThatCrossesTheHeightOfStripsShowsWhatAFreshPageShows() throws {
        let size = CGSize(width: 320, height: 400), limit = 4 * StreamedText.bandHeight
        func answer(_ count: Int) -> Value { .list([words(String(repeating: "the answer goes on with more words ", count: count))]) }
        let counts = Array(stride(from: 50, through: 260, by: 15)) + [50, 60, 245, 255, 265]
        let (view, _) = try makeHostedView(answerPage, state: ["answer": answer(counts[0])], size: size)
        var pieces: [Int] = [], heights: [Int] = []
        for count in counts {
            view.runtime.set("answer", answer(count)); view.updateNow(); flush(view)
            let ours = try lastText(view)
            TextRasterizer.shared.purge()
            let (fresh, other) = try makeHostedView(answerPage, state: ["answer": answer(count)], size: size)
            defer { other.close() }
            XCTAssertEqual(view.rustPage?.isLive, true, "\(count)"); XCTAssertEqual(fresh.rustPage?.isLive, true, "\(count)")
            let reference = try lastText(fresh)
            XCTAssertEqual(reference.count, 1, "\(count)")
            XCTAssertTrue(try whole(ours) == whole(reference), "\(count)")
            pieces.append(ours.count); heights.append(ours.reduce(0) { $0 + $1.height })
        }
        XCTAssertLessThanOrEqual(heights[0], limit); XCTAssertGreaterThan(heights[14], limit); XCTAssertLessThanOrEqual(heights[15], limit)
        for (count, height) in zip(pieces, heights) where height <= limit { XCTAssertEqual(count, 1) }
        XCTAssertGreaterThan(pieces[14], 4); XCTAssertGreaterThan(pieces[19], 4)
    }

    func testTheMarkOfASelectedTextStandsBelowItsStrips() throws {
        var spans = [Value.record(["text": .string(String(repeating: "the answer goes on with more words ", count: 220))])]
        let (view, _) = try makeHostedView("state answer = []\nScrollView(anchor: .bottom) { Text(spans: answer).font(size: 14).selectable().id(\"t\") }", state: ["answer": .list(spans)], size: CGSize(width: 320, height: 400))
        spans.append(.record(["text": .string("more words")]))
        view.runtime.set("answer", .list(spans)); view.updateNow(); flush(view)
        let element = try XCTUnwrap(view.element(id: "t"))
        view.setTextSelection(element, NSRange(location: 0, length: 7000)); flush(view)
        func marks(_ layer: CALayer) -> [CAShapeLayer] { (layer.sublayers ?? []).flatMap { ($0 as? CAShapeLayer).map { [$0] } ?? marks($0) } }
        let root = try XCTUnwrap(view.content.superlayer?.sublayers?.first { $0 !== view.content && !marks($0).isEmpty })
        let mark = try XCTUnwrap(marks(root).first), layers = try XCTUnwrap(mark.superlayer?.sublayers)
        XCTAssertGreaterThan(layers.count, 4)
        XCTAssertTrue(layers.first === mark)
    }

    func testRevealByIdLandsRustOnSameRowAsSwift() throws {
        let source = "state messages = []\nScrollView(anchor: .bottom) { List(spacing: 4) { for m in messages key m.id { VStack { Text(m.body) }.padding(8).fillWidth().id(\"m\\(m.id)\") } } }"
        let messages = Value.list((1 ... 300).map { .record(["id": .int($0), "body": .string("msg \($0) " + String(repeating: "lorem ipsum ", count: 1 + ($0 * 7 % 11)))]) })
        let (rustView, _) = try makeHostedView(source, state: ["messages": messages], size: CGSize(width: 340, height: 360))
        XCTAssertEqual(rustView.rustPage?.isLive, true)
        for target in [15, 150, 260, 42] {
            let id = "m\(target)"
            let swift: [CGFloat] = try swiftDrawing("reveal-\(target)")
            XCTAssertTrue(rustView.reveal(id: id, animated: false, flash: false)); flush(rustView)
            XCTAssertEqual(rustView.rect(of: try XCTUnwrap(rustView.element(id: id))).minY, swift[0], accuracy: 2.0, "target \(id) Y mismatch")
            let rustFirst = try XCTUnwrap(rustView.rustPage?.firstVisibleRow())
            XCTAssertEqual(rustFirst.index, Int(swift[1]))
            XCTAssertEqual(rustFirst.place, swift[2], accuracy: 2.0, "first visible row mismatch after reveal(\(id))")
        }
        let changes: [LoomListOp] = [.move(key: .int(200), to: 4, from: 199), .patch(key: .int(1), fields: ["body": .string("edited")], at: 0), .remove(key: .int(300), at: 299)]
        XCTAssertEqual(rustView.runtime.value(of: "messages"), messages)
        XCTAssertTrue(rustView.runtime.applyListOps("messages", changes))
        var expected = try XCTUnwrap(messages.asList)
        expected.insert(expected.remove(at: 199), at: 4)
        expected[0] = .record(["id": .int(1), "body": .string("edited")])
        expected.removeLast()
        XCTAssertEqual(rustView.runtime.value(of: "messages"), .list(expected))
        XCTAssertEqual(rustView.listCount(of: "messages"), 299)
    }

    func testDeferredInitialLazySkipsStickyScanUntilWake() throws {
        let src = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 4) { for item, i in rows key item.id { if i == 0 || item.day != rows[i - 1].day { Text(item.day).sticky() }; Text(item.body).padding(8).fillWidth().id(\"s\\(item.id)\") } } }"
        let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "day": .string("Day \($0 / 10)"), "body": .string("msg \($0)")]) })
        let (view, _) = try makeHostedView(src, state: ["rows": items], size: CGSize(width: 300, height: 240))
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertEqual(list.rowCount, 0); XCTAssertNil(try view.runtime.headers(list).sticky)
        _ = view.runtime.applyListOps("rows", [.patch(key: .int(110), fields: ["body": .string("edited 110")], at: 110)])
        view.updateNow(); flush(view)
        XCTAssertEqual(list.rowCount, 0); XCTAssertNil(try view.runtime.headers(list).sticky)
        XCTAssertTrue(view.reveal(id: "s45", animated: false, flash: false)); flush(view)
        XCTAssertEqual(list.rowCount, 0); XCTAssertGreaterThan(try XCTUnwrap(view.rustPage?.frame(of: "s45")).height, 0)
        XCTAssertEqual(try XCTUnwrap(view.element(id: "s45")).frame.height > 0, true)
        XCTAssertEqual(list.rowCount, 120); XCTAssertEqual(try view.runtime.headers(list).sticky?.count, 12)
    }

    func testAFieldInAScrollAreaThatIsOpenFromTheStartTakesTheClick() throws {
        let source = "state name = \"\"\nstate bio = \"\"\nZStack { Text(\"page\")\nZStack { Rect().fill(\"#00000040\").fillWidth().fillHeight()\nScrollView { VStack(spacing: 8) { TextField(\"Name\", text: $name).id(\"f\").frame(height: 32)\nTextField(\"Bio\", text: $bio).id(\"g\").frame(height: 32) }.padding(20) }.frame(width: 340, height: 200).background(\"#ffffff\") }.fillWidth().fillHeight() }.fillWidth().fillHeight()"
        var frames: [[CGRect]] = []
        try withPageDisplay(source, state: [:], size: CGSize(width: 420, height: 500)) { view, isRust in
            let fields = view.fields.values.map { $0.convert($0.bounds, to: view) }.sorted { $0.minY < $1.minY }
            XCTAssertEqual(fields.count, 2, "rust \(isRust)"); frames.append(fields)
            if view.rustOnly { XCTAssertEqual(view.element(id: "g")?.frame.size, view.frame(ofElement: "g")?.size) }
            for field in fields { XCTAssertTrue(view.hitTest(view.convert(CGPoint(x: field.midX, y: field.midY), to: view.superview)) is NSTextField, "rust \(isRust)") }
        }
        let reference: [CGRect] = try swiftDrawing("field-frames")
        XCTAssertEqual(reference.count, frames[0].count)
        for (swift, rust) in zip(reference, frames[0]) {
            XCTAssertEqual(swift.minX, rust.minX, accuracy: 1); XCTAssertEqual(swift.minY, rust.minY, accuracy: 1)
            XCTAssertEqual(swift.width, rust.width, accuracy: 1); XCTAssertEqual(swift.height, rust.height, accuracy: 1)
        }
    }

    private func redBox(in view: LoomView) throws -> CGRect {
        let width = Int(view.bounds.width), height = Int(view.bounds.height)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        try XCTUnwrap(view.layer).render(in: context)
        let pixels = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
        let red = (0 ..< width * height).filter { (at: Int) -> Bool in pixels[at * 4] > 200 && pixels[at * 4 + 1] < 60 && pixels[at * 4 + 2] < 60 }
        return red.reduce(CGRect.null) { (box: CGRect, at: Int) -> CGRect in box.union(CGRect(x: at % width, y: height - 1 - at / width, width: 1, height: 1)) }
    }

    func testAScrollDrawsAnElementWithAScrollPathInItsNewPlace() throws {
        let source = "ZStack(alignment: .topLeading) { ScrollView { VStack(spacing: 10) { for row in rows { Rect().background(\"#808080\").frame(height: 40).fillWidth() } } }.fillWidth().fillHeight() Rect().background(\"#ff0000\").frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]) }.fillWidth().fillHeight()"
        let (view, _) = try makeHostedView("state rows = []\n" + source, state: ["rows": .list((0 ..< 40).map { .int($0) })], size: CGSize(width: 300, height: 240))
        let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), start = CGRect(x: 10, y: 100, width: 40, height: 20), middle = CGRect(x: 30, y: 50, width: 30, height: 15), end = CGRect(x: 50, y: 0, width: 20, height: 10)
        for (offset, box) in [(0.0, start), (100, middle), (200, end), (600, end), (100, middle), (0, start)] {
            view.scroll(scroll, toOffset: offset, animated: false); flush(view)
            XCTAssertEqual(try redBox(in: view), box, "scrolled by \(offset)")
        }
        XCTAssertEqual(view.rustPage?.isLive, true)
    }

    private func withPageDisplay(_ source: String, state: [String: Value], size: CGSize, _ body: (LoomView, Bool) throws -> Void) throws {
        try withPageDisplay { try body(makeHostedView(source, state: state, size: size).0, $0) }
    }

    private func withPageDisplay(trial: Bool = false, _ body: (Bool) throws -> Void) throws {
        let wasIgnoring = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        let wasTrial = LoomSwiftTrial.enabled
        defer { LoomView.framesIgnoreOcclusion = wasIgnoring; LoomSwiftTrial.enabled = wasTrial }
        if trial { LoomSwiftTrial.enabled = true }
        try forEachDisplay(body)
    }

    private static let rows = Value.list((0 ..< 200).map { .record(["id": .int($0), "body": .string("row \($0)")]) })

    private func firstRow(_ view: LoomView, count: Int) throws -> (index: Int, place: CGFloat) {
        if let row = view.rustPage?.firstVisibleRow(), view.rustPage?.isLive == true { return (row.index, row.place) }
        for index in 0 ..< count { if let row = view.element(id: "r\(index)"), view.rect(of: row).minY >= -0.5 { return (index, view.rect(of: row).minY) } }
        throw XCTSkip("no row is shown")
    }

    func testAScrolledListKeepsItsPlaceWhenThePageChangesItsSize() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 600
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let list = "List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } }"
        let page = "state rows = []\nScrollView { \(list) }.id(\"list\")", bottom = "state rows = []\nScrollView(anchor: .bottom) { \(list) }.id(\"list\")"
        let sheet = "state rows = []\nstate open = true\nZStack(alignment: .topLeading) { Rect().fill(\"#336699\"); if open { VStack { Text(\"Sheet\"); ScrollView { \(list) }.id(\"list\").fillWidth().fillHeight() }.fillWidth().fillHeight() } }"
        func size(_ width: CGFloat, _ height: CGFloat) -> (LoomView) -> Void { { $0.setFrameSize(NSSize(width: width, height: height)) } }
        let cases: [(name: String, source: String, change: (LoomView) -> Void)] = [
            ("lower", page, size(420, 300)), ("higher", page, size(420, 520)), ("narrower", page, size(260, 400)), ("wider", page, size(580, 400)),
            ("smaller", page, size(260, 300)), ("history", bottom, size(260, 400)), ("sheet", sheet, size(420, 300)), ("sheet, narrower", sheet, size(260, 400))
        ]
        for test in cases {
            try withPageDisplay(test.source, state: ["rows": rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                let list = try XCTUnwrap(firstScroll(in: view.runtime.root))
                for offset in stride(from: 1000, through: 9000, by: 2000) { view.scroll(list, toOffset: CGFloat(offset), animated: false); flush(view) }
                let before = try firstRow(view, count: count), measures = view.layoutMeasures
                test.change(view); flush(view); view.updateNow(); flush(view); if isRust { XCTAssertEqual(view.layoutMeasures, measures, test.name) }
                let after = try firstRow(view, count: count)
                XCTAssertLessThanOrEqual(abs(before.index - after.index), 1, "\(test.name), rust \(isRust)")
                XCTAssertGreaterThan(list.scrollPosition, 4000, "\(test.name), rust \(isRust)")
            }
        }
    }

    func testAScrolledStripKeepsItsPlaceWhenThePageChangesItsSize() throws {
        let source = "state rows = []\nVStack { ScrollView(.horizontal) { HList(spacing: 4) { for item in rows key item.id { Text(item.body).frame(width: 70, height: 40) } } }.id(\"strip\").frame(height: 60).fillWidth() }"
        for size in [CGSize(width: 260, height: 400), CGSize(width: 420, height: 300)] {
            try withPageDisplay(source, state: ["rows": Self.rows], size: CGSize(width: 420, height: 400)) { view, isRust in
                let strip = try XCTUnwrap(firstScroll(in: view.runtime.root))
                view.scroll(strip, byX: 3000); flush(view)
                XCTAssertEqual(strip.scrollPosition, 3000, accuracy: 1, "rust \(isRust)")
                view.setFrameSize(size); flush(view); view.updateNow(); flush(view)
                XCTAssertEqual(strip.scrollPosition, 3000, accuracy: 1, "rust \(isRust), \(size)")
            }
        }
    }

    private func sendWheel(_ view: LoomView, _ dy: Int32, dx: Int32 = 0, phase: Int64, at point: CGPoint = CGPoint(x: 100, y: 120)) throws {
        view.scrollWheel(with: wheel(dy: dy, dx: dx, phase: phase), at: point); flush(view)
    }

    func testAListInASheetThatIsOpenFromTheStartTakesTheWheel() throws {
        let row = "Text(\"row \\(i)\").frame(height: 40).fillWidth()"
        let sheet = "VStack { Text(\"sheet\").frame(height: 40)\nScrollView { List(spacing: 0) { for j in range(100) key j { Text(\"person \\(j)\").frame(height: 30).fillWidth().background(\"#ffe0e0\").onTap { picked = j } } } }.frame(height: 160).id(\"people\") }.frame(width: 340).background(\"#ffffff\")"
        let source = "state picked = -1\nstate open = true\nZStack { VStack(spacing: 0) { Text(\"page\").frame(height: 40)\nScrollView { List(spacing: 0) { for i in range(300) key i { \(row) } } }.grow() }.fillWidth().fillHeight()\nif open { ZStack { Rect().fill(\"#00000040\").fillWidth().fillHeight()\n\(sheet) }.fillWidth().fillHeight() } }.fillWidth().fillHeight()"
        var picked: [Value?] = []
        try withPageDisplay(source, state: [:], size: CGSize(width: 420, height: 500)) { view, isRust in
            RunLoop.main.run(until: Date().addingTimeInterval(0.4)); flush(view)
            for (dy, phase) in [(Int32(0), Int64(1))] + Array(repeating: (-30, 2), count: 10) + [(0, 4)] { try sendWheel(view, dy, phase: phase, at: CGPoint(x: 200, y: 270)) }
            view.layerScrollMotion.stopGlide(touching: false); flush(view)
            RunLoop.main.run(until: Date().addingTimeInterval(0.1)); flush(view)
            try mouse(view, .leftMouseDown, 200, 270); flush(view)
            try mouse(view, .leftMouseUp, 200, 270); flush(view)
            XCTAssertEqual(try XCTUnwrap(view.element(id: "people")).scrollPosition, 300, accuracy: 1, "rust \(isRust)")
            picked.append(view.runtime.value(of: "picked"))
        }
        XCTAssertEqual(picked, [.int(try swiftDrawing("picked"))])
        XCTAssertNotEqual(picked.first, .int(-1))
    }

    private func drag(_ view: LoomView, by dy: Int32) throws {
        try sendWheel(view, 0, phase: 1)
        for _ in 0 ..< 8 { try sendWheel(view, dy, phase: 2); view.layerScrollMotion.tick(1.0 / 120) }
    }

    private static let covered = "state rows = []\nstate cards = []\nstate open = true\nZStack(alignment: .topLeading) { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(\"back\"); if open { VStack { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(\"sheet\").fillWidth().fillHeight() }.fillWidth().fillHeight().background(.background) }; for card in cards key card.id { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(card.name).fillWidth().fillHeight().background(.background) } }"
    private static func cards(_ ids: Int...) -> Value { .list(ids.map { .record(["id": .int($0), "name": .string("card \($0)")]) }) }

    func testAClosedSheetStopsItsListAndOpensAtTheTop() throws {
        try withPageDisplay(Self.covered, state: ["rows": Self.rows, "open": .bool(false)], size: CGSize(width: 300, height: 400)) { view, isRust in
            XCTAssertEqual(view.rustPage?.isLive == true, isRust); view.runtime.set("open", .bool(true)); view.updateNow(); flush(view); try drag(view, by: -23); try sendWheel(view, 0, phase: 4)
            let sheet = try XCTUnwrap(view.element(id: "sheet")); XCTAssertEqual(sheet.scrollPosition, 184, accuracy: 1, "rust \(isRust)")
            view.scroll(sheet, toOffset: 300, animated: false); flush(view)
            XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(sheet, velocity: 3000), "rust \(isRust)"); flush(view)
            view.runtime.set("open", .bool(false)); view.updateNow(); flush(view); XCTAssertEqual(view.rustDeferredLayout, isRust, "closed")
            view.layerScrollMotion.tick(1.0 / 120)
            XCTAssertFalse(view.layerScrollMotion.glide.owned, "rust \(isRust)")
            view.runtime.set("open", .bool(true)); view.updateNow(); flush(view); XCTAssertEqual(view.rustDeferredLayout, isRust, "opened")
            XCTAssertEqual(try XCTUnwrap(view.element(id: "sheet")).scrollPosition, 0, accuracy: 0.01, "rust \(isRust)")
        }
    }

    private func uncoverAndScroll(_ view: LoomView, _ isRust: Bool) throws -> Element {
        let back = try XCTUnwrap(view.element(id: "back"))
        try drag(view, by: -10); try sendWheel(view, 0, phase: 4); flush(view)
        XCTAssertEqual(back.scrollPosition, 0, accuracy: 0.01, "rust \(isRust)")
        set("open", .bool(false), in: view); try drag(view, by: -10); flush(view)
        XCTAssertGreaterThan(back.scrollPosition, 40, "rust \(isRust)")
        return back
    }

    func testTheWheelReachesTheListBehindAClosedSheet() throws {
        try withPageDisplay(Self.covered, state: ["rows": Self.rows], size: CGSize(width: 300, height: 400)) { _ = try uncoverAndScroll($0, $1) }
    }

    func testARemovedCardStopsItsListAndTheOthersKeepTheirPlaces() throws {
        try withPageDisplay(Self.covered, state: ["rows": Self.rows, "open": .bool(false), "cards": Self.cards(1, 2)], size: CGSize(width: 300, height: 400)) { view, isRust in
            try removeGlidingCard(view, isRust)
            XCTAssertFalse(view.layerScrollMotion.glide.owned, "rust \(isRust)")
            view.runtime.set("cards", Self.cards(1, 2)); view.updateNow(); flush(view)
            view.scroll(try XCTUnwrap(view.element(id: "card 2")), toOffset: 200, animated: false); flush(view)
            view.runtime.set("cards", Self.cards(2)); view.updateNow(); flush(view)
            try drag(view, by: -10); flush(view)
            XCTAssertEqual(try XCTUnwrap(view.element(id: "card 2")).scrollPosition, 280, accuracy: 15, "rust \(isRust)")
        }
    }

    func testAPagerThatLeavesDuringASwipeLetsGoOfTheGesture() throws {
        let source = "state open = true\nstate page = 0\nZStack { Rect().fill(\"#336699\"); if open { Pager(selection: $page) { for i in range(4) { Text(\"page \\(i)\").fillWidth().fillHeight() } }.fillWidth().fillHeight() } }"
        try withPageDisplay(source, state: [:], size: CGSize(width: 300, height: 400)) { view, isRust in
            try sendWheel(view, 0, phase: 1)
            for _ in 0 ..< 6 { try sendWheel(view, 0, dx: -20, phase: 2) }
            XCTAssertEqual(view.paging.pager?.rendered, true, "rust \(isRust)")
            view.runtime.set("open", .bool(false)); view.updateNow(); flush(view)
            XCTAssertNotEqual(view.paging.pager?.rendered, true, "rust \(isRust)")
            if isRust { XCTAssertFalse(view.paging.gesture.isPaging); XCTAssertTrue(view.rustDeferredLayout) }
        }
    }

    func testAClosedCoverGivesTheWheelBack() throws {
        let source = "state rows = []\nstate open = true\nZStack(alignment: .topLeading) { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(\"back\"); if open { ZStack { Text(\"card\") }.fillWidth().fillHeight().swallowsScroll() } }"
        try withPageDisplay(source, state: ["rows": Self.rows], size: CGSize(width: 300, height: 400)) { view, isRust in
            XCTAssertEqual(view.runtime.pageSession != nil, isRust)
            let back = try uncoverAndScroll(view, isRust)
            try sendWheel(view, 0, phase: 4)
            view.runtime.set("open", .bool(true)); view.updateNow(); flush(view)
            let held = back.scrollPosition
            try drag(view, by: -10); flush(view)
            XCTAssertEqual(back.scrollPosition, held, accuracy: 0.01, "rust \(isRust)")
        }
    }

    func testALayerUsedAgainKeepsNothingOfItsFormerElement() throws {
        let source = try Self.fixture("rust-page-reuse")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 160))
        func show(_ step: Int) { view.runtime.set("step", .int(step)); view.updateNow(); flush(view) }
        let page = try XCTUnwrap(view.rustPage)
        XCTAssertTrue(page.isLive)
        show(1)
        let context = try XCTUnwrap(CGContext(data: nil, width: 200, height: 160, bitsPerComponent: 8, bytesPerRow: 800, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        view.layer?.render(in: context)
        let picture = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        let red = (0 ..< 160).reduce(0) { sum, y in sum + (0 ..< 200).filter { x in picture.colorAt(x: x, y: y).map { $0.redComponent > 0.9 && $0.greenComponent < 0.1 && $0.blueComponent < 0.1 } == true }.count }
        XCTAssertGreaterThan(red, 4000)
        show(2)
        let pin = try XCTUnwrap(page.pinnedLayer(of: try XCTUnwrap(view.element(id: "pin")))), row = try XCTUnwrap(view.element(id: "row"))
        pin.transform = CATransform3DMakeTranslation(0, 60, 0)
        let moving = try XCTUnwrap(page.layers(of: [row])[ObjectIdentifier(row)]), flight = CABasicAnimation(keyPath: "position.y")
        flight.duration = 30; flight.isAdditive = true; flight.fromValue = 60; flight.toValue = 0
        XCTAssertFalse(moving.isEmpty)
        moving.forEach { $0.add(flight, forKey: "flight") }
        CATransaction.flush()
        show(3)
        let shown = try ["first", "second"].flatMap { id in
            let element = try XCTUnwrap(view.element(id: id))
            return try XCTUnwrap(page.layers(of: [element])[ObjectIdentifier(element)]).flatMap(pieces)
        }
        XCTAssertGreaterThan(shown.count, 1)
        XCTAssertTrue(shown.allSatisfy { CATransform3DIsIdentity($0.transform) && ($0.animationKeys() ?? []).isEmpty })
    }

    private func withPicture(_ body: (LoomView, FakeImageSource, () throws -> ImageLayer) throws -> Void) throws {
        let images = FakeImageSource(), source = "state name = \"peer:1\"\nstate side = 40\nZStack(alignment: .topLeading) { ZStack { Image(name).fillWidth().fillHeight() }.frame(width: side, height: side) }.fillWidth().fillHeight()"
        images.synchronous = false
        func picture(in layer: CALayer) -> ImageLayer? { layer.isHidden || layer.opacity == 0 ? nil : layer as? ImageLayer ?? layer.sublayers?.lazy.compactMap(picture).first }
        try withTrialLog { url in
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 200), images: images)
            XCTAssertEqual(view.rustPage?.isLive, true)
            try body(view, images) { try XCTUnwrap(picture(in: try XCTUnwrap(view.layer))) }
            XCTAssertFalse(try String(contentsOf: url, encoding: .utf8).contains("\tdraw.piece.image"))
        }
    }

    private func set(_ name: String, _ value: Value, in view: LoomView) { view.runtime.set(name, value); view.updateNow(); flush(view) }

    func testAResizedPictureStaysVisibleUntilItsNewSizeArrives() throws {
        try withPicture { view, images, picture in
            func shows(_ image: CGImage) throws -> Bool { try picture().contents as AnyObject? === image }
            let first = try picture(), small = try XCTUnwrap(images.loads.last), old = FakeImageSource.image("small"), late = FakeImageSource.image("late picture"), fresh = FakeImageSource.image("large picture")
            XCTAssertEqual(small.size, CGSize(width: 40, height: 40))
            small.update(old, false)
            XCTAssertTrue(try shows(old))

            set("side", .int(80), in: view)
            let large = try XCTUnwrap(images.loads.last)
            XCTAssertEqual(large.size, CGSize(width: 80, height: 80))
            XCTAssertTrue(try shows(old), "the old picture is gone before the larger one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 80, height: 80))
            small.update(late, false)
            XCTAssertTrue(try shows(old))
            large.update(fresh, false)
            XCTAssertTrue(try shows(fresh))
            small.update(late, false)
            XCTAssertTrue(try shows(fresh))

            set("side", .int(60), in: view)
            XCTAssertTrue(try shows(fresh), "the old picture is gone before the smaller one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 60, height: 60))
            XCTAssertEqual(images.loads.last?.size, large.size)
            XCTAssertTrue(try picture() === first)
        }
    }

    func testAnotherPictureInTheSamePlaceDoesNotShowTheOldOne() throws {
        for side in [40, 80] {
            try withPicture { view, images, picture in
                let one = try XCTUnwrap(images.loads.last), two = FakeImageSource.image("picture two")
                one.update(FakeImageSource.image("one"), false)
                XCTAssertNotNil(try picture().contents)
                view.runtime.set("side", .int(side)); set("name", .string("peer:2"), in: view)
                let next = try XCTUnwrap(images.loads.last)
                XCTAssertEqual(next.name, "peer:2")
                XCTAssertNil(try picture().contents)
                one.update(FakeImageSource.image("late picture"), false)
                XCTAssertNil(try picture().contents)
                next.update(two, false)
                XCTAssertTrue(try picture().contents as AnyObject? === two)
            }
        }
    }

    private func rows(_ ids: [Int]) -> Value { .list(ids.map { .record(["id": .int($0), "title": .string("row \($0)")]) }) }

    private func edited(_ old: [Int], _ new: [Int]) throws -> Int {
        let was = try XCTUnwrap(rows(old).asList), now = try XCTUnwrap(rows(new).asList), (head, tail) = LoomRustSession.common(was, now)
        XCTAssertEqual(Array(was[..<head]) + now[head ..< now.count - tail] + was[(was.count - tail)...], now)
        return now.count - head - tail
    }

    func testAnAnswerGrowingAtItsEndUsesThePreparedLinesInTheSameFrame() throws {
        let source = "state answer = []\nScrollView { Text(spans: answer).markdown(.rich).font(size: 14).id(\"text\") }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 260, height: 300)) { $0.textSystem.sharedBoxes = nil }
        var spans = (0..<40).map { Value.record(["text": .string("A long answer in a narrow column, word \($0). "), "italic": .bool($0.isMultiple(of: 2))]) }
        view.runtime.set("answer", .list(spans)); view.updateNow()
        let height = try XCTUnwrap(view.rustPage?.frame(of: "text")).height, warmed = view.textSystem.warmed
        spans.insert(.record(["text": .string(String(repeating: "another line ", count: 20))]), at: spans.count - 1)
        view.runtime.set("answer", .list(spans)); view.updateNow()
        XCTAssertGreaterThan(try XCTUnwrap(view.rustPage?.frame(of: "text")).height, height)
        XCTAssertGreaterThan(view.textSystem.warmed, warmed)
    }

    func testOnlyChangedRowsAreSent() throws {
        for (ids, most) in [([0, 1, 900] + Array(3 ..< 300), 1), (Array(-1 ..< 300), 1), (Array(0 ..< 299), 0), (Array(5 ..< 300), 0), ([], 0), (Array(0 ..< 100) + [7, 8] + Array(100 ..< 300), 2)] {
            XCTAssertLessThanOrEqual(try edited(Array(0 ..< 300), ids), most)
        }
    }

    func testRandomListsArriveWhole() throws {
        var random = SystemRandomNumberGenerator()
        func ids() -> [Int] { (0 ..< Int.random(in: 0 ... 9, using: &random)).map { _ in Int.random(in: 0 ... 3, using: &random) } }
        for _ in 0 ..< 2000 { _ = try edited(ids(), ids()) }
    }

    func testAListSetAgainAndAgainArrivesWholeAlsoAfterThePageChangedItItself() throws {
        let source = "state rows = []\nstate more = 0\nVStack { ScrollView { for row in rows key row.id { Text(row.title).font(size: 13) } } }\non add() { rows.append([\"id\": 7000, \"title\": \"own\"]) }\n"
        let (view, _) = try makeHostedView(source, state: ["rows": rows(Array(0 ..< 40))], size: CGSize(width: 200, height: 300))
        var random = SystemRandomNumberGenerator(), ids = Array(0 ..< 40)
        for turn in 0 ..< 200 {
            let from = Int.random(in: 0 ... ids.count, using: &random), count = min(ids.count - from, Int.random(in: 0 ... 3, using: &random))
            ids.replaceSubrange(from ..< from + count, with: (0 ..< Int.random(in: 0 ... 3, using: &random)).map { 100 + turn * 4 + $0 })
            view.runtime.set("rows", rows(ids))
            XCTAssertEqual(view.runtime.value(of: "rows"), rows(ids))
            guard turn % 7 == 3 else { continue }
            _ = view.runtime.handle("add", []); view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "rows")?.asList?.count, ids.count + 1)
        }
    }

    func testAPacketHoldsEveryValueByteForByte() {
        let value = Value.list([.null, .bool(false), .bool(true), .int(-2), .double(1.5), .double(-0.0), .string("é"), .list([]), .record(["b": .int(256), "a": .string("")])])
        XCTAssertEqual(LoomRustPacket(value).bytes, Array("LPI1".utf8) + [6, 9, 0, 0, 0, 0, 1, 2, 3, 254, 255, 255, 255, 255, 255, 255, 255, 4, 0, 0, 0, 0, 0, 0, 248, 63,
                                                                          4, 0, 0, 0, 0, 0, 0, 0, 128, 5, 2, 0, 0, 0, 195, 169, 6, 0, 0, 0, 0,
                                                                          7, 2, 0, 0, 0, 1, 0, 0, 0, 97, 5, 0, 0, 0, 0, 1, 0, 0, 0, 98, 3, 0, 1, 0, 0, 0, 0, 0, 0])
        XCTAssertEqual(LoomRustPacket(.double(-0.0)).bytes, Array("LPI1".utf8) + [4, 0, 0, 0, 0, 0, 0, 0, 128])
        XCTAssertEqual(LoomRustPacket(.spans(LoomParsedSpans(plain: "hi"))).bytes, LoomRustPacket(.list([.record(["text": .string("hi")])])).bytes)
        XCTAssertEqual(LoomRustPacket(value).bytes, LoomRustPacket.encodeFallback(value))
        for size in [CGSize(width: 0, height: 0), CGSize(width: -0.0, height: 123.5), CGSize(width: 412.25, height: 9999.75)] {
            XCTAssertEqual(LoomRustPacket.size(size), LoomRustPacket(.list([.double(Double(size.width)), .double(Double(size.height))])).bytes)
        }
    }

    func testFastPacketMatchesFallbackOnShapesStringsDoublesAndSpans() {
        let bridged = (NSString(string: "héllo 😀 world!") as String)
        let strings = (0 ... 96).map { String(repeating: "x", count: $0) } + ["", "a", "é", "😀", bridged]
        var cases: [Value] = strings.map { .string($0) }
        for count in [0, 1, 2, 7, 8, 9, 15, 16, 17, 60] {
            let doubles = (0 ..< count).map { Value.double(Double($0) * 0.125 - 1.0) }
            cases.append(.list(doubles))
            cases.append(.list(doubles + [.string("tail"), .null]))
            cases.append(.list([.int(1)] + doubles))
        }
        for keyLen in [0, 1, 3, 4, 5, 11, 12, 13, 25] {
            cases.append(.record([String(repeating: "k", count: keyLen): .null]))
        }
        let shared = LoomShape.of(["a", "b", "longKeyNameHere", "s", "w"])
        let alt = LoomShape.of(["id", "z"])
        let rows: [Value] = (0 ..< 24).map { i in
            if i % 3 == 0 {
                return .record(LoomRecord(shape: alt, values: [.int(i), .spans(LoomParsedSpans(plain: "span \(i)"))]))
            }
            return .record(LoomRecord(shape: shared, values: [
                .string(strings[i % strings.count]),
                .bool(i % 2 == 0),
                .double(Double(i)),
                .spans(LoomParsedSpans(plain: "msg \(i)")),
                .list((0 ..< (i % 18)).map { .double(Double($0)) }),
            ]))
        }
        cases.append(.list(rows))
        cases.append(.list((0 ... 255).map { .double(Double($0) / 100) }))
        cases.append(.list([.double(-0.0), .double(.nan), .double(.infinity), .double(.leastNonzeroMagnitude)]))
        cases.append(.list([.double(0.01), .double(2.55), .string("tail")]))
        let wide = LoomRecord(pairs: (0 ..< 80).map { ("field_\($0)", .int($0)) })
        cases.append(.list([.record(wide), .record(wide)]))
        for sent in cases {
            let fast = LoomRustPacket(sent).bytes
            let fallback = LoomRustPacket.encodeFallback(sent)
            XCTAssertEqual(fast, fallback)
            XCTAssertEqual(LoomRustPacket(sent, compact: true).bytes, LoomRustPacket.encodeFallback(sent, compact: true))
        }
    }

    func testRandomValuesComeBackFromAPacket() {
        var random = SystemRandomNumberGenerator()
        func number() -> UInt64 { random.next() >> UInt64.random(in: 0 ... 63, using: &random) }
        func value(_ depth: Int) -> Value {
            switch Int.random(in: 0 ... (depth < 5 ? 7 : 4), using: &random) {
            case 0: return .null
            case 1: return .bool(Bool.random(using: &random))
            case 2: return .int(Int(truncatingIfNeeded: number()))
            case 3: return .double(Double(number()) / 3)
            case 4: return .string(String(repeating: "aé😀", count: Int(number() % 90)))
            case 5: return .list((0 ..< number() % 40).map { _ in .double(Double(number())) } + [value(depth + 1)])
            case 6: return .list((0 ..< number() % 9).map { _ in value(depth + 1) })
            default: return .record(LoomRecord(pairs: (0 ..< number() % 90).map { ("key \($0)", value(depth + 3)) }))
            }
        }
        for _ in 0 ..< 500 {
            let sent = value(0)
            let bytes = LoomRustPacket(sent).bytes
            XCTAssertEqual(bytes, LoomRustPacket.encodeFallback(sent))
            XCTAssertEqual(LoomRustPacket(sent, compact: true).bytes, LoomRustPacket.encodeFallback(sent, compact: true))
            var reader = LoomRustReader(Array(bytes.dropFirst(4)))
            XCTAssertEqual(reader.value(), sent)
            XCTAssertTrue(reader.isAtEnd)
        }
    }

    func testAPageSizedInsideALayoutPassIsShownInTheSamePicture() throws {
        final class Host: NSView { var size = CGSize.zero; override func layout() { super.layout(); subviews.first?.setFrameSize(size) } }
        final class Picture: CALayer { var taken: (() -> Void)?; override func display() { taken?() } }
        try EventStage.open(.list((0 ..< 300).map { 30 + $0 % 7 * 5 }, opensAtEnd: true)) { stage in
            let view = stage.view, host = Host(frame: view.frame), picture = Picture()
            view.window?.contentView = host
            host.addSubview(view)
            view.layer?.addSublayer(picture)
            var shown: [CGFloat?] = []
            picture.taken = { shown.append(view.rustPage?.shownContent?.frame.height) }
            for height in [CGFloat](arrayLiteral: 437, 512, 371) {
                DispatchQueue.main.async { (host.size, host.needsLayout) = (CGSize(width: 300, height: height), true); picture.setNeedsDisplay() }
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
                XCTAssertEqual(view.frame.height, height)
                XCTAssertEqual(shown.last, height)
            }
            XCTAssertEqual(shown.count, 3)
        }
    }

    func testLazyRowResourcesDoNotLeaveEmptyRows() throws {
        let src = "import app\nmeta table = [\"margin\": 0.125, \"keep\": 1, \"padViewport\": true]\nstate rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for row in rows key row.k { let b = app.rowData(row.k, row.r); if b { ZStack { Text(b.t) }.frame(height: row.h).fillWidth().background(b.svc ? \"#2266cc\" : \"#cc3322\").id(\"r\\(row.k)\") } else { Spacer().frame(height: row.h).fillWidth().id(\"e\\(row.k)\") } }.rowHeight(row.h) } }.fillWidth().fillHeight()"
        var leases: [Int: (life: LoomLazyRowLifetime, revision: Int)] = [:], misses: [String] = []
        let lib = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k", "r"], kind: .pure, access: .app, summary: "")])])
        var stepTag = "init"
        lib.implement("app.rowData") { args in
            guard let k = args[0].asInt, let revision = args[1].asInt, leases[k]?.revision == revision else {
                misses.append("\(stepTag) \(args)"); return .null
            }
            if k == 2000 && revision == 1 { return .null }
            return .record(["svc": .bool(k % 5 == 0), "t": .string(k % 5 == 0 ? "Day \(k / 5)" : "Message \(k)")])
        }
        let doc = try LoomCompiler.compile(src, libraries: lib), size = CGSize(width: 340, height: 480)
        let rows: [Value] = (0 ..< 2000).map { i in .record(["k": .int(i), "r": .int(1), "h": .double(i % 5 == 0 ? 28 : Double(36 + (i % 5) * 14))]) }
        var ctx = LoomUIContext(theme: .light, localize: { $0 }); ctx.libraries = lib
        let view = LoomView(document: doc, theme: .light, initialState: ["rows": .list(rows)], frame: CGRect(origin: .zero, size: size), native: ctx, trust: .app, rendersInitially: false)
        view.configureTable(from: doc)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertTrue(view.bindLazyRowResources(to: list, prepare: { life, val in
            guard let key = life.key.asInt, case let .record(row) = val, let revision = row["r"]?.asInt else { return XCTFail() }
            leases[key] = (life, revision)
        }, retire: { life in
            if let key = life.key.asInt, leases[key]?.life === life { leases[key] = nil }
        }))
        let window = makeWindow(view); window.orderFrontRegardless(); defer { window.close() }
        view.setDeveloperRasterScale(1)
        view.updateNow(); flush(view); XCTAssertEqual(view.rustPage?.isLive, true)
        let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), maxY = max(0, scroll.contentSize.height - scroll.frame.height)
        func pixels(_ layer: CALayer) throws -> (red: Int, blue: Int, empty: Int, bytes: Data) {
            let buf = try LoomUITests.picture(of: layer, layer.bounds, scale: 1, bytesPerRow: Int(size.width) * 4)
            var red = 0, blue = 0, empty = 0
            for i in stride(from: 0, to: buf.count, by: 4) {
                let message = buf[i] > 180 && buf[i + 1] < 80 && buf[i + 2] < 80, service = buf[i] < 80 && buf[i + 2] > 180
                if message { red += 1 }; if service { blue += 1 }
                if i % (4 * Int(size.width)) == 40, !message, !service { empty += 1 }
            }
            return (red, blue, empty, buf)
        }
        func compare(_ step: String) throws -> Int {
            XCTAssertEqual(view.rustPage?.isLive, true, step)
            let rust = try pixels(XCTUnwrap(view.layer))
            let counts: [Int] = try swiftDrawing("rows-\(step)")
            let swift = (red: counts[0], blue: counts[1], bytes: try swiftPixels("rows-\(step)", count: rust.bytes.count))
            XCTAssertGreaterThan(swift.blue, 1000, step); XCTAssertGreaterThan(swift.red, 80000, step)
            XCTAssertEqual(rust.blue, swift.blue, accuracy: 200, step); XCTAssertEqual(rust.red, swift.red, accuracy: 200, step)
            XCTAssertEqual(rust.bytes.count, swift.bytes.count, step)
            XCTAssertTrue(zip(rust.bytes, swift.bytes).allSatisfy { abs(Int($0) - Int($1)) <= 1 }, step)
            return rust.empty
        }
        for (si, y) in [maxY - 260, maxY - 900, maxY - 1700, maxY - 1200, maxY - 2200, maxY - 1500, maxY - 2600, maxY - 1800].enumerated() {
            stepTag = "scroll-\(si)"; view.scroll(scroll, toOffset: max(0, min(maxY, y)), animated: false)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)); flush(view)
            XCTAssertEqual(try compare(stepTag), 0)
            let rev = si + 2
            let ops: [LoomListOp] = leases.keys.sorted().compactMap { k in
                guard k % 5 == 0 else { return nil }
                leases[k]?.revision = rev
                return .update(key: .int(k), record: .record(["k": .int(k), "r": .int(rev), "h": .double(28)]), at: k)
            }
            stepTag = "update-\(si)"; XCTAssertTrue(view.runtime.applyListOps("rows", ops)); view.updateNow(); flush(view)
            XCTAssertEqual(try compare(stepTag), 0)
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)); flush(view)
        XCTAssertEqual(try compare("settled"), 0)
        view.theme = .dark; flush(view)
        let at = try XCTUnwrap(view.rustPage?.firstVisibleRow()).index + 1
        func edit(_ op: LoomListOp, _ name: String, empty: Int = 0) throws {
            stepTag = name; XCTAssertTrue(view.runtime.applyListOps("rows", [op])); view.updateNow(); flush(view)
            XCTAssertEqual(try compare(name), empty, name)
        }
        try edit(.insert(at: at, record: .record(["k": .int(2000), "r": .int(1), "h": .double(28)])), "pending", empty: 28)
        XCTAssertNotNil(leases[2000]); leases[2000]?.revision = 2
        try edit(.patch(key: .int(2000), fields: ["r": .int(2)], at: at), "arrived")
        try edit(.remove(key: .int(2000), at: at), "removed")
        XCTAssertNil(leases[2000]); XCTAssertTrue(misses.isEmpty, "\(misses.count) reads without a lease: \(misses.prefix(8))")
    }

    private func openPage(_ src: String, size: CGSize = CGSize(width: 300, height: 100)) throws -> (LoomView, NSWindow) {
        let view = LoomView(document: try LoomCompiler.compile(src), theme: .light, frame: CGRect(origin: .zero, size: size), trust: .app)
        let window = makeWindow(view); window.orderFrontRegardless(); view.updateNow(); flush(view)
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout)
        return (view, window)
    }

    func testRenderedTextSearchAndRevealStayOnTheRustPage() throws {
        let trial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = true; defer { LoomSwiftTrial.enabled = trial }
        let content = String(repeating: "row \u{1F600} note ", count: 160)
        let (tall, w1) = try openPage("ScrollView { Text(\"start\u{fffc}\(content)\").font(size: 16).frame(width: 240).selectable() }"); defer { w1.close() }
        let initial = tall.renderedTextSnapshot().matches("note")
        XCTAssertEqual(initial.count, 160)
        let last = try XCTUnwrap(initial.last)
        XCTAssertTrue(tall.rects(for: last).isEmpty)
        XCTAssertTrue(tall.reveal(last))
        let after = tall.renderedTextSnapshot(), matches = after.matches("note"), selected = try XCTUnwrap(matches.last)
        XCTAssertEqual(try XCTUnwrap(after.segments.last).sourceRange.location, 6)
        XCTAssertTrue(tall.rects(for: try XCTUnwrap(matches.first)).isEmpty)
        XCTAssertFalse(tall.rects(for: selected).isEmpty)
        let normal = tall.theme.color(.token("accent"), default: "accent"), active = try XCTUnwrap(normal.copy(alpha: 0.4))
        XCTAssertTrue(tall.setFindHighlights(matches, selected: selected, color: normal, selectedColor: active))
        XCTAssertEqual(tall.renderedTextState?.overlays.count, 2)
        XCTAssertTrue(tall.rustDeferredLayout)
        let (culled, w2) = try openPage("state value = \"old target\"\nScrollView { VStack(spacing: 0, alignment: .leading) { Rect().frame(height: 180) Text(value).selectable() Rect().frame(height: 180) } }", size: CGSize(width: 140, height: 154)); defer { w2.close() }
        let snap = culled.renderedTextSnapshot(), found = try XCTUnwrap(snap.matches("target").first)
        XCTAssertTrue(culled.rects(for: found).isEmpty)
        XCTAssertTrue(culled.reveal(found))
        let shown = culled.renderedTextSnapshot(), shownMatch = try XCTUnwrap(shown.matches("target").first)
        XCTAssertFalse(culled.rects(for: shownMatch).isEmpty)
        culled.runtime.set("value", .string("new text")); culled.updateNow(); flush(culled)
        XCTAssertFalse(culled.isCurrent(shown)); XCTAssertFalse(culled.reveal(shownMatch))
        XCTAssertTrue(culled.rustDeferredLayout)
        for src in ["ViewThatFits { ScrollView { List { for i in range(0, 10) { Text(\"a\") } } }.frame(width: 1000) Text(\"b\") }",
                    "state page = 0\nPager(selection: $page) { Text(\"a\") ScrollView { List { for i in range(0, 10) { Text(\"b\") } } } }"] {
            let (v, w) = try openPage(src, size: CGSize(width: 300, height: 200)); defer { w.close() }
            XCTAssertNil(v.makeTextSearch(in: try XCTUnwrap(v.runtime.lazyForEaches.first), query: "a"))
            XCTAssertTrue(v.rustDeferredLayout)
        }
    }

    func testHorizontalSwipeAndPagerStayOnTheRustPage() throws {
        let trial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = true; defer { LoomSwiftTrial.enabled = trial }
        let src = try Self.fixture("rust-horizontal-swipe")
        let (view, w1) = try openPage(src, size: CGSize(width: 140, height: 154)); defer { w1.close() }
        let owns = { (x: CGFloat, y: CGFloat) in view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: x, y: y), to: nil), edgeZone: { _ in 20 }) }
        XCTAssertTrue(owns(70, 17))
        XCTAssertTrue(owns(70, 54))
        XCTAssertTrue(owns(130, 94))
        XCTAssertFalse(owns(70, 94))
        XCTAssertFalse(owns(70, 134))
        XCTAssertTrue(view.rustDeferredLayout)
        let (pager, w2) = try openPage("state page = 0\nPager(selection: $page) { Text(\"a\") Text(\"b\") }", size: CGSize(width: 140, height: 154)); defer { w2.close() }
        XCTAssertFalse(pager.pagerBlocksSwipeBack)
        pager.runtime.set("page", .int(1)); pager.updateNow(); flush(pager)
        XCTAssertTrue(pager.pagerBlocksSwipeBack)
        XCTAssertTrue(pager.rustDeferredLayout)
    }

    func testAccessibilityHitTestSegmentFramesAndMenusStayOnTheRustPage() throws {
        let trial = LoomSwiftTrial.enabled; LoomSwiftTrial.enabled = true; defer { LoomSwiftTrial.enabled = trial }
        let src = try Self.fixture("rust-segment-menus")
        let view = LoomView(document: try LoomCompiler.compile(src), theme: .light, frame: CGRect(x: 0, y: 0, width: 320, height: 140), trust: .app)
        let window = makeWindow(view); window.orderFrontRegardless(); view.updateNow(); flush(view); defer { window.close() }
        XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout)
        let roots = try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement])
        let button = try XCTUnwrap(roots.first { $0.accessibilityRole() == .button })
        let group = try XCTUnwrap(roots.first { $0.accessibilityRole() == .tabGroup })
        let items = try XCTUnwrap(group.accessibilityChildren()).compactMap { $0 as? LoomSegmentAccessibilityItem }
        XCTAssertEqual(items.map { $0.accessibilityLabel() ?? "" }, ["One", "Two"])
        let second = try XCTUnwrap(group.accessibilityChildren()).compactMap { $0 as? LoomSegmentAccessibilityItem }
        XCTAssertTrue(zip(items, second).allSatisfy { $0 === $1 })
        let buttonFrame = button.accessibilityFrame(), tabFrame = items[1].accessibilityFrame()
        XCTAssertFalse(buttonFrame.isEmpty); XCTAssertFalse(tabFrame.isEmpty)
        XCTAssertTrue(view.accessibilityHitTest(CGPoint(x: buttonFrame.midX, y: buttonFrame.midY)) as AnyObject? === button)
        XCTAssertTrue(view.accessibilityHitTest(CGPoint(x: tabFrame.midX, y: tabFrame.midY)) as AnyObject? === items[1])
        XCTAssertTrue(button.accessibilityPerformShowMenu())
        view.updateNow(); flush(view)
        XCTAssertEqual(view.runtime.value(of: "picked"), .int(-1))
        XCTAssertGreaterThan(view.runtime.value(of: "mx")?.asDouble ?? -1, 0)
        XCTAssertTrue(items[1].accessibilityPerformShowMenu())
        view.updateNow(); flush(view)
        XCTAssertEqual(view.runtime.value(of: "picked"), .int(1))
        let segments = try XCTUnwrap(items[0].element)
        XCTAssertTrue(view.openSegmentMenu(segments, index: 0))
        view.updateNow(); flush(view)
        XCTAssertEqual(view.runtime.value(of: "picked"), .int(0))
        XCTAssertTrue(view.hasOwnParts(segments)); XCTAssertNil(view.shownControl(segments))
        view.runtime.set("hide", .bool(true)); view.updateNow(); flush(view)
        XCTAssertEqual(group.accessibilityChildren()?.count, 0)
        XCTAssertTrue(view.rustDeferredLayout)
    }
}
#endif

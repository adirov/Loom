#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RustPageChangeTests: XCTestCase {
    private var windows: [NSWindow] = []
    private func makeHostedView(_ source: String, state: [String: Value], size: CGSize, layers: LoomHostedLayerFactory? = nil) throws -> (LoomView, NSWindow) {
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: state, frame: CGRect(origin: .zero, size: size), layers: layers, trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = view; window.orderFrontRegardless()
        view.updateNow(); flush(view)
        windows.append(window)
        return (view, window)
    }

    private func flush(_ view: LoomView) { view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }; CATransaction.flush() }
    private func firstScroll(in root: Element) -> Element? { root.kind == .scroll ? root : root.children.lazy.compactMap(firstScroll(in:)).first }
    private func realizedCount(in view: LoomView) -> Int { view.runtime.lazyForEaches.reduce(0) { $0 + ($1.lazyRows?.compactMap { $0 }.count ?? 0) } }

    private func withRustUI(_ isOn: Bool = true, _ body: () throws -> Void) rethrows {
        let wasOn = LoomRustPage.isOn, oldUI = getenv("TG_RUST_UI").map { String(cString: $0) }
        setenv("TG_RUST_UI", isOn ? "1" : "0", 1); LoomRustPage.isOn = isOn
        defer { LoomRustPage.isOn = wasOn; if let oldUI { setenv("TG_RUST_UI", oldUI, 1) } else { unsetenv("TG_RUST_UI") } }
        defer { windows.reversed().forEach { $0.close() }; windows.removeAll() }
        try body()
    }

    func testParticlesAndSpoilerDustLeaveSwiftLayoutAsleep() throws {
        try withRustUI {
            let (view, window) = try makeHostedView("""
            VStack {
                Particles(image: "star", birthRate: 20, lifetime: 1).frame(width: 40, height: 40)
                Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)
            }
            """, state: [:], size: CGSize(width: 100, height: 100))
            defer { window.close() }
            XCTAssertEqual(view.rustPage?.isLive, true)
            XCTAssertTrue(view.rustDeferredLayout)
            view.effectBudget = .plugin
            view.updateNow(); flush(view)
            XCTAssertFalse(view.rustDeferredLayout)
        }
    }

    func testAFlightIsMirroredWhileTheSwiftLayoutStillSleeps() throws {
        try withRustUI {
            let (view, _) = try makeHostedView("Rect().frame(width: 40, height: 20).keyframes(opacity: [1, 0], duration: 0.3).id(\"flight\")", state: [:], size: CGSize(width: 100, height: 60))
            XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout)
            XCTAssertTrue(view.mirrorKeyframes(of: "flight", onto: CALayer())); XCTAssertFalse(view.rustDeferredLayout)
        }
    }

    func testCancelEntranceStopsTheFadeOnRustLayers() throws {
        try withRustUI {
            let (view, _) = try makeHostedView(#"Text("message").id("row")"#, state: [:], size: CGSize(width: 160, height: 40))
            let row = try XCTUnwrap(view.element(id: "row")), layer = try XCTUnwrap(view.rustPage?.layers(of: [row])[ObjectIdentifier(row)]?.first)
            let motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile("state entryDirectives = map(range(128), bits => 4)\nSpacer()")))
            motion.begin(view: view, rows: { [:] })
            motion.end(LoomRowMotionPlan(fadeIn: [1]), view: view, rows: { [1: row] })
            XCTAssertNotNil(layer.animation(forKey: LoomRowMotion.fadeKey))
            LoomRowMotion.cancelEntrance(of: row, in: view)
            XCTAssertNil(layer.animation(forKey: LoomRowMotion.fadeKey))
        }
    }

    func testAPressMovesTheLayersTheRustPageShows() throws {
        try withRustUI {
            let source = """
            HStack(spacing: 20) {
                ZStack { Rect().fill("#ff0000").frame(width: 10, height: 10) }.frame(width: 40, height: 40).glass(radius: 20, interactive: true).onTap { }.id("glass")
                ZStack { Rect().fill("#00ff00").frame(width: 10, height: 10) }.frame(width: 40, height: 40).pressScale(0.9).onTap { }.id("scale")
                ZStack { Rect().fill("#0000ff").frame(width: 10, height: 10) }.frame(width: 40, height: 40).pressOpacity(0.5).onTap { }.id("dim")
            }
            """
            let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 60))
            for (id, key) in [("glass", LoomGlassTouch.key), ("scale", LoomView.pressScaleKey), ("dim", "loom.pressDim")] {
                let element = try XCTUnwrap(view.element(id: id)), frame = view.rect(of: element)
                XCTAssertEqual(view.rustPage?.isLive, true)
                func shown() -> [CALayer] { view.rustPage?.layers(of: [element])[ObjectIdentifier(element)] ?? [] }
                XCTAssertFalse(shown().isEmpty, id)
                func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
                    try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: frame.midX + 4, y: frame.midY), to: nil), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber,
                                                     context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                }
                view.mouseDown(with: try mouse(.leftMouseDown))
                XCTAssertTrue(shown().allSatisfy { $0.animation(forKey: key)?.isRemovedOnCompletion == false }, id)
                view.mouseUp(with: try mouse(.leftMouseUp))
                XCTAssertTrue(shown().allSatisfy { $0.animation(forKey: key)?.isRemovedOnCompletion != false }, id)
                guard id == "glass" else { continue }
                XCTAssertTrue(view.pressGlass(id: id, transform: LoomView.glassPressTransform(size: frame.size, stretch: .zero), motion: .liftOn))
                XCTAssertTrue(shown().allSatisfy { $0.animation(forKey: key)?.isRemovedOnCompletion == false }, id)
                let target = try XCTUnwrap((shown().first?.animation(forKey: key) as? CABasicAnimation)?.toValue as? NSValue).caTransform3DValue
                XCTAssertGreaterThan(target.m11, 1)
            }
        }
    }

    func testPinnedPicturesStandAtTheirRowsOnTheRustPage() throws {
        try withRustUI {
            let size = CGSize(width: 200, height: 300)
            let (list, _) = try makeHostedView("state rows = range(40)\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()", state: [:], size: size)
            let source = "state groups = [0, 1, 2, 3]\nZStack(alignment: .topLeading) { for g in groups key g { Circle().fill(\"#ff0000\").frame(width: 30, height: 30).rowPin(id: \"p\\(g)\", from: g * 10, to: g * 10 + 9, line: 8, edge: .bottom, bottom: 4).id(\"p\\(g)\") } }.fillWidth().fillHeight()"
            let pins = LoomView(document: try LoomCompiler.compile(source), theme: .light, initialState: [:], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
            list.addSubview(pins)
            pins.updateNow(); flush(pins)
            pins.pinRows(to: list)
            let scroll = try XCTUnwrap(list.firstScroll())
            func check(_ step: String, line: UInt = #line) throws {
                XCTAssertEqual(pins.rustPage?.isLive, true, step, line: line)
                let offset = scroll.scrollOffset.y
                for g in 0 ..< 4 {
                    let element = try XCTUnwrap(pins.element(withId: "p\(g)"))
                    let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: element), "\(step) \(g)", line: line)
                    let end = CGFloat(g + 1) * 500 - offset, start = CGFloat(g) * 500 - offset
                    let bottom = max(start + 30, min(end - 4, 300 - 8))
                    XCTAssertEqual(layer.transform.m42 + 30, bottom, accuracy: 5, "\(step) \(g)", line: line)
                }
            }
            try check("open")
            for offset in [CGFloat(260), 730, 1400] {
                list.scroll(scroll, by: offset - scroll.scrollOffset.y); flush(list); flush(pins)
                try check("at \(offset)")
            }
            pins.publish("groups", .list([.int(0), .int(2), .int(1), .int(3)])); pins.updateNow(); flush(pins)
            try check("changed")
            list.scroll(scroll, by: -500); flush(list); flush(pins)
            try check("back")
        }
    }

    func testTheRowUnderThePointerIsColouredOnTheRustPage() throws {
        try withRustUI {
            let source = "state n = 0\nVStack(spacing: 0) { for i in range(0, 3) { HStack { Rect().fill(\"#0000ff\").frame(width: 12, height: 12); Text(\"row \\(i) \\(n)\") }.padding(4).fillWidth().hoverColor(\"#ff0000\").cornerRadius(6).onTap { n += 1 }.id(\"r\\(i)\") } }"
            let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 90))
            func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor?.components == [1, 0, 0, 1] && layer.cornerRadius == 6 ? [layer] : []) + (layer.sublayers ?? []).flatMap(fills) }
            let root = try XCTUnwrap(view.layer), row = try XCTUnwrap(view.element(id: "r1")), frame = view.rect(of: row)
            func move(_ point: CGPoint) throws {
                view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
            }
            try move(CGPoint(x: frame.midX, y: frame.midY))
            XCTAssertEqual(view.rustPage?.isLive, true)
            let shown = fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }
            XCTAssertEqual(shown.map { view.content.convert($0.bounds, from: $0) }, [frame])
            view.runtime.set("n", .int(5)); view.updateNow(); flush(view)
            XCTAssertFalse(fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }.isEmpty)
        }
    }

    func testAPageWithAFieldStaysAtItsEndBelowATallElement() throws {
        try withRustUI {
            let (view, window) = try makeHostedView("state tall = 900\nstate draft = \"\"\nVStack(spacing: 0) { ScrollView(anchor: .bottom) { VStack(spacing: 0) { List(spacing: 0) { for i in range(200) key i { Rect().frame(width: 50, height: 90) } }; Rect().frame(width: 50, height: tall) } }.grow(); TextField(text: $draft) }", state: [:], size: CGSize(width: 300, height: 400))
            defer { window.close() }
            for height in [950.0, 1000, 1050] { view.runtime.set("tall", .double(height)); view.updateNow(); flush(view); XCTAssertEqual(view.rustPage?.firstVisibleRow()?.index, 200) }
        }
    }

    func testDeferredSwiftLayoutSupportsClickAccessibilityAndText() throws {
        try withRustUI {
            let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: 1 + ($0 % 5) * 6))]) })
            let src = "state rows = []\nstate picked = -1\nScrollView { List(spacing: 4) { for item in rows key item.id { HStack { Text(item.body).id(\"t\\(item.id)\") }.padding(8).fillWidth().onTap { picked = item.id }.id(\"r\\(item.id)\") } } }"
            let (view, window) = try makeHostedView(src, state: ["rows": items], size: CGSize(width: 300, height: 240))
            XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
            let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root))
            view.scroll(scroll, toOffset: 1600, animated: false); flush(view)
            _ = view.runtime.applyListOps("rows", [.patch(key: .int(5), fields: ["body": .string("updated 5")], at: 5)])
            view.updateNow(); flush(view)
            XCTAssertTrue(view.rustDeferredLayout); XCTAssertEqual(realizedCount(in: view), 0)
            let shown = try XCTUnwrap(view.rustPage?.firstVisibleRow()); XCTAssertGreaterThan(shown.index, 10)
            let location = view.convert(CGPoint(x: 150, y: shown.place + 14), to: nil)
            let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: location, modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
            let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: location, modifierFlags: [], timestamp: 1.05, windowNumber: window.windowNumber, context: nil, eventNumber: 2, clickCount: 1, pressure: 0))
            view.mouseDown(with: down); view.mouseUp(with: up)
            XCTAssertEqual(view.runtime.value(of: "picked"), .int(shown.index))
            view.scroll(scroll, toOffset: 2400, animated: false); flush(view); XCTAssertTrue(view.rustDeferredLayout)
            let shownForText = try XCTUnwrap(view.rustPage?.firstVisibleRow())
            let textEl = try XCTUnwrap(view.element(id: "t\(shownForText.index)"))
            XCTAssertTrue((view.laidText(of: textEl) as String?)?.hasPrefix("row \(shownForText.index) ") == true)
            view.scroll(scroll, toOffset: 800, animated: false); flush(view); XCTAssertTrue(view.rustDeferredLayout)
            let shownForAx = try XCTUnwrap(view.rustPage?.firstVisibleRow())
            func labels(_ items: [Any]) -> [String] { items.flatMap { ($0 as? NSAccessibilityElement).map { [$0.accessibilityLabel(), $0.accessibilityValue() as? String].compactMap { $0 } + labels($0.accessibilityChildren() ?? []) } ?? [] } }
            XCTAssertTrue(labels(view.accessibilityChildren() ?? []).contains { $0.hasPrefix("row \(shownForAx.index) ") })
        }
    }

    private func fieldLayers(_ view: LoomView) throws -> [(name: String, layer: CALayer, own: CALayer)] {
        try ["search", "tokens"].map { id in
            let element = try XCTUnwrap(view.element(id: id)), control = view.nativeControl(for: element)
            let layer = (control as? LoomSearchFieldControl)?.search.layer ?? (control as? LoomTokenFieldControl)?.field.layer
            return (id, try XCTUnwrap(layer), try XCTUnwrap(element.renderObject as? CALayer))
        }
    }

    private func assertFieldsAreSeen(_ view: LoomView, live: Bool = true, _ step: String, line: UInt = #line) throws {
        XCTAssertEqual(view.rustPage?.isLive, live, step, line: line)
        for (name, layer, own) in try fieldLayers(view) {
            let above = Array(sequence(first: layer, next: \.superlayer))
            XCTAssertTrue(above.contains { $0 === view.layer }, "\(step): \(name) is outside of the view", line: line)
            XCTAssertTrue(above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, "\(step): \(name) is hidden", line: line)
            XCTAssertEqual(layer.superlayer === own, !live, "\(step): \(name) is in the wrong layer", line: line)
            let shown = layer.convert(layer.bounds, to: view.content), place = view.rect(of: try XCTUnwrap(view.element(id: name)))
            XCTAssertEqual(shown.minY, place.minY, accuracy: 1, "\(step): \(name)", line: line)
        }
    }

    private static let fields = """
    state query = ""
    state name = ""
    state count = 0
    state dashed = false
    state tokens = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"]]
    ScrollView {
        VStack(spacing: 8, alignment: .leading) {
            SearchField("Search", text: $query).id("search").frame(width: 200, height: 32)
            TokenField("Find", text: $name, tokens: tokens).id("tokens").frame(width: 260)
            Text("count \\(count)")
            if dashed { Rect().border(.red, 2, dash: [4, 2]).frame(width: 40, height: 20) }
            Rect().fill("#dddddd").frame(width: 100, height: 900)
        }
    }.id("list")
    """

    func testFieldsStayInTheRustLayerWhileThePageIsLive() throws {
        try withRustUI {
            let size = CGSize(width: 300, height: 240)
            let (view, _) = try makeHostedView(Self.fields, state: [:], size: size), (other, _) = try makeHostedView(Self.fields, state: [:], size: size)
            func update(_ step: String, live: Bool = true, line: UInt = #line) throws {
                for turn in 1 ... 2 {
                    view.updateNow(); flush(view)
                    try assertFieldsAreSeen(view, live: live, "\(step), update \(turn)", line: line)
                }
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
    }

    func testAHalfTypedQueryOutlivesUpdatesAndARefusal() throws {
        try withRustUI {
            let (view, window) = try makeHostedView(Self.fields, state: [:], size: CGSize(width: 300, height: 240))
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
    }

    func testAPresentedFieldIsSeenInItsHost() throws {
        try withRustUI {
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

    func testAHostedLayerComesBackWithItsPicture() throws {
        for isOn in [false, true] {
            try withRustUI(isOn) {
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
    }

    func testAHostedLayerStaysInTheRustPageWhenSwiftDrawsAgain() throws {
        try withRustUI {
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
    }

    func testAHostedLayerIsSeenAfterARefusalAndAfterIt() throws {
        try withRustUI {
            try withHostedPicture { view, check in
                view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
                XCTAssertEqual(view.rustPage?.isLive, false); check(true, "refused")
                view.runtime.set("count", .int(1)); view.updateNow(); flush(view); check(true, "refused, another value")
                view.runtime.set("dashed", .bool(false)); view.theme = .dark; view.updateNow(); flush(view)
                XCTAssertEqual(view.rustPage?.isLive, true); check(true, "live again")
            }
        }
    }

    private func mouse(_ view: LoomView, _ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1) throws {
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: x, y: y), to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                     windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: clicks, pressure: type == .leftMouseUp ? 0 : 1))
        switch type {
        case .leftMouseDown: view.mouseDown(with: event)
        case .leftMouseDragged: view.mouseDragged(with: event)
        case .mouseMoved: view.mouseMoved(with: event)
        default: view.mouseUp(with: event)
        }
    }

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

    private func checkSameAsSwift(_ source: String, state: [String: Value] = [:], size: CGSize = CGSize(width: 240, height: 160), theme: LoomTheme = .light,
                                  _ steps: [(name: String, marks: Bool?, body: (LoomView) throws -> Void)]) throws {
        let ignored = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        defer { LoomView.framesIgnoreOcclusion = ignored }
        try withRustUI {
            var pictures: [[NSBitmapImageRep]] = []
            for isRust in [false, true] {
                LoomRustPage.isOn = isRust
                let (view, window) = try makeHostedView(source, state: state, size: size)
                defer { window.close() }
                view.theme = theme
                view.updateNow()
                window.backgroundColor = theme.isDark ? .black : .white
                var taken = [try picture(view)]
                for step in steps {
                    try step.body(view)
                    taken.append(try picture(view))
                }
                XCTAssertEqual(view.rustPage?.isLive == true, isRust)
                pictures.append(taken)
            }
            XCTAssertLessThan(try differing(pictures[0][0], pictures[1][0]), 12, "open")
            for (index, step) in steps.enumerated() {
                XCTAssertLessThan(try differing(pictures[0][index + 1], pictures[1][index + 1]), 12, step.name)
                if let marks = step.marks { XCTAssertEqual(try differing(pictures[1][index + 1], pictures[1][0]) > 100, marks, step.name) }
            }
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
                    for clicks in 1 ... 2 {
                        try self.mouse($0, .leftMouseDown, place.x, place.y, clicks: clicks)
                        try self.mouse($0, .leftMouseUp, place.x, place.y, clicks: clicks)
                    }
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

    func testTheFocusRingIsShownAsInSwift() throws {
        let page = """
        state taps = 0
        state high = 0
        ScrollView { VStack(spacing: 12) {
            Rect().fill("#ffffff00").frame(height: high)
            for i in range(9) key i { HStack { Text("Button \\(i)") }.frame(width: 120, height: 30).background("#dddddd").cornerRadius(6).onTap { taps += 1 }.focusable().id("b\\(i)") }
        }.padding(10).fillWidth() }
        """
        let tab = { (forward: Bool) in { (view: LoomView) in view.moveFocus(forward: forward) } }
        let scroll = { (by: CGFloat) in { (view: LoomView) in view.scroll(try XCTUnwrap(self.firstScroll(in: view.runtime.root)), toOffset: by, animated: false) } }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page, theme: theme, [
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
        try withRustUI {
            let (view, window) = try makeHostedView(page, state: [:], size: CGSize(width: 240, height: 160))
            defer { window.close() }
            view.moveFocus(forward: true); flush(view)
            XCTAssertFalse(view.focusRing.superlayer == nil || view.focusRing.superlayer === view.content)
            view.scroll(try XCTUnwrap(firstScroll(in: view.runtime.root)), toOffset: 20, animated: false); flush(view)
            XCTAssertFalse(view.rustDeferredLayout)
            view.focus(nil); view.updateNow(); flush(view)
            XCTAssertTrue(view.focusRing.isHidden)
            view.scroll(try XCTUnwrap(firstScroll(in: view.runtime.root)), toOffset: 0, animated: false); flush(view)
            XCTAssertTrue(view.rustDeferredLayout)
        }
    }

    func testALongerSelectionLeavesThePageAsItIs() throws {
        try withRustUI {
            let (view, window) = try makeHostedView("VStack { Text(\"Some words to select\").selectable().id(\"t\") }.padding(20)", state: [:], size: CGSize(width: 240, height: 80))
            defer { window.close() }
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
    }

    func testRevealByIdLandsRustOnSameRowAsSwift() throws {
        try withRustUI {
            let source = "state messages = []\nScrollView(anchor: .bottom) { List(spacing: 4) { for m in messages key m.id { VStack { Text(m.body) }.padding(8).fillWidth().id(\"m\\(m.id)\") } } }"
            let messages = Value.list((1 ... 300).map { .record(["id": .int($0), "body": .string("msg \($0) " + String(repeating: "lorem ipsum ", count: 1 + ($0 * 7 % 11)))]) })
            let size = CGSize(width: 340, height: 360)
            LoomRustPage.isOn = false
            let (swiftView, _) = try makeHostedView(source, state: ["messages": messages], size: size)
            LoomRustPage.isOn = true
            let (rustView, _) = try makeHostedView(source, state: ["messages": messages], size: size)
            XCTAssertEqual(rustView.rustPage?.isLive, true)
            for target in [15, 150, 260, 42] {
                let id = "m\(target)"
                LoomRustPage.isOn = false; XCTAssertTrue(swiftView.reveal(id: id, animated: false, flash: false))
                LoomRustPage.isOn = true; XCTAssertTrue(rustView.reveal(id: id, animated: false, flash: false)); flush(rustView)
                XCTAssertEqual(rustView.rect(of: try XCTUnwrap(rustView.element(id: id))).minY, swiftView.rect(of: try XCTUnwrap(swiftView.element(id: id))).minY, accuracy: 2.0, "target \(id) Y mismatch")
                let rustFirst = try XCTUnwrap(rustView.rustPage?.firstVisibleRow())
                XCTAssertEqual(rustFirst.place, swiftView.rect(of: try XCTUnwrap(swiftView.element(id: "m\(rustFirst.index + 1)"))).minY, accuracy: 2.0, "first visible row mismatch after reveal(\(id))")
            }
        }
    }

    func testDeferredInitialLazySkipsStickyScanUntilWake() throws {
        try withRustUI {
            let src = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 4) { for item, i in rows key item.id { if i == 0 || item.day != rows[i - 1].day { Text(item.day).sticky() }; Text(item.body).padding(8).fillWidth().id(\"s\\(item.id)\") } } }"
            let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "day": .string("Day \($0 / 10)"), "body": .string("msg \($0)")]) })
            let (view, _) = try makeHostedView(src, state: ["rows": items], size: CGSize(width: 300, height: 240))
            let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
            XCTAssertEqual(view.rustPage?.isLive, true); XCTAssertEqual(list.rowCount, 0); XCTAssertNil(list.stickyRows)
            _ = view.runtime.applyListOps("rows", [.patch(key: .int(110), fields: ["body": .string("edited 110")], at: 110)])
            view.updateNow(); flush(view)
            XCTAssertEqual(list.rowCount, 0); XCTAssertNil(list.stickyRows)
            XCTAssertTrue(view.reveal(id: "s45", animated: false, flash: false)); flush(view)
            XCTAssertEqual(list.rowCount, 120); XCTAssertEqual(list.stickyRows?.count, 12)
            XCTAssertEqual(try XCTUnwrap(view.element(id: "s45")).frame.height > 0, true)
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
        try withRustUI {
            let source = "ZStack(alignment: .topLeading) { ScrollView { VStack(spacing: 10) { for row in rows { Rect().background(\"#808080\").frame(height: 40).fillWidth() } } }.fillWidth().fillHeight() Rect().background(\"#ff0000\").frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]) }.fillWidth().fillHeight()"
            let (view, _) = try makeHostedView("state rows = []\n" + source, state: ["rows": .list((0 ..< 40).map { .int($0) })], size: CGSize(width: 300, height: 240))
            let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), start = CGRect(x: 10, y: 100, width: 40, height: 20), middle = CGRect(x: 30, y: 50, width: 30, height: 15), end = CGRect(x: 50, y: 0, width: 20, height: 10)
            for (offset, box) in [(0.0, start), (100, middle), (200, end), (600, end), (100, middle), (0, start)] {
                view.scroll(scroll, toOffset: offset, animated: false); flush(view)
                XCTAssertEqual(try redBox(in: view), box, "scrolled by \(offset)")
            }
            XCTAssertEqual(view.rustPage?.isLive, true)
        }
    }

    private func inBothDisplays(_ body: (Bool) throws -> Void) throws {
        let wasIgnoring = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        defer { LoomView.framesIgnoreOcclusion = wasIgnoring }
        try withRustUI { for isRust in [false, true] { LoomRustPage.isOn = isRust; try body(isRust) } }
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
            try inBothDisplays { isRust in
                let (view, window) = try makeHostedView(test.source, state: ["rows": rows], size: CGSize(width: 420, height: 400))
                defer { window.close() }
                let list = try XCTUnwrap(scrolls(in: view.runtime.root).first)
                for offset in stride(from: 1000, through: 9000, by: 2000) { view.scroll(list, toOffset: CGFloat(offset), animated: false); flush(view) }
                let before = try firstRow(view, count: count)
                test.change(view); flush(view); view.updateNow(); flush(view)
                let after = try firstRow(view, count: count)
                XCTAssertLessThanOrEqual(abs(before.index - after.index), 1, "\(test.name), rust \(isRust)")
                XCTAssertGreaterThan(list.scrollPosition, 4000, "\(test.name), rust \(isRust)")
            }
        }
    }

    func testAScrolledStripKeepsItsPlaceWhenThePageChangesItsSize() throws {
        let source = "state rows = []\nVStack { ScrollView(.horizontal) { HList(spacing: 4) { for item in rows key item.id { Text(item.body).frame(width: 70, height: 40) } } }.id(\"strip\").frame(height: 60).fillWidth() }"
        for size in [CGSize(width: 260, height: 400), CGSize(width: 420, height: 300)] {
            try inBothDisplays { isRust in
                let (view, window) = try makeHostedView(source, state: ["rows": Self.rows], size: CGSize(width: 420, height: 400))
                defer { window.close() }
                let strip = try XCTUnwrap(scrolls(in: view.runtime.root).first)
                view.scroll(strip, byX: 3000); flush(view)
                XCTAssertEqual(strip.scrollPosition, 3000, accuracy: 1, "rust \(isRust)")
                view.setFrameSize(size); flush(view); view.updateNow(); flush(view)
                XCTAssertEqual(strip.scrollPosition, 3000, accuracy: 1, "rust \(isRust), \(size)")
            }
        }
    }

    private func scrolls(in root: Element) -> [Element] { (root.kind.isScroll ? [root] : []) + root.children.flatMap(scrolls(in:)) }

    func testALayerUsedAgainKeepsNothingOfItsFormerElement() throws {
        try withRustUI {
            let source = """
            state step = 0
            VStack(spacing: 0) {
                if step == 0 {
                    Rect().frame(width: 120, height: 40).background("#00ff00").cornerRadius(topLeading: 12, topTrailing: 12, bottomLeading: 12, bottomTrailing: 3).id("shape")
                }
                if step == 1 {
                    VStack(spacing: 0) { Rect().frame(width: 120, height: 40).background("#ff0000") }.cornerRadius(topLeading: 12, topTrailing: 12, bottomLeading: 12, bottomTrailing: 3).clip().id("clipped")
                }
                if step == 2 {
                    ZStack { Rect().frame(width: 120, height: 40).background("#0000ff") }.rowPin(id: "pin", from: 0, to: 1).id("pin")
                    VStack(spacing: 0) { Rect().frame(width: 60, height: 20).background("#ff00ff") }.opacity(0.5).id("row")
                }
                if step == 3 {
                    VStack(spacing: 0) { Rect().frame(width: 120, height: 40).background("#ff0000") }.opacity(0.5).id("first")
                    VStack(spacing: 0) { Rect().frame(width: 120, height: 40).background("#ff0000") }.opacity(0.5).id("second")
                }
            }.align(.leading).fillWidth().fillHeight()
            """
            let (view, window) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 160))
            defer { window.close() }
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
            func layers(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layers) }
            let shown = try ["first", "second"].flatMap { id in
                let element = try XCTUnwrap(view.element(id: id))
                return try XCTUnwrap(page.layers(of: [element])[ObjectIdentifier(element)]).flatMap(layers)
            }
            XCTAssertGreaterThan(shown.count, 1)
            XCTAssertTrue(shown.allSatisfy { CATransform3DIsIdentity($0.transform) && ($0.animationKeys() ?? []).isEmpty })
        }
    }

    private func apply(_ changes: [Value], to old: Value) throws -> (value: Value, rows: Int) {
        var result = old, rows = 0
        for change in changes {
            let parts = try XCTUnwrap(change.asList)
            if parts[0] == .int(0) { result = parts[2]; continue }
            var list: [Value]
            if case let .string(field) = parts[2], case let .record(record) = result { list = try XCTUnwrap(record[field]?.asList) } else { list = try XCTUnwrap(result.asList) }
            for operation in try XCTUnwrap(parts[4].asList) {
                guard let parts = operation.asList, case let .int(at) = parts[1], case let .int(count) = parts[2], let added = parts[3].asList else { return (.null, 0) }
                list.replaceSubrange(Int(at) ..< Int(at + count), with: added)
                rows += added.count
            }
            if case let .string(field) = parts[2], case let .record(record) = result {
                result = .record(LoomRecord(pairs: zip(record.keys, record.values).map { ($0, $0 == field ? .list(list) : $1) }))
            } else { result = .list(list) }
        }
        return (result, rows)
    }

    private func rows(_ ids: [Int]) -> Value { .list(ids.map { .record(["id": .int($0), "title": .string("row \($0)")]) }) }

    func testOnlyChangedRowsAreSent() throws {
        let old = rows(Array(0 ..< 300))
        for (ids, most) in [([0, 1, 900] + Array(3 ..< 300), 1), (Array(-1 ..< 300), 1), (Array(0 ..< 299), 0), (Array(5 ..< 300), 0), ([], 0), (Array(0 ..< 100) + [7, 8] + Array(100 ..< 300), 2)] {
            let made = try apply(LoomRustPage.change(3, from: old, to: rows(ids)), to: old)
            XCTAssertEqual(made.value, rows(ids))
            XCTAssertLessThanOrEqual(made.rows, most)
        }
    }

    func testRandomListsAndRecordsArriveWhole() throws {
        var random = SystemRandomNumberGenerator()
        func ids() -> [Int] { (0 ..< Int.random(in: 0 ... 9, using: &random)).map { _ in Int.random(in: 0 ... 3, using: &random) } }
        for _ in 0 ..< 2000 {
            let first = ids(), second = ids()
            XCTAssertEqual(try apply(LoomRustPage.change(0, from: rows(first), to: rows(second)), to: rows(first)).value, rows(second))
            let old = Value.record(["count": .int(first.count), "rows": rows(first), "side": rows(second)])
            for new in [Value.record(["count": .int(first.count), "rows": rows(second), "side": rows(first)]), .record(["count": .int(-1), "rows": rows(second), "side": rows(second)]), .record(["rows": rows(second)]), .null] {
                XCTAssertEqual(try apply(LoomRustPage.change(0, from: old, to: new), to: old).value, new)
            }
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

    func testOnlyBranchesWithAScrollAreaAreSearched() {
        let nodes = [Node(kind: .vstack, children: [1, 4]), Node(kind: .conditional, children: [2]), Node(kind: .group, children: [3]), Node(kind: .hscroll, children: [5]),
                     Node(kind: .hstack, children: [5, 5]), Node(kind: .text), Node(kind: .vstack, children: [99])]
        XCTAssertEqual(LoomRustPage.scrollBranches(nodes), [true, true, true, false, false, false, true])
    }

    func testLazyRowResourcesDoNotLeaveEmptyRows() throws {
        try withRustUI {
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
            let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false; window.contentView = view; window.orderFrontRegardless(); defer { window.close() }
            view.updateNow(); flush(view); XCTAssertEqual(view.rustPage?.isLive, true)
            let scroll = try XCTUnwrap(firstScroll(in: view.runtime.root)), maxY = max(0, scroll.contentSize.height - scroll.frame.height)
            func pixels(_ layer: CALayer) throws -> (red: Int, blue: Int, empty: Int, bytes: Data) {
                let buf = try XCTUnwrap(LoomRustCompare.Picture([.init(layer: layer)], scale: 1)?.bytes)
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
                view.restRows(false)
                defer { view.restRows(true) }
                let swift = try pixels(view.content)
                XCTAssertGreaterThan(swift.blue, 1000, step); XCTAssertGreaterThan(swift.red, 80000, step)
                XCTAssertEqual(rust.blue, swift.blue, accuracy: 200, step); XCTAssertEqual(rust.red, swift.red, accuracy: 200, step)
                XCTAssertEqual(rust.bytes.count, swift.bytes.count, step)
                XCTAssertTrue(zip(rust.bytes, swift.bytes).allSatisfy { abs(Int($0) - Int($1)) <= 1 }, step)
                return rust.empty
            }
            for (si, y) in [maxY - 260, maxY - 900, maxY - 1700, maxY - 1200, maxY - 2200, maxY - 1500, maxY - 2600, maxY - 1800].enumerated() {
                stepTag = "scroll \(si)"; view.scroll(scroll, toOffset: max(0, min(maxY, y)), animated: false)
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)); flush(view)
                XCTAssertEqual(try compare(stepTag), 0)
                let rev = si + 2
                let ops: [LoomListOp] = leases.keys.sorted().compactMap { k in
                    guard k % 5 == 0 else { return nil }
                    leases[k]?.revision = rev
                    return .update(key: .int(k), record: .record(["k": .int(k), "r": .int(rev), "h": .double(28)]), at: k)
                }
                stepTag = "update \(si)"; XCTAssertTrue(view.runtime.applyListOps("rows", ops)); view.updateNow(); flush(view)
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
    }
}
#endif

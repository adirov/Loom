import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RenderBugTests: XCTestCase {
    func render(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> (LoomView, NSWindow) {
        let view = try loomView(source, width: width, height: height, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func assertLayersFollowLayout(_ view: LoomView, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        var checked = 0
        func visit(_ e: Element) {
            if e.style.hidden { return }
            if let frame = view.renderer.layerFrameInRoot(e) {
                var expected = view.absoluteFrame(e)
                if e.kind == .divider || e.kind == .image || e.kind == .spinner { expected = expected.inset(by: e.style.padding) }
                expected = view.renderer.snap(expected)
                XCTAssertEqual(frame.minX, expected.minX, accuracy: 0.01, "\(label): \(e.kind) \(e.style.id) x", file: file, line: line)
                XCTAssertEqual(frame.minY, expected.minY, accuracy: 0.01, "\(label): \(e.kind) \(e.style.id) \(e.style.text.prefix(20)) y", file: file, line: line)
                XCTAssertEqual(frame.height, expected.height, accuracy: 0.01, "\(label): \(e.kind) \(e.style.id) height", file: file, line: line)
                checked += 1
            }
            e.children.forEach(visit)
        }
        visit(view.runtime.root)
        XCTAssertGreaterThan(checked, 0, label, file: file, line: line)
    }

    func testChildLayersFollowAContainerThatGainsALayerForAnimation() throws {
        let (view, window) = try render("""
        state d = 0
        state y = 0
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 40, height: 40).background("#ff0000").id("inner")
            }
                .frame(width: 40, height: 40)
                .opacity(1)
                .animation(duration: d)
                .id("box")
                .margin(leading: 12, top: y)
        }.frame(width: 200, height: 200)
        """)
        assertLayersFollowLayout(view, "initial")
        view.runtime.set("d", .double(0.2))
        set(view, "y", .double(48))
        CATransaction.flush()
        let inner = try XCTUnwrap(view.element(id: "inner"))
        let box = try XCTUnwrap(view.element(id: "box"))
        let boxLayer = try XCTUnwrap(box.renderObject as? CALayer)
        let innerLayer = try XCTUnwrap(inner.renderObject as? CALayer)
        XCTAssertTrue(innerLayer.superlayer === boxLayer)
        XCTAssertEqual(boxLayer.frame.minY, 48, accuracy: 0.01)
        XCTAssertEqual(innerLayer.frame.minY, 0, accuracy: 0.01)
        let move = try XCTUnwrap(boxLayer.animationKeys()?.compactMap { boxLayer.animation(forKey: $0) as? CABasicAnimation }.first { $0.keyPath == "position" })
        XCTAssertEqual((move.fromValue as? NSValue)?.pointValue.y ?? -1, 20, accuracy: 0.01)
        withExtendedLifetime(window) {}
    }

    func testAnAnimatedChildKeepsItsPlaceWhenItsContainerGainsOrLosesALayer() throws {
        let (view, window) = try render("""
        state d = 0.2
        state y = 0
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Rect().frame(width: 40, height: 40).background("#ff0000").id("inner")
                }
                    .frame(width: 40, height: 40)
                    .opacity(1)
                    .animation(duration: 0.2)
                    .id("fade")
            }
                .frame(width: 40, height: 40)
                .animation(duration: d)
                .id("box")
                .margin(leading: 12, top: y)
        }.frame(width: 200, height: 200)
        """)
        let fade = try XCTUnwrap(view.element(id: "fade"))
        let box = try XCTUnwrap(view.element(id: "box"))
        let fadeLayer = try XCTUnwrap(fade.renderObject as? CALayer)
        func moves(_ layer: CALayer) -> [CABasicAnimation] {
            (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CABasicAnimation }.filter { $0.keyPath == "position" }
        }
        XCTAssertNotNil(box.renderObject as? CALayer)
        CATransaction.flush()

        view.runtime.set("d", .double(0))
        set(view, "y", .double(24))
        CATransaction.flush()
        XCTAssertNil(box.renderObject as? CALayer, "a container without an animation draws no layer of its own")
        XCTAssertTrue(fadeLayer.superlayer != nil)
        XCTAssertEqual(fadeLayer.frame.origin, CGPoint(x: 12, y: 24))
        XCTAssertTrue(moves(fadeLayer).isEmpty, "a child moved into its container's host starts where it was drawn")
        assertLayersFollowLayout(view, "after losing the layer")

        view.runtime.set("d", .double(0.2))
        set(view, "y", .double(48))
        CATransaction.flush()
        let boxLayer = try XCTUnwrap(box.renderObject as? CALayer)
        XCTAssertTrue(fadeLayer.superlayer === boxLayer)
        XCTAssertEqual(fadeLayer.frame.origin, .zero)
        XCTAssertTrue(moves(fadeLayer).isEmpty, "a child moved into its container's new layer rides along with the container")
        let move = try XCTUnwrap(moves(boxLayer).first)
        XCTAssertEqual((move.fromValue as? NSValue)?.pointValue.y ?? -1, 44, accuracy: 0.01)
        withExtendedLifetime(window) {}
    }

    func testPressWithoutGlassReachesTheExternalGlassPress() throws {
        let (view, window) = try render("""
        state taps = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).background("#ff0000").onTap { taps = taps + 1 }.id("button")
        }.frame(width: 200, height: 200)
        """)
        var calls: [(String, Bool, LoomGlassPressMotion)] = []
        view.externalGlassPress = { element, transform, motion in
            calls.append((element.style.id, transform != nil, motion))
            return true
        }
        defer { window.close() }
        for (type, x, motion) in [(NSEvent.EventType.leftMouseDown, 20.0, LoomGlassPressMotion.liftOn), (.leftMouseDragged, 32, .immediate), (.leftMouseUp, 20, .liftOff)] {
            let count = calls.count
            send(type, to: view, CGPoint(x: x, y: view.isFlipped ? 20 : 180), at: ProcessInfo.processInfo.systemUptime)
            XCTAssertEqual(calls.count, count + 1)
            XCTAssertEqual(calls.last?.0, "button")
            XCTAssertEqual(calls.last?.1, motion != .liftOff)
            XCTAssertEqual(calls.last?.2, motion)
        }
    }

    func testAccordionRowsMoveWhenAnEarlierRowCloses() throws {
        let (view, window) = try render("""
        state open = 0
        state faq = [["q": "One", "a": "First answer"], ["q": "Two", "a": "Second answer that is long enough to wrap onto a second line in the card"], ["q": "Three", "a": "Third"], ["q": "Four", "a": "Fourth"]]
        VStack(spacing: 0, alignment: .leading) {
            for f, i in faq {
                if i > 0 { Rect().frame(height: 1).fillWidth().background("#0000001a") }
                VStack(spacing: 0, alignment: .leading) {
                    HStack(spacing: 0) {
                        Text(f.q).grow()
                        Text(open == i ? "-" : "+").frame(width: 22, height: 22).background(open == i ? .blue : "#7f7f7f1f").cornerRadius(11)
                    }.padding(v: 10).fillWidth().onTap { open = open == i ? -1 : i }
                    if open == i { Text(f.a).color("#6e6e73").padding(bottom: 12) }
                }
            }
            Spacer()
        }.padding(10).background("#ffffff")
        """)
        assertLayersFollowLayout(view, "initial")
        for value in [2, -1, 1, 3, 0, -1] {
            set(view, "open", .int(value))
            assertLayersFollowLayout(view, "open \(value)")
        }
        _ = window
    }

    func testFilteredSortedAndHiddenRowsMove() throws {
        let (view, window) = try render("""
        state items = [["n": "a", "t": "x"], ["n": "b", "t": "y"], ["n": "c", "t": "x"], ["n": "d", "t": "y"], ["n": "e", "t": "x"]]
        state tag = "all"
        state showFirst = true
        state reversed = false
        VStack(spacing: 4, alignment: .leading) {
            if showFirst { Text("Header").padding(8).background("#eeeeee") }
            for it in reversed ? reverse(tag == "all" ? items : filterEq(items, "t", tag)) : (tag == "all" ? items : filterEq(items, "t", tag)) {
                HStack(spacing: 6) {
                    Circle().frame(width: 8, height: 8).fill(.accent)
                    Text(it.n)
                    Spacer()
                    Text(it.t).color(.secondary)
                }.padding(6)
            }
            Spacer()
        }.background("#ffffff")
        """)
        assertLayersFollowLayout(view, "initial")
        set(view, "tag", .string("y"))
        assertLayersFollowLayout(view, "filter y")
        set(view, "tag", .string("all"))
        assertLayersFollowLayout(view, "filter all")
        set(view, "showFirst", .bool(false))
        assertLayersFollowLayout(view, "header hidden")
        set(view, "reversed", .bool(true))
        assertLayersFollowLayout(view, "reversed")
        set(view, "showFirst", .bool(true))
        assertLayersFollowLayout(view, "header shown")
        _ = window
    }

    func testListRowsMoveWhenAnEarlierRowGrows() throws {
        let (view, window) = try render("""
        state open = -1
        ScrollView {
            List {
                for i in range(40) {
                    VStack(spacing: 0, alignment: .leading) {
                        Text("Row \\(i)").padding(8)
                        if open == i { Text("Details for row \\(i)").padding(8) }
                    }
                }
            }.background("#ffffff")
        }
        """)
        assertLayersFollowLayout(view, "initial")
        set(view, "open", .int(1))
        assertLayersFollowLayout(view, "open 1")
        set(view, "open", .int(-1))
        assertLayersFollowLayout(view, "closed")
        _ = window
    }

    func index(_ view: LoomView, _ id: String) throws -> Int {
        let l = try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer, id)
        return try XCTUnwrap(l.superlayer?.sublayers?.firstIndex { $0 === l }, id)
    }

    func testLayerInsertedByIfStaysBelowLaterSiblings() throws {
        let (view, window) = try render("""
        state on = false
        VStack(spacing: 8, alignment: .leading) {
            Text("toggle").padding(10).background("#dddddd").id("toggle")
            ZStack {
                if on { Rect().fillWidth().fillHeight().cornerRadius(20).background("#e0efff").id("bg") }
                Text("5").id("fg")
            }.frame(width: 52, height: 40)
            ZStack {
                if on { VStack { Rect().frame(width: 20, height: 20).background("#ff0000").id("nested") } }
                Rect().frame(width: 30, height: 30).background("#00ff00").id("cover")
            }.frame(width: 52, height: 40).background("#ffffff")
            Spacer()
        }.padding(10)
        """)
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "toggle"), try index(view, "bg"))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        set(view, "on", .bool(false))
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        _ = window
    }

    func testItemInsertedIntoAZStackForEachKeepsDocumentOrder() throws {
        let (view, window) = try render("""
        state items = ["a", "c"]
        ZStack {
            for x in items { Rect().frame(width: 40, height: 40).background("#ff000040").id(x) }
        }.frame(width: 100, height: 100).background("#ffffff")
        """)
        set(view, "items", .list([.string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "a"), try index(view, "b"))
        XCTAssertLessThan(try index(view, "b"), try index(view, "c"))
        set(view, "items", .list([.string("z"), .string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "z"), try index(view, "a"))
        _ = window
    }

    func testGradientOnTextDrawsTheTextAboveTheGradient() throws {
        let (view, window) = try render("""
        state fill = true
        VStack {
            Text("WWWW").font(size: 24, weight: .heavy).color("#ffffff").padding(8).gradient(colors: fill ? ["#ff0000", "#0000ff"] : []).id("t")
            Spacer()
        }
        """)
        let layer = try XCTUnwrap(view.element(id: "t")?.renderObject as? TextLayer)
        XCTAssertNotNil(layer.sublayers?.first { $0 is LoomGradientLayer })
        let glyphs = try XCTUnwrap(layer.glyphs)
        XCTAssertNotNil(glyphs.contents)
        XCTAssertGreaterThan(white(in: layer), 20, "the text shows over the gradient")
        set(view, "fill", .bool(false))
        XCTAssertNil(layer.glyphs)
        XCTAssertNil(layer.sublayers?.first { $0 is LoomGradientLayer })
        XCTAssertTrue(layer.hasGlyphs)
        set(view, "fill", .bool(true))
        XCTAssertGreaterThan(white(in: layer), 20)
        _ = window
    }

    func testPathMorphInsideAMaskKeepsTheContentTiming() throws {
        let (view, window) = try render("""
        state t = 0
        state ps = ["M0 0 L100 50 L200 0", "M0 50 L100 0 L200 50", "M0 20 L100 30 L200 10"]
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 50).fill("red").mask { Path(ps[t]).frame(width: 200, height: 50).fill(.text).animation(duration: 0.5, curve: "linear").id("area") }
            Path(ps[t]).frame(width: 200, height: 50).border("#007aff", 1).animation(duration: 0.5, curve: "linear").id("line")
        }.frame(width: 200, height: 50)
        """)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        func shape(_ id: String) throws -> CAShapeLayer {
            try XCTUnwrap((view.element(id: id)?.renderObject as? CALayer)?.sublayers?.compactMap { $0 as? CAShapeLayer }.first, id)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        for (step, wait) in [(1, 0.2), (2, 0.0)] {
            set(view, "t", .int(step))
            let area = try XCTUnwrap(try shape("area").animation(forKey: "path") as? CABasicAnimation)
            let line = try XCTUnwrap(try shape("line").animation(forKey: "path") as? CABasicAnimation)
            XCTAssertEqual(area.duration, line.duration)
            XCTAssertEqual(area.beginTime, line.beginTime)
            XCTAssertEqual(area.timingFunction, line.timingFunction)
            XCTAssertEqual(area.fromValue as! CGPath?, line.fromValue as! CGPath?, "step \(step): the mask starts where the line is")
            XCTAssertEqual(try shape("area").path, try shape("line").path)
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
    }

    func white(in layer: CALayer) -> Int {
        let p = [UInt8]((try? picture(of: layer, layer.bounds)) ?? Data())
        return stride(from: 0, to: p.count, by: 4).filter { i in (0 ..< 4).allSatisfy { p[i + $0] > 230 } }.count
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class FlightTests: LoomUITestCase {
    override func setUp() {
        LoomFlights.reduceMotion = { false }
    }

    override func tearDown() {
        for window in windows {
            for record in LoomFlights.pending where record.window === window { LoomFlights.drop(record, animated: false) }
            for landing in LoomFlights.landings where landing.record.window === window { LoomFlights.land(landing) }
        }
        super.tearDown()
        LoomStandardLibrary.reduceMotionOverride = nil
        LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion
    }

    private func view(_ source: String, frame: NSRect, in content: NSView) throws -> LoomView {
        let view = try loomView(source, width: frame.width, height: frame.height, encoded: true)
        view.frame = frame
        content.addSubview(view)
        view.updateNow()
        return view
    }

    private func makeWindow() -> NSView {
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 400))
        keepWindow(content)
        return content
    }

    private func landing(_ row: Element, in view: LoomView) -> LoomFlightLanding? {
        guard let page = view.rustPage, let id = page.lentIdentity(row) else { return nil }
        return LoomFlights.landings.first { $0.view === view && $0.identity == id && page.presents($0.host) }
    }

    private let composer = """
    ZStack(alignment: .topLeading) {
        Rect().fill(.accent).cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
    }.frame(width: 400, height: 60)
    """

    private let history = """
    state rows = [1]
    state got = []
    VStack(alignment: .leading, spacing: 10) {
        for k in rows key k {
            Rect().fill(.card).frame(width: 120 + k * 10, height: 30).margin(leading: 200)
                .flightTarget("send", hold: 0.2)
                .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                .id("row\\(k)")
        }
    }.frame(width: 400, height: 300, alignment: .topLeading)
    """

    private func landings(_ view: LoomView) -> [LoomRecord] {
        guard case let .list(items)? = view.runtime.value(of: "got") else { return [] }
        return items.compactMap { if case let .record(r) = $0 { return r } else { return nil } }
    }

    func testNewTargetInAnotherDocumentCatchesTheFlightWithSourceGeometry() throws {
        let content = makeWindow()
        let list = try view(history, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)

        XCTAssertTrue(input.launchFlight("send", anchors: ["text": CGPoint(x: 30, y: 35)]))
        XCTAssertTrue(LoomFlights.isPending("send", in: content.window))

        list.updateNow()
        XCTAssertTrue(landings(list).isEmpty, "a target present at launch is not a new arrival")

        list.runtime.set("rows", .list([.int(1), .int(2)]))
        list.updateNow()

        let got = landings(list)
        XCTAssertEqual(got.count, 1)
        let landing = try XCTUnwrap(got.first)
        XCTAssertEqual(landing["k"]?.asInt, 2)
        let row = try XCTUnwrap(list.element(id: "row2"))
        let rowFrame = list.layoutFrame(of: row)
        let sourceInList = list.convert(input.convert(CGRect(x: 20, y: 10, width: 200, height: 40), to: nil), from: nil)
        XCTAssertEqual(landing["x"]?.asDouble ?? .nan, Double(sourceInList.minX - rowFrame.minX), accuracy: 0.01)
        XCTAssertEqual(landing["y"]?.asDouble ?? .nan, Double(sourceInList.minY - rowFrame.minY), accuracy: 0.01)
        XCTAssertEqual(landing["w"]?.asDouble, 200)
        XCTAssertEqual(landing["h"]?.asDouble, 40)
        XCTAssertEqual(landing["r"]?.asDouble, 12)
        XCTAssertEqual(landing["tw"]?.asDouble, Double(rowFrame.width))
        XCTAssertEqual(landing["count"]?.asInt, 1)
        XCTAssertNotNil(landing["since"]?.asDouble)
        let ghost = try XCTUnwrap(landing["ghost"]?.asString)
        XCTAssertNotNil(LoomFlights.ghost(named: ghost))
        if case let .record(anchors)? = landing["anchors"], case let .record(text)? = anchors["text"] {
            XCTAssertEqual(text["x"]?.asDouble ?? .nan, Double(30 + input.frame.minX - list.frame.minX) - Double(rowFrame.minX), accuracy: 0.01)
        } else {
            XCTFail("anchors")
        }

        XCTAssertFalse(LoomFlights.isPending("send", in: content.window))
        XCTAssertTrue(LoomFlights.isLanding("send", in: content.window))
        XCTAssertNotNil(self.landing(row, in: list), "the target is lifted above the documents")
        let replacement = LoomFlightLaunch(id: "send", frame: input.frame, timeout: 0.05)
        let window = try XCTUnwrap(content.window)
        XCTAssertTrue(LoomFlights.launch(replacement, in: window, keepingLandings: true))
        XCTAssertTrue(LoomFlights.launch(replacement, in: window, keepingLandings: true))
        XCTAssertNotNil(LoomFlights.ghost(named: ghost), "replacing a pending send must preserve the first receiver's overlay")

        awaitMain(after: 0.4)
        XCTAssertFalse(LoomFlights.isActive("send", in: content.window))
        XCTAssertFalse(try XCTUnwrap(list.rustPage?.layers(id: "row2")).isEmpty, "the target goes back to its document")
        XCTAssertNil(LoomFlights.ghost(named: ghost))
    }

    func testAllNewTargetsOfOneUpdateShareTheFlight() throws {
        let content = makeWindow()
        let list = try view(history, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        list.runtime.set("rows", .list([.int(1), .int(2), .int(3)]))
        list.updateNow()
        let got = landings(list)
        XCTAssertEqual(got.map { $0["k"]?.asInt }, [2, 3])
        XCTAssertEqual(got.map { $0["count"]?.asInt }, [2, 2])
        XCTAssertEqual(got.map { $0["index"]?.asInt }, [0, 1])
        let first = try XCTUnwrap(got.first)
        if case let .record(union)? = first["union"] {
            XCTAssertEqual(union["h"]?.asDouble, 70)
            XCTAssertEqual(union["y"]?.asDouble, 0)
        } else {
            XCTFail("union")
        }
    }

    func testUncaughtFlightDropsAfterTheTimeout() throws {
        let content = makeWindow()
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send", parks: true, timeout: 0.1))
        XCTAssertEqual(LoomFlights.overlays[ObjectIdentifier(content.window!)]?.layer?.sublayers?.count, 1, "the snapshot waits at the source")
        awaitMain(after: 0.2)
        XCTAssertFalse(LoomFlights.isPending("send", in: content.window))
    }

    func testRowArrivingAfterTheDeadlineCannotCatchBeforeTheTimeoutCallback() throws {
        let content = makeWindow(), list = try view(history, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send", timeout: 0.05))
        Thread.sleep(forTimeInterval: 0.08)
        list.set("rows", [1, 2])
        list.updateNow()
        XCTAssertTrue(landings(list).isEmpty)
        XCTAssertFalse(LoomFlights.isActive("send", in: content.window))
    }

    func testCancelAndReduceMotion() throws {
        let content = makeWindow()
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        LoomFlights.cancel("send", in: content.window, animated: false)
        XCTAssertFalse(LoomFlights.isActive("send", in: content.window))
        LoomFlights.reduceMotion = { true }
        XCTAssertFalse(input.launchFlight("send"))
        XCTAssertFalse(input.launchFlight("missing"))
        LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertFalse(input.launchFlight("send"))
        LoomStandardLibrary.reduceMotionOverride = false
        XCTAssertTrue(input.launchFlight("send"))
    }

    func testGhostImageNameDrawsTheSnapshot() throws {
        let content = makeWindow()
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        let name = try XCTUnwrap(LoomFlights.pending.first?.ghost)
        let ghost = try view("""
        Image("\(name)").contentMode("stretch").frame(width: 100, height: 20).id("ghost")
        """, frame: NSRect(x: 0, y: 200, width: 100, height: 20), in: content)
        let layer = try XCTUnwrap(ghost.rustPage?.layers(id: "ghost").first)
        XCTAssertNotNil(layer.contents)
    }

    func testOnFlightOfAnAncestorRunsForATargetInside() throws {
        let content = makeWindow()
        let list = try view("""
        state rows = [1]
        state got = []
        VStack(alignment: .leading) {
            for k in rows key k {
                HStack {
                    Rect().frame(width: 20, height: 20).flightTarget("send").id("button\\(k)")
                    Text("row")
                }.onFlight { got = got + [mergeRecord(landing, ["k": k])] }
            }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        list.runtime.set("rows", .list([.int(1), .int(2)]))
        list.updateNow()
        XCTAssertEqual(landings(list).map { $0["k"]?.asInt }, [2])
        XCTAssertEqual(landings(list).first?["tw"]?.asDouble, 20)
        let button = try XCTUnwrap(list.element(id: "button2"))
        XCTAssertNotNil(landing(button, in: list))
    }

    private let plainRows = """
    state canLand = true
    state rows = [1]
    state got = []
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 0) {
            for k in rows key k {
                ZStack(alignment: .topLeading) {
                    ZStack(alignment: .topLeading) { Text("row \\(k)") }.frame(width: 120, height: 30).id("inner\\(k)")
                }.frame(height: 30).fillWidth()
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                    .flightTarget(k == 2 ? (canLand ? "send" : "later") : "", hold: 0.2)
                    .id("row\\(k)")
            }
        }
    }.fillWidth().fillHeight()
    """

    func testARowThatDrawsNothingItselfCatchesTheFlight() throws {
        let content = makeWindow()
        let list = try view(plainRows, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send", parks: true))
        list.runtime.set("rows", .list([.int(1), .int(2)]))
        list.updateNow()
        XCTAssertEqual(landings(list).map { $0["k"]?.asInt }, [2])
        XCTAssertFalse(LoomFlights.isPending("send", in: content.window), "the parked snapshot goes when the row takes over")
        let row = try XCTUnwrap(list.element(id: "row2"))
        XCTAssertNotNil(self.landing(row, in: list))
    }

    func testALiftedRowDropsItsEntranceAndIsNotClipped() throws {
        let content = makeWindow()
        let list = try view(plainRows, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        list.runtime.set("canLand", .bool(false))
        list.runtime.set("rows", .list([.int(1), .int(2)]))
        list.updateNow()
        let row = try XCTUnwrap(list.element(id: "row2"))
        let layer = try XCTUnwrap(list.rustPage?.layers(id: "row2").first)
        for key in [LoomRowMotion.fadeKey, LoomRowMotion.enterKey, LoomRowMotion.positionKey, LoomRowMotion.boundsKey] {
            let animation = CABasicAnimation(keyPath: "opacity")
            animation.duration = 10
            layer.add(animation, forKey: key)
        }
        XCTAssertTrue(input.launchFlight("send"))
        list.runtime.set("canLand", .bool(true))
        list.updateNow()
        let landing = try XCTUnwrap(self.landing(row, in: list))
        XCTAssertEqual(layer.animationKeys() ?? [], [], "the flight replaces the row's own entrance")
        XCTAssertEqual(landing.host.layer?.masksToBounds, false, "the row shows whole while it is away from its place")
    }

    func testARowScrolledIntoViewCatchesTheFlightWithItsWholeSnapshot() throws {
        let content = makeWindow()
        let source = FakeImageSource()
        let list = try view("""
        state rows = [1]
        ScrollView {
            List(spacing: 0) {
                for k in rows key k {
                    ZStack(alignment: .topLeading) {
                        Image("peer:\\(k)").frame(width: 120, height: 80).offset(x: 200, y: 10).id("photo\\(k)")
                    }.frame(height: k == 5 ? 200 : 72).fillWidth()
                        .flightTarget(k == 5 ? "send" : "", hold: 0.2, content: [200, 10, 120, 80], standIn: true)
                }
            }
        }.fillWidth().fillHeight()
        """, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        list.images = source
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        list.runtime.set("rows", .list((1 ... 5).map { .int($0) }))
        list.updateNow()
        XCTAssertTrue(LoomFlights.isPending("send", in: content.window), "a row that is not whole in the viewport waits")
        let scrolled = try XCTUnwrap(list.firstScroll())
        list.scroll(scrolled, toOffset: scrolled.maxScrollOffset, animated: false)
        XCTAssertTrue(LoomFlights.isLanding("send", in: content.window))
        let image = try XCTUnwrap(list.rustPage?.layers(id: "photo5").first)
        let poster = try XCTUnwrap(image.sublayers?.first { $0.name == ImageLayer.placeholderName })
        XCTAssertEqual(poster.contentsRect, CGRect(x: 0, y: 0, width: 1, height: 1))
    }

    func testOnlyANamedTargetAsksForALayer() {
        var style = Style()
        style.flightTarget = .record(LoomRecord(["id": .string(""), "hold": .double(0.5)]))
        XCTAssertNil(style.flightTargetId)
        XCTAssertFalse(style.needsLayer, "rows outside a flight stay without a layer of their own")
        style.flightTarget = .record(LoomRecord(["id": .string("send")]))
        XCTAssertEqual(style.flightTargetId, "send")
        XCTAssertTrue(style.needsLayer)
    }

    func testCompilerAcceptsTheModifiers() throws {
        XCTAssertNoThrow(try LoomCompiler.compile("""
        state seen = nil
        Rect().flightTarget("a").onFlight { seen = landing.x }
        """))
        XCTAssertThrowsError(try LoomCompiler.compile("""
        Rect().flightTarget(id: "a", speed: 2)
        """))
    }

    func testContentRectNarrowsTheLandingAndTheUnion() throws {
        let content = makeWindow()
        let list = try view("""
        state rows = [1]
        state got = []
        VStack(alignment: .leading, spacing: 10) {
            for k in rows key k {
                Rect().fill(.card).frame(width: 300, height: 40)
                    .flightTarget("send", hold: 0.2, content: [100, 4, 120, 30], standIn: false)
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
            }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """, frame: NSRect(x: 0, y: 100, width: 400, height: 300), in: content)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60), in: content)
        XCTAssertTrue(input.launchFlight("send"))
        list.runtime.set("rows", .list([.int(1), .int(2), .int(3)]))
        list.updateNow()
        let got = landings(list)
        XCTAssertEqual(got.map { $0["k"]?.asInt }, [2, 3])
        guard case let .record(own)? = got.first?["content"], case let .record(union)? = got.first?["union"] else { return XCTFail("content") }
        XCTAssertEqual(own["x"]?.asDouble, 100)
        XCTAssertEqual(own["w"]?.asDouble, 120)
        XCTAssertEqual(union["y"]?.asDouble, 4)
        XCTAssertEqual(union["h"]?.asDouble, 80)
    }

    func testShrinkDropMatchesTheOldSpring() throws {
        let drop = LoomFlightDrop.shrink(to: 0.1, duration: 0.3, fadeDuration: 0.18)
        let animations = LoomFlights.dropAnimations(drop)
        XCTAssertEqual(animations.count, 2)
        let fade = try XCTUnwrap(animations.first as? CASpringAnimation)
        XCTAssertEqual(fade.keyPath, "opacity")
        XCTAssertEqual(fade.stiffness, 1000)
        XCTAssertEqual(Double(fade.speed), 0.5 / 0.18, accuracy: 1e-4)
        let scale = try XCTUnwrap(animations.last as? CASpringAnimation)
        XCTAssertEqual(scale.toValue as? CGFloat, 0.1)
        XCTAssertEqual(Double(scale.speed), 0.5 / 0.3, accuracy: 1e-4)
        XCTAssertEqual(LoomFlights.dropAnimations(.fade).count, 1)
    }

    func testEaseSamplesCoreAnimationCurves() {
        XCTAssertEqual(LoomTimingCurve(.named("linear")).value(at: 0.3), 0.3, accuracy: 1e-6)
        XCTAssertEqual(LoomTimingCurve(.named("easeInOut")).value(at: 0.5), 0.5, accuracy: 1e-6)
        XCTAssertEqual(LoomTimingCurve(.named("easeInOut")).value(at: 0.25), 0.129, accuracy: 0.002)
        XCTAssertEqual(LoomTimingCurve(.bezier(0.23, 1, 0.32, 1)).value(at: 1), 1)
    }

}

import Foundation
import LoomCompiler
@testable import LoomCore
#if LOOM_PORTABLE
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
#else
@testable import LoomUI
#endif
import XCTest

final class FlightRegistryTests: XCTestCase {
    private final class Window: LoomHostWindow {
        let frame = CGRect.zero
        let windowNumber = 1
        let backingScaleFactor: CGFloat = 1
        let isKeyWindow = false
        let focusTarget: LoomFocusTarget? = nil
        func convertPoint(toScreen point: CGPoint) -> CGPoint { point }
        func convertPoint(fromScreen point: CGPoint) -> CGPoint { point }
        func makeKeyAndOrderFront(_ sender: Any?) {}
    }

    private final class Landing: LoomFlightLandingEntry {
        let record: LoomFlightRecord
        init(_ record: LoomFlightRecord) { self.record = record }
    }

    private let window = Window()

    private func launch(_ id: String = "send", conceals: PlainHostLayer? = nil) -> LoomFlightLaunch {
        LoomFlightLaunch(id: id, frame: CGRect(x: 0, y: 0, width: 10, height: 10), conceals: conceals)
    }

    private func page(_ layout: String) throws -> (LoomTestPage, LoomRustSession) {
        let document = try LoomCompiler.compile("state got = []\n" + layout)
        let host = try XCTUnwrap(LoomHeadlessPage.start(document: document, trust: .app))
        let page = try XCTUnwrap(host.pageSession)
        XCTAssertTrue(page.render([200, 300, 7, 1, 1, 0, 1, 0], []))
        return (host, page)
    }

    private func arrival(_ record: LoomFlightRecord, shifted: Bool = false) throws -> LoomRecord {
        let (host, page) = try page("""
        ZStack(alignment: .topLeading) { Rect().frame(width: 5, height: 5).flightTarget("send").onFlight { got = landing } }.fillWidth().fillHeight()
        """)
        let shift: CGFloat = shifted ? 10 : 0
        _ = record.deliver(to: page, since: 7, visible: CGRect(x: 0, y: 0, width: 200, height: 300),
                           rect: { $0.offsetBy(dx: shift, dy: 2 * shift) }, point: { CGPoint(x: $0.x + shift, y: $0.y + 2 * shift) })
        return try LoomRecordFields(host.value(of: "got")).record
    }

    func testAFlightIsPendingThenLandingInItsOwnWindow() {
        var registry = LoomFlightRegistry<Landing>()
        let other = Window()
        let record = registry.launch(launch(), in: window, known: [])
        XCTAssertTrue(registry.isPending("send", in: window))
        XCTAssertFalse(registry.isPending("send", in: other) || registry.isPending("other", in: window) || registry.isLanding("send", in: window))
        XCTAssertFalse(registry.usesOverlay(of: window))
        record.parked = PlainHostLayer()
        XCTAssertTrue(registry.usesOverlay(of: window))
        XCTAssertFalse(registry.usesOverlay(of: other))
        registry.take(record)
        XCTAssertTrue(registry.isEmpty)
        let landing = Landing(record)
        registry.add(landing)
        XCTAssertTrue(registry.isLanding("send", in: window) && registry.usesOverlay(of: window))
        XCTAssertFalse(registry.isPending("send", in: window) || registry.isLanding("send", in: other))
        XCTAssertTrue(registry.finish(landing))
        XCTAssertFalse(registry.finish(landing))
        XCTAssertTrue(registry.isEmpty)
        XCTAssertNotEqual(registry.launch(launch(), in: window, known: []).ghost, record.ghost)
    }

    func testAConcealedSourceShowsAfterItsLastFlight() {
        var registry = LoomFlightRegistry<Landing>()
        let source = PlainHostLayer()
        let first = registry.launch(launch(conceals: source), in: window, known: [])
        let second = registry.launch(launch("copy", conceals: source), in: window, known: [])
        let plain = registry.launch(launch("plain"), in: window, known: [])
        registry.take(plain)
        XCTAssertNil(registry.revealed(by: plain))
        registry.take(second)
        XCTAssertNil(registry.revealed(by: second))
        registry.take(first)
        let landings = [Landing(first), Landing(first)]
        landings.forEach { registry.add($0) }
        XCTAssertTrue(registry.finish(landings[0]))
        XCTAssertNil(registry.revealed(by: first))
        XCTAssertTrue(registry.finish(landings[1]))
        XCTAssertTrue(registry.revealed(by: first) === source)
    }

    func testAGhostNameFindsTheSnapshotOfARunningFlight() throws {
        var registry = LoomFlightRegistry<Landing>()
        var launch = launch()
        #if canImport(CoreGraphics)
        launch.snapshot = CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
        #else
        launch.snapshot = LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 0, 0])
        #endif
        let snapshot = try XCTUnwrap(launch.snapshot)
        let record = registry.launch(launch, in: window, known: [], at: 7)
        XCTAssertTrue(registry.snapshot(named: record.ghost) === snapshot)
        XCTAssertNil(registry.snapshot(named: "loom.flight:99") ?? registry.snapshot(named: "loom.flight:") ?? registry.snapshot(named: String(record.serial)))
        registry.take(record)
        XCTAssertNil(registry.snapshot(named: record.ghost))
        registry.add(Landing(record))
        XCTAssertTrue(registry.snapshot(named: record.ghost) === snapshot)
    }

    func testAPictureOfTheHostCountsAsASnapshot() throws {
        final class Picture {}
        var registry = LoomFlightRegistry<Landing>()
        let picture = Picture(), record = registry.launch(launch(), picture: picture, in: window, known: [], at: 7)
        XCTAssertTrue(record.hasSnapshot)
        XCTAssertTrue(registry.record(named: record.ghost)?.picture === picture)
        XCTAssertNil(registry.snapshot(named: record.ghost))
        XCTAssertEqual(try arrival(record)["ghost"], .string(record.ghost))
        XCTAssertFalse(registry.launch(launch(), in: window, known: []).hasSnapshot)
    }

    func testALaunchNeedsASizeAndWaitsAtLeastAMoment() {
        var launch = launch()
        XCTAssertTrue(launch.isVisible)
        XCTAssertEqual(launch.wait, 1)
        launch.timeout = 0
        launch.frame.size.height = 0
        XCTAssertFalse(launch.isVisible)
        XCTAssertEqual(launch.wait, 0.05)
    }

    func testAnArrivalMovesTheLaunchIntoTheDocument() throws {
        var registry = LoomFlightRegistry<Landing>()
        var launch = launch()
        launch.anchors = ["text": CGPoint(x: 1, y: 2)]
        launch.timeout = 2
        let plain = registry.launch(launch, in: window, known: [], at: 7)
        let first = try arrival(plain, shifted: true)
        let frame: Value = .record(["x": .double(10), "y": .double(20), "w": .double(10), "h": .double(10)])
        XCTAssertEqual(["x", "y", "w", "h"].map { first[$0]?.asDouble }, [10, 20, 10, 10])
        XCTAssertEqual(first["snapshot"], frame)
        let anchor = try LoomRecordFields(LoomRecordFields(first["anchors"])["text"])
        XCTAssertEqual([anchor["x"]?.asDouble, anchor["y"]?.asDouble], [11, 22])
        XCTAssertEqual(plain.standInEnd(since: 7, hold: 0.5), 9.5)
        launch.snapshotFrame = CGRect(x: -1, y: -1, width: 12, height: 12)
        let snapshot = try LoomRecordFields(arrival(registry.launch(launch, in: window, known: [], at: 7), shifted: true)["snapshot"])
        XCTAssertEqual(["x", "y", "w", "h"].map { snapshot[$0]?.asDouble }, [9, 19, 12, 12])
    }

    func testTheFrameInTheDocumentCountsScrollingAndSkipsTransparentParents() throws {
        let document = try LoomCompiler.compile("""
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 50, height: 90) if true { Rect().frame(width: 50, height: 90).offset(x: 9).id("a") } } }.frame(width: 50, height: 60).margin(leading: 5, top: 7).id("scroll")
        """)
        let host = try XCTUnwrap(LoomHeadlessPage.open(document: document, lazy: false, trust: .app)), page = try XCTUnwrap(host.pageSession)
        XCTAssertTrue(page.render([100, 100, 7, 1, 1, 0, 1, 0], []))
        XCTAssertTrue(page.adoptFrames(host))
        let root = try XCTUnwrap(host.root)
        let a = try XCTUnwrap(root.descendant(id: "a")), scroll = try XCTUnwrap(root.style.id == "scroll" ? root : root.descendant(id: "scroll"))
        let top = a.layoutFrameInRoot
        scroll.scrollOffset.y = 30
        XCTAssertEqual(a.layoutFrameInRoot, top.offsetBy(dx: 0, dy: -30))
        XCTAssertEqual(top, CGRect(x: scroll.frame.minX, y: scroll.frame.minY + 90, width: 50, height: 90))
    }

    func testTargetOptionsAreClampedAndChecked() {
        func target(_ fields: [String: Value]) -> LoomFlightTarget { LoomFlightTarget(.record(LoomRecord(fields))) }
        XCTAssertEqual([LoomFlightTarget(.string("send")), target([:]), target(["hold": .double(.nan)])].map(\.hold), [0.5, 0.5, 0.5])
        XCTAssertEqual([target(["hold": .double(-1)]), target(["hold": .int(2)]), target(["hold": .double(9)])].map(\.hold), [0, 2, 5])
        XCTAssertFalse(LoomFlightTarget(.string("send")).standsIn || target(["standIn": .bool(false)]).standsIn)
        XCTAssertTrue(target(["standIn": .bool(true)]).standsIn)
        let frame = CGRect(x: 10, y: 20, width: 100, height: 50)
        XCTAssertEqual(target(["content": [5, -4, 30, 20]]).content(in: frame), CGRect(x: 15, y: 16, width: 30, height: 20))
        for sides: Value in [[5, 4, 30], [5, 4, 0, 20], [5, 4, 30, -1], [5, "a", 30, 20], .list([5, .double(.infinity), 30, 20]), "all"] {
            XCTAssertEqual(target(["content": sides]).content(in: frame), frame)
        }
    }

    func testADropFadesAndScalesOnlyWhenAsked() {
        XCTAssertEqual(LoomFlightDrop.fade.tracks, [.init(keyPath: "opacity", to: 0, curve: LoomCurve(kind: .timing("easeInOut"), duration: 0.15, delay: 0))])
        let shrink = LoomFlightDrop.shrink(to: 0.1, duration: 0.3, fadeDuration: 0.18), spring = LoomCurve.Kind.spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5)
        XCTAssertEqual(shrink.tracks, [.init(keyPath: "opacity", to: 0, curve: LoomCurve(kind: spring, duration: 0.18, delay: 0)),
                                       .init(keyPath: "transform.scale", to: 0.1, curve: LoomCurve(kind: spring, duration: 0.3, delay: 0))])
        XCTAssertEqual(shrink.span, 0.3)
        XCTAssertEqual(LoomFlightDrop(fadeDuration: 0.4).span, 0.4, "the snapshot stays until its fade is over")
        XCTAssertEqual(LoomFlightDrop.fade.look(at: 0.075).opacity, 0.5, accuracy: 1e-3)
        XCTAssertEqual(LoomFlightDrop.fade.look(at: 0.075).scale, 1)
        XCTAssertEqual(LoomFlightDrop.fade.look(at: 1).opacity, 0)
        XCTAssertEqual(shrink.look(at: 0).scale, 1)
        XCTAssertGreaterThan(shrink.look(at: 0.1).scale, shrink.look(at: 0.2).scale)
        XCTAssertEqual(shrink.look(at: 1).scale, 0.1, accuracy: 0.01)
        XCTAssertEqual(LoomFlightDrop(duration: 0, fadeDuration: -1).tracks.map(\.curve.duration), [0.01])
    }

    func testTheSourceIsTheRootOrTheFirstRenderedMatch() throws {
        let (host, page) = try page("""
        VStack {
            Rect().frame(width: 10, height: 10).flightSource("send").hidden(true)
            Rect().frame(width: 10, height: 10).flightSource("send").id("first")
            Rect().frame(width: 10, height: 10).flightSource("send").id("second")
        }.flightSource("page")
        """)
        XCTAssertNotNil(page.handle)
        XCTAssertTrue(page.flightPart("flightSource", "page", in: host.root)?.0 === host.root)
        XCTAssertEqual(page.flightPart("flightSource", "send", in: host.root)?.0.style.id, "first")
        XCTAssertNil(page.flightPart("flightSource", "none", in: host.root))
    }

    func testOnlyNewWholeTargetsCatchAFlight() throws {
        let (host, page) = try page("""
        state fresh = false
        state top = 81
        state height = 20
        state removed = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 50, height: 20).flightTarget("send").id("old")
            if fresh {
                Rect().frame(width: 50, height: 20).flightTarget("send").onFlight { got.append("a") }
                if !removed { Rect().frame(width: 50, height: height).margin(top: top).flightTarget("send").onFlight { got.append("b") } }
                Rect().frame(width: 50, height: 20).hidden(true).flightTarget("send").onFlight { got.append("hidden") }
            }
            Rect().frame(width: 50, height: 20).flightTarget("other").onFlight { got.append("other") }
        }.fillWidth().fillHeight()
        """)
        var registry = LoomFlightRegistry<Landing>()
        let record = registry.launch(launch(), in: window, known: [], at: 7)
        let visible = CGRect(x: 0, y: 0, width: 50, height: 100)
        guard case let .landed(silent)? = record.deliver(to: page, since: 7, visible: visible, rect: { $0 }, point: { $0 }) else { return XCTFail("no receipt for target without handler") }
        XCTAssertEqual(silent.count, 1)
        XCTAssertEqual(host.value(of: "got")?.asList, [])
        record.rememberTargets(in: page)
        host.set("fresh", .bool(true))
        func caught() -> [Value]? {
            host.set("got", [])
            XCTAssertTrue(page.render([200, 300, 7, 1, 1, 0, 1, 0], []))
            _ = record.deliver(to: page, since: 7, visible: visible, rect: { $0 }, point: { $0 })
            return host.value(of: "got")?.asList
        }
        XCTAssertEqual(caught(), ["a", "b"])
        var known = try XCTUnwrap(page.handle?.observe([.string("flightKnown"), "send"]))
        XCTAssertNotNil(known.slice(4 * 8))
        XCTAssertTrue(known.isAtEnd)
        host.set("top", 82)
        XCTAssertEqual(caught(), [])
        host.set("top", 30)
        host.set("height", 0)
        XCTAssertEqual(caught(), [])
        host.set("removed", .bool(true))
        XCTAssertEqual(caught(), ["a"])
    }

    func testALandingDescribesTheFlightFromItsTarget() throws {
        var registry = LoomFlightRegistry<Landing>()
        var launch = launch()
        launch.cornerRadius = 6
        launch.frame = CGRect(x: 10, y: 200, width: 60, height: 20)
        launch.snapshotFrame = CGRect(x: 8, y: 198, width: 64, height: 24)
        launch.anchors = ["text": CGPoint(x: 20, y: 205)]
        let (receiver, page) = try page("""
        ZStack(alignment: .topLeading) {
            ZStack { Rect().frame(width: 40, height: 30).flightTarget("send", content: [4, 5, 20, 10]) }.frame(width: 40, height: 30).margin(leading: 100, top: 50).onFlight { got.append(landing) }
            Rect().frame(width: 40, height: 30).margin(leading: 100, top: 90).flightTarget("send").onFlight { got.append(landing) }
        }.fillWidth().fillHeight()
        """)
        _ = registry.launch(launch, in: window, known: [], at: 7).deliver(to: page, since: 7, visible: CGRect(x: 0, y: 0, width: 200, height: 300), rect: { $0 }, point: { $0 })
        let arrivals = try XCTUnwrap(receiver.value(of: "got")?.asList)
        XCTAssertEqual(arrivals.count, 2)
        let union = CGRect(x: 100, y: 55, width: 40, height: 65)
        func box(_ x: Double, _ y: Double, _ w: Double, _ h: Double) -> Value {
            .record(LoomRecord(["x": .double(x), "y": .double(y), "w": .double(w), "h": .double(h)]))
        }
        let landing = try LoomRecordFields(arrivals.last).record
        XCTAssertEqual(["x", "y", "w", "h", "since", "r", "tw", "th"].map { landing[$0]?.asDouble }, [-90, 110, 60, 20, 7, 6, 40, 30])
        XCTAssertEqual(landing["anchors"], .record(LoomRecord(["text": .record(LoomRecord(["x": .double(-80), "y": .double(115)]))])))
        XCTAssertEqual(landing["ghost"], .null)
        XCTAssertEqual(landing["snapshot"], box(-92, 108, 64, 24))
        XCTAssertEqual(landing["content"], box(0, 0, 40, 30))
        XCTAssertEqual(landing["union"], box(0, -35, 40, 65))
        XCTAssertEqual(landing["count"], .int(2))
        XCTAssertEqual(landing["index"], .int(1))
        XCTAssertEqual(landing["id"], .string("send"))
        XCTAssertEqual(try LoomRecordFields(arrivals.first)["content"], box(4, 5, 20, 10))
        XCTAssertEqual(LoomFlightTarget.crop(CGRect(x: 90, y: 55, width: 30, height: 13), in: union), CGRect(x: 0, y: 0, width: 0.5, height: 0.2))
        XCTAssertNil(LoomFlightTarget.crop(CGRect(x: 0, y: 55, width: 100, height: 13), in: union))
        XCTAssertNil(LoomFlightTarget.crop(CGRect(x: 0, y: 0, width: 1, height: 1), in: .null))
    }

    func testAConcealedElementShowsAfterItsLastFlightAndTargetsMergeUniquely() throws {
        let (host, _) = try page("""
        VStack {
            Rect().flightSource("send").id("source")
            Rect().flightTarget("send").id("first")
            Rect().flightTarget("send").id("second")
        }
        """)
        let root = try XCTUnwrap(host.root)
        let source = try XCTUnwrap(root.descendant(id: "source"))
        let first = try XCTUnwrap(root.descendant(id: "first")), second = try XCTUnwrap(root.descendant(id: "second"))
        var registry = LoomFlightRegistry<Landing>()
        let a = registry.launch(launch("a"), in: window, known: [], concealedElement: source)
        let b = registry.launch(launch("b"), in: window, known: [], concealedElement: source)
        XCTAssertTrue(registry.holdsConcealed(source))
        registry.take(a)
        XCTAssertTrue(registry.holdsConcealed(source))
        XCTAssertNil(registry.revealedElement(by: a))
        registry.take(b)
        let landing = Landing(b)
        registry.add(landing)
        XCTAssertTrue(registry.holdsConcealed(source))
        XCTAssertNil(registry.revealedElement(by: b))
        XCTAssertTrue(registry.finish(landing))
        XCTAssertFalse(registry.holdsConcealed(source))
        XCTAssertTrue(registry.revealedElement(by: b) === source)
        let merged = LoomFlightWeakElement.merged([
            [LoomFlightWeakElement(element: first), LoomFlightWeakElement(element: second)],
            [LoomFlightWeakElement(element: first), LoomFlightWeakElement(element: nil)]
        ])
        XCTAssertEqual(merged.count, 2)
        XCTAssertTrue(merged[0].element === first && merged[1].element === second)
    }

    func testPrepareValidatesSourceVisibilityAndFrame() throws {
        let (host, page) = try page("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 20, height: 10).hidden(true).flightSource("send")
            Rect().frame(width: 20, height: 10).margin(leading: 4, top: 6).flightSource("send").id("shown")
            Rect().frame(width: 0, height: 10).flightSource("empty")
            Rect().frame(width: 20, height: 10).flightTarget("receive").onFlight { got.append("row") }
            Rect().frame(width: 20, height: 10).flightTarget("receive")
        }.fillWidth().fillHeight()
        """)
        let prepared = try XCTUnwrap(page.flightPart("flightSource", "send", in: host.root))
        XCTAssertEqual(prepared.0.style.id, "shown")
        XCTAssertEqual(prepared.1, CGRect(x: 4, y: 6, width: 20, height: 10))
        XCTAssertNil(page.flightPart("flightSource", "empty", in: host.root))
        XCTAssertNil(page.flightPart("flightSource", "missing", in: host.root))
        var registry = LoomFlightRegistry<Landing>()
        let record = registry.launch(launch("receive"), in: window, known: [], at: 7)
        guard case let .landed(holds)? = record.deliver(to: page, since: 7, visible: CGRect(x: 0, y: 0, width: 200, height: 300), rect: { $0 }, point: { $0 }) else { return XCTFail("the two targets must land") }
        XCTAssertEqual(holds.count, 2)
        XCTAssertEqual(host.value(of: "got")?.asList, ["row"])
    }

    #if LOOM_PORTABLE
    private final class Host: LoomFlightHost {
        var launched: [(launch: LoomFlightLaunch, known: [LoomFlightWeakElement], conceals: Element?)] = []
        var cancelled: [(id: String, animated: Bool)] = []
        var pending: Set<String> = []
        var landing: Set<String> = []

        func launch(_ launch: LoomFlightLaunch) -> Bool {
            self.launch(launch, known: [], concealsElement: nil)
        }

        func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
            launched.append((launch, known, concealsElement))
            pending.insert(launch.id)
            return true
        }

        func cancel(_ id: String, animated: Bool) {
            cancelled.append((id, animated))
            pending.remove(id)
            landing.remove(id)
        }

        func isPending(_ id: String) -> Bool { pending.contains(id) }
        func isLanding(_ id: String) -> Bool { landing.contains(id) }
    }

    func testPortableLoomViewLaunchesFlightWithKnownTargetsReduceMotionAndNotifications() throws {
        let previousHost = LoomFlights.host
        let previousReduceMotion = LoomFlights.reduceMotion
        let previousOverride = LoomStandardLibrary.reduceMotionOverride
        defer {
            LoomFlights.host = previousHost
            LoomFlights.reduceMotion = previousReduceMotion
            LoomStandardLibrary.reduceMotionOverride = previousOverride
        }
        LoomStandardLibrary.reduceMotionOverride = false
        LoomFlights.reduceMotion = { false }
        let host = Host()
        LoomFlights.host = { _ in host }
        XCTAssertEqual(LoomFlights.ghostPrefix, LoomFlightRecord.ghostPrefix)
        let viewWindow = LoomViewWindow(size: CGSize(width: 400, height: 400))
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let input = LoomView(document: try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            Rect().cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
        }.frame(width: 400, height: 60)
        """), context: context, frame: CGRect(x: 10, y: 15, width: 400, height: 60), trust: .app)
        let list = LoomView(document: try LoomCompiler.compile("""
        VStack { Rect().frame(width: 100, height: 30).flightTarget("send").id("existing") }.frame(width: 400, height: 200)
        """), context: context, frame: CGRect(x: 0, y: 100, width: 400, height: 200), trust: .app, layoutDirection: .leftToRight)
        viewWindow.root.addSubview(input)
        viewWindow.root.addSubview(list)
        XCTAssertTrue(LoomView.flightViews(in: viewWindow).contains { $0 === list })
        input.updateNow()
        list.updateNow()
        let source = try XCTUnwrap(input.element(id: "field"))
        let existing = try XCTUnwrap(list.element(id: "existing"))
        XCTAssertTrue(input.launchFlight("send", anchors: ["text": CGPoint(x: 5, y: 6)], conceals: true))
        let recorded = try XCTUnwrap(host.launched.last)
        XCTAssertEqual(recorded.launch.frame, CGRect(x: 30, y: 25, width: 200, height: 40))
        XCTAssertEqual(recorded.launch.cornerRadius, 12)
        XCTAssertEqual(recorded.launch.anchors, ["text": CGPoint(x: 15, y: 21)])
        XCTAssertTrue(recorded.conceals === source)
        XCTAssertEqual(recorded.known.count, 1)
        XCTAssertTrue(recorded.known.first?.element === existing)
        XCTAssertTrue(LoomFlights.isActive("send", in: viewWindow))
        LoomFlights.reduceMotion = { true }
        XCTAssertFalse(input.launchFlight("send"))
        XCTAssertFalse(LoomFlights.isActive("send", in: viewWindow))
        final class Counter: @unchecked Sendable { var value = 0 }
        let notified = Counter()
        let token = NotificationCenter.default.addObserver(forName: LoomFlights.didChangeNotification, object: nil, queue: nil) { _ in notified.value += 1 }
        defer { NotificationCenter.default.removeObserver(token) }
        LoomFlights.notifyChanged()
        XCTAssertEqual(notified.value, 1)
    }

    func testParabolaOverlayAcceptsHostWindowAndReportsCancellation() {
        let window: LoomHostWindow = LoomViewWindow(size: CGSize(width: 200, height: 200))
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        var ended: [Bool] = []
        let overlay = LoomParabola.animate(layer, fromPoint: CGPoint(x: 20, y: 100), toPoint: CGPoint(x: 120, y: 100), in: window, completion: { ended.append($0) }, duration: 1)
        XCTAssertNotNil(overlay.superview)
        layer.removeAllAnimations()
        XCTAssertEqual(ended, [false])
        XCTAssertNil(overlay.superview)
    }
    #endif
}

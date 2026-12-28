@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
@testable import LoomNavigation
import XCTest
@testable import Loom2D

final class FlightTests: XCTestCase {
    private static let size = CGSize(width: 400, height: 400)
    private var reduceMotion: Bool?
    private var origin = 0.0

    override func setUp() {
        reduceMotion = LoomStandardLibrary.reduceMotionOverride
        origin = HeldClock.start
        LoomStandardLibrary.reduceMotionOverride = false
    }

    override func tearDown() {
        LoomStandardLibrary.reduceMotionOverride = reduceMotion
        closeWindow()
        HeldClock.letGo()
    }

    private func closeWindow() { Desktop.endDocuments(); origin = HeldClock.start }

    private final class Scene {
        let window: Screen
        let documents: [String: Screen]
        var size = FlightTests.size
        var scale = 1.0

        init(_ layout: String, _ documents: [String: String], rightToLeft: Bool = false) throws {
            window = try FlightTests.document(layout, rightToLeft: rightToLeft)
            self.documents = try documents.mapValues { try FlightTests.document($0, rightToLeft: rightToLeft) }
            for host in [window] + self.documents.values { host.embedded = { [pages = self.documents] in pages[$0] } }
            Desktop.screen = nil
            Desktop.screen = window
        }

        subscript(_ name: String) -> Screen { documents[name]! }

        func frame(_ time: Double) {
            if capture != nil || window.drawsRustPage { return window.frame(size, scale: scale, time: time) }
            XCTAssertNoThrow(try captureData(size, scale, frame: { self.window.frame(self.size, scale: $0, time: time) }))
        }

        var due: Double? { window.flights?.next }
        var painterWake: Double? { ([window] + Array(documents.values)).compactMap { $0.hostedPage?.nextWake ?? $0.painter.wake ?? $0.painter.paced }.min() }
        var isAtRest: Bool { due == nil && painterWake == nil && window.flights?.isIdle != false }
    }

    private static func document(_ source: String, rightToLeft: Bool = false) throws -> Screen {
        let made = try Screen(document: try LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
        made.clock.uptime = { 0 }
        return made
    }

    private static let layout = """
    state composer = true
    state top = 100
    ZStack(alignment: .topLeading) {
        Media("list").frame(width: 400, height: 300).margin(top: top)
        if composer { Media("input").frame(width: 400, height: 60) }
    }.frame(width: 400, height: 400, alignment: .topLeading)
    """

    private static let composer = """
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
    }.frame(width: 400, height: 60, alignment: .topLeading)
    """

    private static let history = """
    state rows = [1]
    state got = []
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 10) {
            for k in rows key k {
                Rect().fill("#0000ff").frame(width: 120 + k * 10, height: 30).margin(leading: 200)
                    .flightTarget("send", hold: 0.2)
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                    .id("row\\(k)")
            }
        }
    }.frame(width: 400, height: 300, alignment: .topLeading)
    """

    private func open(_ list: String = history, input: String = composer, layout: String = layout) throws -> Scene {
        let scene = try Scene(layout, ["list": list, "input": input])
        scene.frame(0)
        return scene
    }

    private func rows(_ values: ClosedRange<Int>) -> Value { .list(values.map { .int($0) }) }

    private func launch(_ scene: Scene, _ count: Int = 2) {
        XCTAssertTrue(scene["input"].launchFlight("send"))
        scene["list"].runtime.set("rows", rows(1...count))
        scene.frame(0.1)
    }

    private func landings(_ screen: Screen) -> [LoomRecord] { records(screen.runtime.value(of: "got")) }
    private func records(_ got: Value?) -> [LoomRecord] { got?.asList?.compactMap { if case let .record(record) = $0 { return record }; return nil } ?? [] }

    private func numbers(_ record: LoomRecord?, _ names: String...) -> [Double?] { names.map { record?[$0]?.asDouble } }

    private func box(_ value: Value?) -> [Double?] {
        guard case let .record(record)? = value else { return [] }
        return numbers(record, "x", "y", "w", "h")
    }

    private func element(_ id: String, in screen: Screen) throws -> Element { try XCTUnwrap(find(screen, id), id) }

    private func shot(scale: Double = 1, advance: @escaping (Int) -> Bool = { _ in false }, _ body: @escaping () -> Void) throws -> Data {
        try captureData(Self.size, scale, frame: { _ in body() }, step: advance)
    }

    private func shot(_ source: String) throws -> Data {
        let screen = try Self.document(source)
        return try shot { screen.frame(Self.size, scale: 1, time: 0) }
    }

    private func shot(of views: String...) throws -> Data { try shot("ZStack(alignment: .topLeading) {\n\(views.joined(separator: "\n"))\n}.frame(width: 400, height: 400, alignment: .topLeading)") }

    private static let source = "Rect().fill(\"#ff0000\").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10)"
    private static let squareComposer = composer.replacingOccurrences(of: ".cornerRadius(12)", with: "")

    private static func box(_ color: String, _ x: Int, _ y: Int, _ width: Int, _ height: Int) -> String {
        "Rect().fill(\"\(color)\").frame(width: \(width), height: \(height)).margin(leading: \(x), top: \(y))"
    }

    private static let target = "Rect().fill(\"#0000ff\").frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.5)"

    private static func list(_ view: String) -> String {
        "state rows = [1]\nZStack(alignment: .topLeading) { if count(rows) > 1 { \(view) } }.frame(width: 400, height: 300, alignment: .topLeading)"
    }

    func testANewTargetInAnotherDocumentCatchesTheFlightWithTheSourceGeometry() throws {
        let scene = try open(), list = scene["list"]
        XCTAssertTrue(scene["input"].launchFlight("send", anchors: ["text": CGPoint(x: 30, y: 35)]))
        XCTAssertTrue(list.isFlightPending("send"))
        scene.frame(0.1)
        XCTAssertTrue(landings(list).isEmpty, "a target present at launch is not a new arrival")
        list.runtime.set("rows", rows(1...2))
        scene.frame(0.2)
        let landing = try XCTUnwrap(landings(list).first)
        XCTAssertEqual(landings(list).count, 1)
        XCTAssertEqual(numbers(landing, "k", "x", "y", "w", "h", "r", "tw", "th", "since"), [2, -180, -130, 200, 40, 12, 140, 30, list.clock.mediaOffset + 0.2])
        XCTAssertEqual(box(landing["snapshot"]), [-180, -130, 200, 40])
        XCTAssertEqual(box(landing["content"]), [0, 0, 140, 30])
        XCTAssertEqual(box(landing["union"]), [0, 0, 140, 30])
        XCTAssertEqual([landing["count"]?.asInt, landing["index"]?.asInt], [1, 0])
        XCTAssertEqual(landing["id"], .string("send"))
        guard case let .record(anchors)? = landing["anchors"], case let .record(text)? = anchors["text"] else { return XCTFail("anchors") }
        XCTAssertEqual(numbers(text, "x", "y"), [-170, -105])
        let ghost = try XCTUnwrap(landing["ghost"]?.asString)
        XCTAssertNotNil(scene.window.flights?.picture(named: ghost))
        XCTAssertFalse(list.isFlightPending("send"))
        XCTAssertTrue(list.isFlightLanding("send"))
        scene.frame(0.39)
        XCTAssertTrue(list.isFlightLanding("send"))
        scene.frame(0.41)
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertNil(scene.window.flights?.picture(named: ghost))
        XCTAssertEqual(landings(list).count, 1)
        XCTAssertTrue(scene.isAtRest)
    }

    #if os(Linux) || os(Windows)
    func testAFlightBetweenPagesHeldByRustIsDrawnAsInSwift() throws {
        let list = Self.history.replacingOccurrences(of: ".id(\"row", with: ".offset(y: k > 1 ? -70 : 0).id(\"row")
        var shown: [Data] = []
        for count in 0...5 {
            let swift = try flightReference("flight-\(count)")
            let rust = try play(list, [0.1, 0.15, 0.25, 0.35, 0.5], through: count) { scene, at in
                if at == 0 {
                    XCTAssertTrue(scene["input"].launchFlight("send"))
                    scene["list"].runtime.set("rows", self.rows(1...2))
                }
            }
            XCTAssertEqual(rust.picture, swift.picture, "\(count)")
            XCTAssertEqual(rust.got, swift.got, "\(count)")
            XCTAssertEqual(swift.got.asList?.count, count == 0 ? 0 : 1)
            shown.append(rust.picture)
        }
        XCTAssertNotEqual(shown[1], shown[5], "the flying view is seen above its page")
    }

    private func play(_ list: String, _ times: [Double], through count: Int, initial: [Int]? = nil, _ advance: @escaping (Scene, Int) -> Void) throws -> (picture: Data, got: Value?) {
        let scene = try Scene(Self.layout, ["list": list, "input": Self.composer])
        if let initial { scene["list"].show(initial) }
        var time = 0.0
        let picture = try shot(advance: { at in
            XCTAssertTrue(scene.documents.values.allSatisfy(\.drawsRustPage), "\(at)")
            guard at < count else { return false }
            time = times[at]
            advance(scene, at)
            return true
        }) { scene.frame(time) }
        return (picture, scene["list"].runtime.value(of: "got"))
    }

    private func flightReference(_ key: String) throws -> (picture: Data, got: Value) {
        let root = (0..<3).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let files = try PropertyListDecoder().decode([String: Data].self, from: Data(contentsOf: root.appendingPathComponent("fixtures/swift-flights.plist")))
        let json = try XCTUnwrap(files[key + ".json"])
        let got = try XCTUnwrap(LoomJSON.decodeUTF8(json, maxBytes: 4096, maxNodes: 200))
        XCTAssertEqual(records(got).count, got.asList?.count)
        func field(_ key: String, _ value: Value) -> Value {
            if case let .record(r) = value { return .record(LoomRecord(pairs: r.map { ($0.key, field($0.key, $0.value)) })) }
            if key == "ghost", value == .null { return .string(LoomFlightRecord.ghostPrefix + "1") }
            return ["count", "index", "k"].contains(key) ? value : value.asDouble.map(Value.double) ?? value
        }
        return (try XCTUnwrap(files[key + ".png"]), .list(records(got).map { field("", .record($0)) }))
    }

    private func leftOfBar(_ picture: Data) throws -> [UInt8] {
        let shown = try XCTUnwrap(TestPNG.decode(picture))
        return (0 ..< shown.rgba.count).lazy.filter { $0 / 4 % shown.width < 390 }.map { shown.rgba[$0] }
    }

    func testAFlightGoesOnlyToTheNewestRowOfAPageHeldByRust() throws {
        let plain = Self.history, scrolled = """
        state rows = []
        state got = []
        ScrollView { LazyVStack(alignment: .leading, spacing: 10) { for k in rows key k {
            Rect().fill("#0000ff").frame(width: 120 + k % 10 * 8, height: 30).margin(leading: 200).flightTarget("send", hold: 0.2)
                .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
        } } }.frame(width: 400, height: 300, alignment: .topLeading)
        """
        let was = Screen.rustWheel
        Screen.rustWheel = true
        defer { Screen.rustWheel = was }
        for list in [plain, scrolled] {
            let isLong = list == scrolled, first = isLong ? Array(1...60) : [1]
            let second = isLong ? Array(1...27) + [101] + Array(28...60) : [1, 2]
            let third = isLong ? Array(1...27) + [101, 28, 102] + Array(29...60) : [1, 2, 3]
            for count in 2...7 {
                let swift = try flightReference("row-\(isLong)-\(count)")
                let rust = try play(list, [0.1, 1.5, 3, 3.05, 3.15, 3.4, 5], through: count, initial: first) { scene, at in
                    if at == 0, isLong { _ = scene["list"].scroll(CGPoint(x: 100, y: 150), dx: 0, dy: -1000, precise: true) }
                    if at == 2 { scene["list"].show(second) }
                    if at == 3 { XCTAssertTrue(scene["input"].launchFlight("send")); scene["list"].show(third) }
                }
                let expected = records(swift.got), showsBar = isLong && count == 6
                XCTAssertTrue(try showsBar ? leftOfBar(rust.picture) == leftOfBar(swift.picture) : rust.picture == swift.picture, "\(isLong) \(count)")
                XCTAssertEqual(records(rust.got).map { $0["k"] }, expected.map { $0["k"] }, "\(isLong) \(count)")
                XCTAssertEqual(rust.got, swift.got, "\(isLong) \(count)")
                XCTAssertEqual(expected.map { $0["k"]?.asInt }, count < 4 ? [] : [isLong ? 102 : 3], "\(isLong) \(count)")
            }
        }
    }
    #endif

    func testAllNewTargetsOfOneUpdateShareTheFlight() throws {
        let scene = try open(), list = scene["list"]
        launch(scene, 3)
        let got = landings(list)
        XCTAssertEqual(got.map { $0["k"]?.asInt }, [2, 3])
        XCTAssertEqual(got.map { $0["count"]?.asInt }, [2, 2])
        XCTAssertEqual(got.map { $0["index"]?.asInt }, [0, 1])
        XCTAssertEqual(box(got.first?["union"]), [0, 0, 150, 70])
    }

    func testAContentRectNarrowsTheLandingAndTheUnion() throws {
        let scene = try open(Self.history.replacingOccurrences(of: "hold: 0.2", with: "hold: 0.2, content: [100, 4, 20, 20]"))
        launch(scene, 3)
        let got = landings(scene["list"])
        XCTAssertEqual(box(got.last?["content"]), [100, 4, 20, 20])
        XCTAssertEqual(box(got.last?["union"]), [100, -36, 20, 60])
    }

    func testAFlightWithoutATargetEndsAfterItsTimeoutAndLeavesNothing() throws {
        let scene = try open()
        weak var picture: FlightPicture?
        XCTAssertTrue(scene["input"].launchFlight("send", parks: true, timeout: 0.1))
        scene.frame(0.05)
        picture = try XCTUnwrap(scene.window.flights).held.first
        XCTAssertNotNil(picture)
        XCTAssertEqual(scene.due, 0.1)
        XCTAssertNil(scene.painterWake, "a waiting flight asks for no frames")
        scene.frame(0.11)
        XCTAssertFalse(scene["input"].isFlightPending("send"))
        XCTAssertEqual(scene.painterWake, 1.0 / 60, "the parked snapshot fades")
        scene.frame(0.2)
        XCTAssertNotNil(picture)
        scene.frame(0.27)
        XCTAssertNil(picture)
        XCTAssertTrue(scene.isAtRest)
    }

    func testAParkedSnapshotWaitsAtTheSourceAndGoesWhenATargetTakesOver() throws {
        let red = Self.box("#ff0000", 20, 10, 200, 40), first = Self.box("#0000ff", 200, 100, 130, 30), second = Self.box("#0000ff", 200, 140, 140, 30)
        for (parks, waiting) in [(true, [first, red]), (false, [first])] {
            let scene = try open(input: Self.squareComposer)
            XCTAssertTrue(scene["input"].launchFlight("send", parks: parks))
            scene.window.runtime.set("composer", .bool(false))
            XCTAssertEqual(try shot { scene.frame(0.1) }, try shot(of: waiting.joined(separator: "\n")))
            scene["list"].runtime.set("rows", rows(1...2))
            XCTAssertEqual(try shot { scene.frame(0.2) }, try shot(of: first, second))
        }
    }

    func testTheSnapshotIsThePictureOfTheSourceAtTheLaunch() throws {
        let scene = try open("""
        state name = ""
        ZStack(alignment: .topLeading) { Image(name).contentMode("stretch").frame(width: 100, height: 20).margin(leading: 7, top: 9) }.frame(width: 400, height: 300, alignment: .topLeading)
        """, input: Self.composer.replacingOccurrences(of: "\"#ff0000\"", with: "color").replacingOccurrences(of: ".cornerRadius(12)", with: "").replacingOccurrences(of: "ZStack", with: "state color = \"#ff0000\"\nZStack"))
        XCTAssertTrue(scene["input"].launchFlight("send"))
        scene["input"].runtime.set("color", .string("#00ff00"))
        scene.window.runtime.set("composer", .bool(false))
        scene["list"].runtime.set("name", .string(LoomFlightRecord.ghostPrefix + "1"))
        let red = "Rect().fill(\"#ff0000\").frame(width: 100, height: 20).margin(leading: 7, top: 109)"
        XCTAssertEqual(try shot { scene.frame(0.1) }, try shot("ZStack(alignment: .topLeading) { \(red) }.frame(width: 400, height: 400, alignment: .topLeading)"))
        scene.frame(1.1)
        XCTAssertEqual(try shot { scene.frame(1.2) }, try shot("ZStack { }.frame(width: 400, height: 400)"), "a ghost of a flight that is over draws nothing")
    }

    func testGlassBackdropsAndBlendsAreDrawnFlatIntoTheSnapshot() throws {
        let red: [UInt8] = [0, 0, 255, 255]
        let looks: [(String, [UInt8])] = [(".backdrop(\"menu\")", red), (".backdrop(blur: 10)", red), (".blend(\"multiply\")", red), (".rotation(20)", red), (".blur(4)", red), (".opacity(0.5)", [0, 0, 128, 128])]
        for (look, middle) in looks {
            let scene = try open(input: Self.composer.replacingOccurrences(of: ".cornerRadius(12)", with: ".cornerRadius(12)" + look))
            XCTAssertTrue(scene["input"].launchFlight("send"), look)
            let held = try XCTUnwrap(scene.window.flights).held
            XCTAssertEqual(held.count, 1, look)
            XCTAssertEqual(try picturePixel(held.first, 100, 20), middle, look)
        }
    }

    func testTheSnapshotHasThePixelsOfTheScreen() throws {
        let scene = try open(), list = scene["list"]
        scene.scale = 2
        var size: [UInt32] = []
        _ = try shot(scale: 2) {
            scene.frame(0)
            scene["input"].launchFlight("send")
            size = scene.window.flights?.held.first.map { [loom_image_width($0.id), loom_image_height($0.id)] } ?? []
        }
        XCTAssertEqual(size, [400, 80])
        list.runtime.set("rows", rows(1...2))
        scene.frame(0.1)
        XCTAssertEqual(numbers(landings(list).first, "x", "y", "w", "h"), [-180, -130, 200, 40])
    }

    func testTheSnapshotContainsTheDocumentInsideTheSourceAndLeavesItAlone() throws {
        let scene = try Scene(Self.layout, [
            "list": Self.history,
            "input": """
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Rect().fill("#ff0000").frame(width: 200, height: 40)
                    Media("inner").frame(width: 100, height: 40).margin(leading: 50)
                }.frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send")
            }.frame(width: 400, height: 60, alignment: .topLeading)
            """,
            "inner": "Rect().fill(\"#00ff00\").frame(width: 100, height: 40)",
        ])
        scene.frame(0)
        let inner = scene["inner"], place = inner.placement.apply(.zero), turn = inner.painter.turn
        XCTAssertTrue(scene["input"].launchFlight("send"))
        let picture = scene.window.flights?.held.first
        XCTAssertEqual([try picturePixel(picture, 25, 20), try picturePixel(picture, 100, 20)], [[0, 0, 255, 255], [0, 255, 0, 255]])
        XCTAssertEqual(inner.placement.apply(.zero), place)
        XCTAssertEqual(inner.painter.turn, turn)
    }

    func testAProtectedViewGivesNoPictureAndStillFlies() throws {
        let inside = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { SECRET }.frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send")
        }.frame(width: 400, height: 60, alignment: .topLeading)
        """, secret = "Rect().frame(width: 30, height: 30).preventsCapture()"
        let protected: [(String, String, String)] = [
            ("the source", Self.layout, Self.composer.replacingOccurrences(of: ".flightSource", with: ".preventsCapture().flightSource")),
            ("a view around it", Self.layout, Self.composer + ".preventsCapture()"),
            ("a view inside it", Self.layout, inside.replacingOccurrences(of: "SECRET", with: secret)),
            ("the host of its document", Self.layout.replacingOccurrences(of: "Media(\"input\")", with: "Media(\"input\").preventsCapture()"), Self.composer),
            ("a document inside it", Self.layout, inside.replacingOccurrences(of: "SECRET", with: "Media(\"inner\").frame(width: 100, height: 40)")),
        ]
        for (name, layout, input) in protected {
            let scene = try Scene(layout, ["list": Self.history, "input": input, "inner": "ZStack { \(secret) }"])
            scene.frame(0)
            XCTAssertTrue(scene["input"].launchFlight("send", parks: true), name)
            XCTAssertEqual(scene.window.flights?.held.count, 0, name)
            scene["list"].runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            let landing = landings(scene["list"]).first
            XCTAssertEqual(numbers(landing, "x", "y", "w", "h"), [-180, -130, 200, 40], name)
            XCTAssertEqual(landing?["ghost"], .null, name)
            scene.frame(0.31)
            XCTAssertTrue(scene.isAtRest, name)
        }
    }

    func testAProtectedTargetKeepsTheShieldUpInTheAir() throws {
        let scene = try open(Self.list("ZStack { \(Self.target) }.frame(width: 50, height: 40).preventsCapture().keyframes(opacity: [0, 1], duration: 0.3, since: 0.1)"))
        launch(scene)
        XCTAssertTrue(scene["list"].isFlightLanding("send"))
        XCTAssertTrue(scene.window.showsGuarded)
    }

    func testCancelAndReducedMotion() throws {
        let scene = try open(), input = scene["input"]
        XCTAssertFalse(input.launchFlight("missing"))
        XCTAssertNil(scene.window.flights)
        XCTAssertTrue(input.launchFlight("send", parks: true))
        input.cancelFlight("send", animated: false)
        XCTAssertFalse(input.isFlightPending("send"))
        scene.frame(0.1)
        XCTAssertTrue(scene.isAtRest)
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertEqual(scene.window.flights?.held.count, 1, "a new flight replaces the one with its id")
        let direct = LoomFlightLaunch(id: "send", frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        let picture = try XCTUnwrap(FlightPicture.taken(of: try element("field", in: input), in: input))
        scene.window.openFlights().launch(direct, picture: picture, conceals: nil, from: input)
        scene.window.openFlights().launch(direct, picture: picture, conceals: nil, from: input)
        XCTAssertEqual(scene.window.flights?.held.count, 1)
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertFalse(input.launchFlight("send"))
        XCTAssertFalse(input.isFlightPending("send"))
    }

    func testCancelEndsALanding() throws {
        let scene = try open()
        launch(scene)
        scene["input"].cancelFlight("send", animated: true)
        XCTAssertFalse(scene["list"].isFlightLanding("send"))
        scene.frame(0.11)
        XCTAssertTrue(scene.isAtRest)
    }

    func testOnFlightOfARowRunsForATargetInsideAComponent() throws {
        let scene = try open("""
        state rows = [1]
        state got = []
        component Mark(k) { HStack { Rect().frame(width: 20, height: 20).flightTarget("send").id("button\\(k)") } }
        VStack(alignment: .leading) {
            for k in rows key k {
                HStack { Mark(k: k) Text("row") }.onFlight { got = got + [mergeRecord(landing, ["k": k])] }
            }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """)
        launch(scene)
        XCTAssertEqual(landings(scene["list"]).map { numbers($0, "k", "tw") }, [[2, 20]])
        XCTAssertTrue(scene["list"].isFlightLanding("send"))
    }

    private static let covered = """
    ZStack(alignment: .topLeading) {
        Media("list").frame(width: 400, height: 300).margin(top: 100)
        Rect().fill("#00ff00").frame(width: 400, height: 200).margin(top: 60).opacity(shown ? 1 : 0)
        Media("input").frame(width: 400, height: 60)
    }.frame(width: 400, height: 400, alignment: .topLeading)
    """

    func testATargetIsDrawnWholeAboveEveryDocumentAndThenGoesBack() throws {
        let row = """
        state rows = [1]
        ZStack(alignment: .topLeading) {
            for k in rows key k {
                if k == 2 { Rect().fill("#0000ff").frame(width: 50, height: 40).offset(x: 30, y: -70).opacity(0.6).flightTarget("send", hold: 0.2) }
            }
        }.frame(width: 400, height: 300, alignment: .topLeading).opacity(0.5)
        """
        let scene = try open(row, layout: "state shown = true\n" + Self.covered)
        XCTAssertTrue(scene["input"].launchFlight("send"))
        scene["list"].runtime.set("rows", rows(1...2))
        let lifted = try shot { scene.frame(0.1) }
        let blue = "Rect().fill(\"#0000ff\").frame(width: 50, height: 40).opacity(0.6).margin(leading: 30, top: 30)"
        func plain(_ top: String) -> String {
            """
            ZStack(alignment: .topLeading) {
                Rect().fill("#00ff00").frame(width: 400, height: 200).margin(top: 60)
                Rect().fill("#ff0000").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10)
                \(top)
            }.frame(width: 400, height: 400, alignment: .topLeading)
            """
        }
        XCTAssertEqual(lifted, try shot(plain(blue)))
        XCTAssertEqual(try shot { scene.frame(0.31) }, try shot(plain("")))
    }

    func testATargetFliesWhileTheViewsAroundItAreNotDrawnYet() throws {
        let place = ".frame(width: 50, height: 40).margin(leading: 30, top: 20)", page = "Rect().frame(width: 50, height: 40).opacity(0).id(\"old\")"
        let expected = try shot(of: Self.source, Self.box("#0000ff", 30, 120, 50, 40))
        for view in [
            "ZStack { \(Self.target) }\(place).keyframes(opacity: [0, 1], duration: 0.3, since: 0.1)",
            "ZStack { \(Self.target) }\(place).clip().keyframes(x: [-600, 0], duration: 0.3, since: 0.1)",
        ] {
            let scene = try open(Self.list(view))
            XCTAssertTrue(scene["input"].launchFlight("send"))
            scene["list"].runtime.set("rows", rows(1...2))
            XCTAssertEqual(try shot { scene.frame(0.1) }, expected, view)
            scene.frame(0.3)
            XCTAssertTrue(scene["list"].isFlightLanding("send"), view)
        }
        for transition in ["fade", "pushFromRight"] {
            let scene = try open("state rows = [1]\nZStack(alignment: .topLeading) { ZStack { if count(rows) > 1 { \(Self.target).id(\"new\") } else { \(page) } }\(place).contentTransition(\"\(transition)\") }.frame(width: 400, height: 300, alignment: .topLeading)")
            XCTAssertTrue(scene["input"].launchFlight("send"))
            scene["list"].runtime.set("rows", rows(1...2))
            XCTAssertEqual(try shot { scene.frame(0.1) }, expected, transition)
            XCTAssertTrue(scene["list"].isFlightLanding("send"), transition)
            scene["list"].runtime.set("rows", rows(1...1))
            scene.frame(0.2)
            XCTAssertFalse(scene["list"].isFlightLanding("send"), "a view that is leaving has landed")
        }
    }

    func testANeighborThatFadesOutIsDrawnOnceWhileATargetFlies() throws {
        let source = """
        state rows = [1]
        ZStack(alignment: .topLeading) {
            if count(rows) < 3 { Rect().fill("#00ff00").frame(width: 60, height: 60).margin(leading: 200, top: 20).transition("fade/1/linear|fade/1/linear") }
            if count(rows) > 1 { \(Self.target).margin(leading: 30, top: 20) }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """
        let pictures = try [true, false].map { flies in
            let scene = try open(source), list = scene["list"]
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            list.runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            list.runtime.set("rows", rows(1...3))
            scene.frame(0.2)
            let picture = try shot { scene.frame(0.5) }
            XCTAssertEqual(list.isFlightLanding("send"), flies)
            XCTAssertEqual(list.hostedPage?.hasLeavingViews, true)
            return picture
        }
        XCTAssertEqual(pictures[0], pictures[1])
    }

    func testAViewThatEntersOrLeavesDuringItsFlightIsDrawnOnce() throws {
        let fades = ".transition(\"fade/1/linear|fade/1/linear\")", list = Self.list("\(Self.target).margin(leading: 30, top: 20)\(fades)")
        let pictures = try [true, false].map { flies in
            let scene = try open(list)
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            scene["list"].runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            let entering = try shot { scene.frame(0.3) }
            XCTAssertEqual(scene["list"].isFlightLanding("send"), flies)
            scene["list"].runtime.set("rows", rows(1...1))
            scene.frame(0.35)
            let leaving = try shot { scene.frame(0.45) }
            XCTAssertEqual(scene["list"].hostedPage?.hasLeavingViews, true)
            XCTAssertFalse(scene["list"].isFlightLanding("send"))
            return [entering, leaving]
        }
        XCTAssertEqual(pictures[0], pictures[1])
        let input = "state typed = true\nZStack(alignment: .topLeading) { if typed { \(Self.source)\(fades).flightSource(\"send\") } }.frame(width: 400, height: 60, alignment: .topLeading)"
        for conceals in [true, false] {
            let scene = try open(input: input)
            XCTAssertTrue(scene["input"].launchFlight("send", conceals: conceals))
            scene["input"].runtime.set("typed", .bool(false))
            scene.frame(0.1)
            XCTAssertEqual(try shot { scene.frame(0.3) } == shot(of: Self.box("#0000ff", 200, 100, 130, 30)), conceals)
            XCTAssertEqual(scene["input"].hostedPage?.hasLeavingViews, true)
        }
    }

    func testRowsOfTheLastFrameAreNotReusedDuringAFlight() throws {
        let list = """
        state rows = [1]
        ScrollView { VStack(alignment: .leading, spacing: 10) {
            for k in rows key k {
                ZStack(alignment: .topLeading) {
                    Rect().fill("#0000ff").frame(width: 100 + k * 10, height: 30).flightSource("row\\(k)").flightTarget(k == 5 ? "send" : "", hold: 0.1)
                }.frame(width: 200, height: 30, alignment: .topLeading)
            }
        } }.frame(width: 400, height: 300)
        """
        func film(_ steps: Int, reuses: Bool) throws -> (picture: Data, replayed: Int) {
            let scene = try open(list), screen = scene["list"]
            screen.painter.reusesRows = reuses
            screen.runtime.set("rows", rows(1...4))
            var time = 0.0
            let picture = try shot(advance: { step in
                guard step < steps else { return false }
                time = Double(step + 1) / 60
                if step == 4 { XCTAssertTrue(screen.launchFlight("row2", timeout: 0.1, conceals: true)) }
                if step == 14 {
                    XCTAssertTrue(scene["input"].launchFlight("send"))
                    screen.runtime.set("rows", self.rows(1...5))
                }
                return true
            }) { scene.frame(time) }
            return (picture, screen.painter.replayed)
        }
        var pictures: [Data] = []
        for steps in [4, 6, 8, 13, 16, 18, 26] {
            let painted = try film(steps, reuses: false), reused = try film(steps, reuses: true)
            XCTAssertEqual(painted.replayed, 0)
            XCTAssertGreaterThan(reused.replayed, 0)
            XCTAssertEqual(reused.picture, painted.picture, "\(steps)")
            pictures.append(reused.picture)
        }
        XCTAssertNotEqual(pictures[0], pictures[1])
        XCTAssertEqual(pictures[0], pictures[3])
    }

    func testATargetInsideAnotherTargetFliesOnItsOwn() throws {
        let input = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 40, height: 40).margin(leading: 20, top: 10).flightSource("row")
            Rect().fill("#00ff00").frame(width: 40, height: 40).margin(leading: 80, top: 10).flightSource("photo")
        }.frame(width: 400, height: 60, alignment: .topLeading)
        """
        let row = """
        ZStack(alignment: .topLeading) { Rect().fill("#0000ff").frame(width: 20, height: 20).margin(leading: 5, top: 5).flightTarget("photo", hold: 0.2) }
            .frame(width: 60, height: 40, alignment: .topLeading).background("#cccccc").margin(leading: 30, top: 20).flightTarget("row", hold: 0.3)
        """
        for ids in [["row", "photo"], ["photo", "row"]] {
            let scene = try open(Self.list(row), input: input), list = scene["list"]
            for id in ids { XCTAssertTrue(scene["input"].launchFlight(id)) }
            list.runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            scene.frame(0.2)
            XCTAssertEqual(ids.map(list.isFlightLanding), [true, true])
            scene.frame(0.35)
            XCTAssertEqual(["row", "photo"].map(list.isFlightLanding), [true, false])
            scene.frame(0.45)
            XCTAssertTrue(scene.isAtRest)
        }
    }

    func testAViewInTheAirKeepsWhatItAnimates() throws {
        let scene = try open(Self.list(Self.target + ".particles(style: \"spoiler\")")), list = scene["list"]
        launch(scene)
        let overlay = try XCTUnwrap(list.hostedPage?.particleLayer)
        for time in [0.2, 0.3, 0.7, 0.8] {
            scene.frame(time)
            XCTAssertEqual(list.hostedPage?.particleLayer, overlay, "\(time)")
        }
        XCTAssertFalse(list.isFlightLanding("send"))
        list.runtime.set("rows", rows(1...1))
        scene.frame(0.9)
        XCTAssertNil(list.hostedPage?.particleLayer)
    }

    func testThePointerAsksForAFrameOnlyWhenItChangesTheTargetInTheAir() throws {
        let target = Self.target.replacingOccurrences(of: ".fill(\"#0000ff\")", with: ".fill(\"#0000ff\").hoverColor(\"#00ff00\")")
        let runs = try [true, false].map { flies in
            let scene = try open(Self.list(target)), list = scene["list"]
            func asks(_ x: Double, _ y: Double) -> Bool {
                scene.window.move(CGPoint(x: x, y: y), held: false)
                return scene.window.awaitsFrame || list.awaitsFrame
            }
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            list.runtime.set("rows", rows(1...2))
            _ = asks(300, 250)
            let away = try shot { scene.frame(0.1) }
            XCTAssertEqual(list.isFlightLanding("send"), flies)
            XCTAssertFalse(asks(301, 250))
            XCTAssertEqual(scene.due, flies ? 0.6 : nil, "the end of the flight stays planned")
            XCTAssertTrue(asks(20, 120))
            let over = try shot { scene.frame(0.2) }
            XCTAssertNotEqual(over, away)
            XCTAssertFalse(asks(25, 120))
            XCTAssertEqual(try shot { scene.frame(0.61) }, over)
            XCTAssertTrue(scene.isAtRest)
            XCTAssertFalse(asks(26, 120))
            XCTAssertTrue(asks(300, 250))
            XCTAssertEqual(try shot { scene.frame(0.7) }, away)
            return [away, over]
        }
        XCTAssertEqual(runs[0], runs[1])
    }

    func testASceneInTheAirKeepsRunning() throws {
        let green = "shader green \"\"\"\nLOOM_MATERIAL(green) { return half4(0, 1, 0, 1); }\n\"\"\"\n"
        let view = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box).material(.shader(\"green\")) }.frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.5)"
        let scene = try open(green + "state seconds = 0.0\non tick(step) { seconds = seconds + step }\n" + Self.list(view)), list = scene["list"]
        XCTAssertTrue(scene["input"].launchFlight("send"))
        list.runtime.set("rows", rows(1...2))
        for time in [0.1, 0.2, 0.3] {
            let picture = try XCTUnwrap(TestPNG.decode(shot { scene.frame(time) })), middle = (120 * picture.width + 25) * 4
            XCTAssertTrue(list.isFlightLanding("send"))
            XCTAssertEqual(list.hostedPage?.isMoving, true)
            XCTAssertEqual(Array(picture.rgba[middle..<middle + 4]), [0, 255, 0, 255])
        }
    }

    func testABodyOfASceneInTheAirIsNotSteppedTwice() throws {
        let world = "import g3d\nstate height = 4.0\nstate ticks = 0\non fixedTick(dt) {\n    height = g3d.body(\"ball\").position[1]\n    ticks += 1\n}\n"
        let view = "Scene3D(shadows: false) { Mesh(.sphere).position([0, 4, 0]).body3d(.dynamic).id(\"ball\") }.frame(width: 50, height: 40).flightTarget(\"send\", hold: 5)"
        let scene = try open(world + Self.list(view)), list = scene["list"], start = 0.1
        XCTAssertTrue(scene["input"].launchFlight("send"))
        list.runtime.set("rows", rows(1...2))
        var time = start
        _ = try shot(advance: { step in
            XCTAssertEqual(list.hostedPage?.isMoving, true)
            guard step < 20, time < 2 else { return false }
            time = (time + 1.0 / 60).nextUp
            return true
        }) { scene.frame(time) }
        XCTAssertTrue(list.isFlightLanding("send"))
        let ticks = try XCTUnwrap(list.runtime.value(of: "ticks")?.asInt), height = try XCTUnwrap(list.runtime.value(of: "height")?.asDouble)
        XCTAssertGreaterThan(ticks, 0)
        XCTAssertLessThanOrEqual(ticks, Int((time - start) * 60) + 1)
        XCTAssertLessThan(height, 4)
    }

    func testAShaderFillInTheAirIsComputedOnce() throws {
        let halves = "shader halves \"\"\"\nLOOM_FILL(halves) { return position.x < u.size.x * 0.5 ? half4(1, 0, 0, 1) : half4(0, 0, 1, 1); }\n\"\"\"\n"
        let view = "MetalView(\"halves\").frame(width: 50, height: 40).margin(leading: 30, top: 20).flightTarget(\"send\", hold: 0.5)"
        let expected = try shot(of: Self.source, Self.box("#ff0000", 30, 120, 25, 40), Self.box("#0000ff", 55, 120, 25, 40))
        for steps in 1...3 {
            let scene = try open(halves + Self.list(view)), list = scene["list"]
            XCTAssertTrue(scene["input"].launchFlight("send"))
            list.runtime.set("rows", rows(1...2))
            var frame = 1
            let photo = try shot(advance: { _ in frame += 1; return frame <= steps }) { scene.frame(Double(frame) / 10) }
            XCTAssertEqual(photo, expected)
            XCTAssertTrue(list.isFlightLanding("send"))
            XCTAssertEqual(list.hostedPage?.fillDraws, 1)
        }
    }

    private static let placement = "import p2d\non place(x, y, angle) { p2d.place(\"box\", x, y, angle) }\n"

    func testABodyInTheAirIsDrawnWhereItsWorldHasIt() throws {
        let view = "Physics(gravity: [0, 0]) { Rect().fill(\"#0000ff\").frame(width: 50, height: 40).offset(x: 30, y: 20).body(.dynamic).id(\"box\").flightTarget(\"send\", hold: 0.5) }.frame(width: 400, height: 300)"
        let scene = try open(Self.placement + Self.list(view)), list = scene["list"]
        XCTAssertTrue(scene["input"].launchFlight("send"))
        list.runtime.set("rows", rows(1...2))
        XCTAssertEqual(try shot { scene.frame(0.1) }, try shot(of: Self.source, Self.box("#0000ff", 30, 120, 50, 40)))
        XCTAssertTrue(list.send("place", [.int(200), .int(150), .int(0)]))
        XCTAssertEqual(try shot { scene.frame(0.2) }, try shot(of: Self.source, Self.box("#0000ff", 175, 230, 50, 40)))
        XCTAssertTrue(list.isFlightLanding("send"))
    }

    func testATargetInAGameFliesUnderItsCamera() throws {
        let art = "import p2d\npixels squareArt(palette: [\"b\": \"#0000ff\"], size: [1, 1], data: \"b\")\nspritesheet square(image: \"squareArt\", frame: 1, clips: [\"idle\": [\"frames\": [0], \"fps\": 0]])\nstate rows = [1]\n"
        for view in ["Rect().fill(\"#0000ff\").frame(width: 20, height: 20)", "Sprite(\"square\", scale: 20)"] {
            let world = "Physics(gravity: [0, 0], bounds: false, camera: .fixed(at: [100, 75], zoom: 2)) { if count(rows) > 1 { \(view).offset(x: 10, y: 5).flightTarget(\"send\", hold: 0.5) } }.frame(width: 400, height: 300)"
            let expected = try shot(of: Self.source, Self.box("#0000ff", 20, 110, 40, 40))
            for frames in 1...2 {
                let scene = try open(art + world), list = scene["list"]
                XCTAssertTrue(scene["input"].launchFlight("send"))
                list.runtime.set("rows", rows(1...2))
                if frames > 1 { scene.frame(0.1) }
                XCTAssertEqual(try shot { scene.frame(Double(frames) / 10) }, expected, "\(view) \(frames)")
                XCTAssertTrue(list.isFlightLanding("send"))
            }
        }
    }

    func testTheSnapshotOfABodyHasTheWholeView() throws {
        let box = "Rect().fill(\"#ff0000\").frame(width: 200, height: 40).offset(x: 20, y: 10).body(.dynamic).id(\"box\").flightSource(\"send\")"
        for view in [box, box + ".keyframes(opacity: [1, 1], duration: 9)"] {
            let scene = try open(input: Self.placement + "Physics(gravity: [0, 0]) { \(view) }.frame(width: 400, height: 60)")
            XCTAssertTrue(scene["input"].send("place", [.int(230), .int(30), .int(30)]))
            XCTAssertTrue(scene["input"].launchFlight("send"))
            let picture = scene.window.flights?.held.first
            for (x, y) in [(3, 3), (196, 3), (3, 36), (196, 36)] { XCTAssertEqual(try picturePixel(picture, x, y), [0, 0, 255, 255], view) }
        }
    }

    func testTimersInTheAirAndBesideItSendEveryEventOnceInItsFrame() throws {
        func timer(_ name: String) -> String { "FireTimer(deadline: 1010, timeout: 20).onChange { got = got + [\"\(name) \" + newValue] }.frame(width: 50, height: 40)" }
        let scene = try open("state got = []\n" + Self.list("ZStack { \(timer("air")) }.flightTarget(\"send\", hold: 0.5); \(timer("rest")).margin(top: 100)")), list = scene["list"]
        func got() -> [String] { (list.runtime.value(of: "got")?.asList ?? []).compactMap(\.asString).sorted() }
        var now = 1000.0
        list.painter.wall = { now }
        launch(scene)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertEqual(got(), ["air half", "rest half"])
        now = 1010
        scene.frame(0.2)
        XCTAssertTrue(list.isFlightLanding("send"))
        let all = ["air half", "air timeout", "rest half", "rest timeout"]
        XCTAssertEqual(got(), all)
        for time in [0.3, 0.7, 0.8] { scene.frame(time) }
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertEqual(got(), all)
    }

    func testTheSnapshotDoesNotSwallowAnEventOfATimer() throws {
        let timer = "state got = []\nZStack { FireTimer(deadline: 1015, timeout: 20).onChange { got = got + [newValue] }.frame(width: 50, height: 40) }.flightSource(\"send\")"
        let scene = try Scene(Self.layout, ["list": Self.history, "input": timer]), input = scene["input"]
        var now = 1000.0
        input.painter.wall = { now }
        scene.frame(0)
        XCTAssertEqual(input.runtime.value(of: "got"), .list([]))
        now = 1006
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertNotNil(scene.window.flights?.held.first)
        scene.frame(0.2)
        scene.frame(0.3)
        XCTAssertEqual(input.runtime.value(of: "got"), .list([.string("half")]))
    }

    func testAViewWithAMatrixLooksTheSameInTheAirAndAtRest() throws {
        func film(_ list: String, _ input: String, _ layout: String, flies: Bool, until end: Double) throws -> Data {
            try shot {
                guard let scene = try? self.open(list, input: input, layout: layout) else { return XCTFail(list) }
                if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
                scene["list"].runtime.set("rows", self.rows(1...2))
                for time in [0.1, 0.2, 0.4] where time <= end { scene.frame(time) }
                XCTAssertEqual(scene["list"].isFlightLanding("send"), flies && end < 0.4)
            }
        }
        func isClose(_ a: Data, _ b: Data) throws -> Bool {
            try zip(XCTUnwrap(TestPNG.decode(a)).rgba, XCTUnwrap(TestPNG.decode(b)).rgba).allSatisfy { abs(Int($0) - Int($1)) <= 4 }
        }
        func list(_ own: String = "", _ around: String = "") -> String {
            let look = "Text(\"Loom\").font(size: 20).padding(6).background(\"#0000ff\").cornerRadius(12)"
            return Self.list("ZStack(alignment: .topLeading) { \(look)\(own).flightTarget(\"send\", hold: 0.2) }.frame(width: 60, height: 40, alignment: .topLeading)\(around).margin(leading: 150, top: 120)")
        }
        for matrix in ["[4, 0, 0, 1, 40, 20]", "[1, 0, 0.5, 1, 40, 20]", "[0.8, 0.6, -0.6, 0.8, 60, 20]"] {
            let turn = ".transform(matrix: \(matrix))"
            let turned = Self.layout.replacingOccurrences(of: ".margin(top: top)", with: turn + ".margin(top: top)")
            let from = Self.layout.replacingOccurrences(of: "height: 60)", with: "height: 60)" + turn)
            for (name, list, input, layout) in [
                ("target", list(turn), Self.composer, Self.layout), ("container", list("", turn), Self.composer, Self.layout), ("document", list(), Self.composer, turned),
                ("source", list(), Self.composer.replacingOccurrences(of: ".margin(leading: 20", with: turn + ".margin(leading: 20"), Self.layout), ("source document", list(), Self.composer, from)
            ] {
                XCTAssertTrue((list + input + layout).contains(matrix), name)
                for end in [0.1, 0.2, 0.4] {
                    let flown = try film(list, input, layout, flies: true, until: end), rested = try film(list, input, layout, flies: false, until: end)
                    XCTAssertTrue(try flown == rested || isClose(flown, rested), "\(name) \(matrix) \(end)")
                }
            }
        }
    }

    func testAMatrixOfADocumentTurnsTheLandingAndOneOfTheSourceDoesNot() throws {
        let turn = ".transform(matrix: [0, 1, -1, 0, 0, 160])"
        func landing(_ input: String = Self.squareComposer, layout: String = Self.layout) throws -> (box: [Double?], width: UInt32, height: UInt32) {
            let scene = try open(input: input, layout: layout)
            XCTAssertTrue(scene["input"].launchFlight("send"))
            let picture = try XCTUnwrap(scene.window.flights?.held.first)
            for (x, y) in [(3, 3), (196, 3), (3, 36), (196, 36)] { XCTAssertEqual(try picturePixel(picture, x, y), [0, 0, 255, 255]) }
            scene["list"].runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            return (numbers(landings(scene["list"]).first, "x", "y", "w", "h"), loom_image_width(picture.id), loom_image_height(picture.id))
        }
        let own = try landing(Self.squareComposer.replacingOccurrences(of: ".margin(leading: 20", with: turn + ".margin(leading: 20"))
        XCTAssertEqual(own.box, [-180, -130, 200, 40])
        XCTAssertEqual([own.width, own.height], [200, 40])
        XCTAssertEqual(try landing(layout: Self.layout.replacingOccurrences(of: "height: 60)", with: "height: 60)" + turn)).box, [-20, -130, 40, 200])
        XCTAssertEqual(try landing(layout: Self.layout.replacingOccurrences(of: ".margin(top: top)", with: ".transform(matrix: [0, 1, -1, 0, 0, 0]).margin(top: top)")).box, [-240, 90, 40, 200])
    }

    func testAFlightLaunchedWhileAFrameIsDrawnShowsAtOnce() throws {
        func drawn(_ launch: @escaping (Screen) -> Bool, _ change: @escaping (Scene) -> Void) throws -> Data {
            var launched: Bool?
            let picture = try shot {
                guard let scene = try? self.open(input: Self.squareComposer) else { return }
                let find = scene.window.embedded
                scene.window.embedded = { name in
                    if launched == nil { launched = launch(scene["input"]) }
                    return find?(name)
                }
                launched = nil
                change(scene)
                scene.frame(0.1)
            }
            XCTAssertEqual(launched, true)
            return picture
        }
        let red = Self.box("#ff0000", 20, 10, 200, 40), first = Self.box("#0000ff", 200, 100, 130, 30)
        let parked = try drawn({ $0.launchFlight("send", snapshotFrame: CGRect(x: 40, y: 300, width: 200, height: 40), parks: true) }, { _ in })
        XCTAssertEqual(parked, try shot(of: first, red, Self.box("#ff0000", 40, 300, 200, 40)))
        let caught = try drawn({ $0.launchFlight("send") }, { $0["list"].runtime.set("rows", self.rows(2...2)) })
        XCTAssertEqual(caught, try shot(of: red, Self.box("#0000ff", 200, 100, 140, 30)))
    }

    func testATargetFollowsItsPlaceWhileTheWindowChanges() throws {
        let translucent = Self.history.replacingOccurrences(of: ".fill(\"#0000ff\")", with: ".fill(\"#0000ff\").opacity(0.6)")
        let scene = try open(translucent)
        launch(scene)
        scene.size = CGSize(width: 380, height: 360)
        scene.window.runtime.set("top", .int(80))
        let moved = try shot { scene.frame(0.15) }
        XCTAssertTrue(scene["list"].isFlightLanding("send"))
        let still = try open(translucent)
        still.size = scene.size
        still.window.runtime.set("top", .int(80))
        still["list"].runtime.set("rows", rows(1...2))
        XCTAssertEqual(moved, try shot { still.frame(0.15) })
    }

    func testTheMotionOfALiftedTargetAsksForFramesUntilItEnds() throws {
        let scene = try open("""
        state rows = [1]
        state arrival = nil
        VStack(alignment: .leading) {
            for k in rows key k {
                Rect().fill("#0000ff").frame(width: 100, height: 30).flightTarget("send", hold: 0.5).onFlight { arrival = landing }
                    .keyframes(x: k == 2 && arrival ? [arrival.x, 0] : [], y: k == 2 && arrival ? [arrival.y, 0] : [], duration: 0.3, curve: "linear", since: arrival ? arrival.since : 0).id("row\\(k)")
            }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """), list = scene["list"]
        launch(scene)
        let row = try element("row2", in: list), start = try list.look("row2")
        XCTAssertEqual(start.x, 20)
        XCTAssertEqual(start.y, 10 - 100 - Double(row.layoutFrameInRoot.minY))
        XCTAssertEqual(scene.painterWake, 1.0 / 60)
        scene.frame(0.25)
        XCTAssertEqual(try list.look("row2").x, 10, accuracy: 1e-6)
        scene.frame(0.42)
        scene.frame(0.43)
        XCTAssertNil(scene.painterWake, "only the end of the hold is left")
        XCTAssertEqual(try XCTUnwrap(scene.due), 0.6, accuracy: 1e-9)
        scene.frame(0.61)
        XCTAssertTrue(scene.isAtRest)
    }

    func testAnAnimatedUpdateMovesATargetInTheAir() throws {
        let scene = try open("state top = 20\non move() { withAnimation(0.2) { top = 60 } }\n" + Self.list(Self.target + ".margin(top: top).id(\"row\")")), list = scene["list"]
        launch(scene)
        XCTAssertTrue(list.send("move"))
        scene.frame(0.2)
        let row = try element("row", in: list)
        XCTAssertEqual(row.frame.minY, 60)
        XCTAssertEqual(list.hostedPage?.presentation("row")?.frame.minY, 20)
        scene.frame(0.3)
        XCTAssertTrue(list.isFlightLanding("send"))
        let middle = 20 + 40 * LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0).progress(at: 0.1)
        XCTAssertEqual(try list.look("row").frame.minY, middle, accuracy: 1e-6)
    }

    private static let scrolled = """
    state rows = [1]
    ScrollView {
        List(spacing: 0) {
            for k in rows key k {
                ZStack(alignment: .topLeading) { Image("peer:\\(k)").frame(width: 120, height: 80).offset(x: 200, y: 10).id("photo\\(k)") }
                    .frame(height: k == 5 ? 200 : 72).fillWidth().flightTarget(k == 5 ? "send" : "", hold: 0.2, content: [200, 10, 120, 80], standIn: true).id("row\\(k)")
            }
        }
    }.fillWidth().fillHeight().id("scroll")
    """

    func testARowThatIsNotWholeWaitsUntilItIsScrolledIntoView() throws {
        let scene = try open(Self.scrolled), list = scene["list"]
        launch(scene, 5)
        XCTAssertTrue(list.isFlightPending("send"))
        let scroll = try element("scroll", in: list)
        list.scroll(scroll, to: scroll.maxScrollOffset)
        scene.frame(0.2)
        XCTAssertTrue(list.isFlightLanding("send"))
        list.scroll(scroll, to: 0)
        list.runtime.set("rows", rows(1...4))
        scene.frame(0.3)
        XCTAssertFalse(list.isFlightLanding("send"), "a target that is gone ends its flight")
        scene.frame(0.36)
        XCTAssertTrue(scene.isAtRest)
    }

    func testATargetCutByTheWindowAroundItsDocumentWaits() throws {
        let scene = try open(layout: """
        state top = 200
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Media("list").frame(width: 400, height: 300).margin(top: top) }.frame(width: 400, height: 250, alignment: .topLeading).clip()
            Media("input").frame(width: 400, height: 60)
        }.frame(width: 400, height: 400, alignment: .topLeading)
        """), list = scene["list"]
        XCTAssertEqual(list.visibleRect, CGRect(x: 0, y: 0, width: 400, height: 50))
        launch(scene)
        XCTAssertTrue(list.isFlightPending("send"))
        scene.window.runtime.set("top", .int(100))
        scene.frame(0.2)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertEqual(numbers(landings(list).first, "x", "y"), [-180, -130])
    }

    func testAnImageInTheTargetShowsItsPartOfTheSnapshotUntilItHasPixels() throws {
        let scene = try open(Self.scrolled.replacingOccurrences(of: "content: [200, 10, 120, 80]", with: "content: [200, 10, 120, 160]").replacingOccurrences(of: "k == 5", with: "k == 2")), list = scene["list"]
        let id = loom_image_create()
        defer { loom_image_close(id) }
        list.images.host = { name, _ in name == "peer:2" ? HostPicture(id: id) : nil }
        XCTAssertTrue(scene["input"].launchFlight("send", timeout: 0.6))
        list.runtime.set("rows", rows(1...2))
        scene.frame(0.1)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertEqual(scene.window.flights?.crops, [CGRect(x: 0, y: 0, width: 1, height: 0.5)])
        scene.frame(0.4)
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertEqual(scene.window.flights?.crops.count, 1, "the snapshot stays until the photo is there")
        XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
        scene.frame(0.5)
        XCTAssertEqual(scene.painterWake, 1.0 / 60, "the snapshot fades")
        scene.frame(0.61)
        XCTAssertEqual(scene.window.flights?.crops, [])
        XCTAssertTrue(scene.isAtRest)
    }

    func testAPaddedImageInTheTargetShowsThePartBehindItsPicture() throws {
        let scene = try open(Self.list("ZStack { Image(\"peer:a\").frame(width: 50, height: 40).padding(leading: 10, top: 20) }.frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.2, standIn: true)"))
        scene["list"].images.host = { _, _ in nil }
        launch(scene)
        let crops = try XCTUnwrap(scene.window.flights?.crops)
        XCTAssertEqual(crops.count, 1)
        for (part, expected) in zip([crops[0].minX, crops[0].minY, crops[0].width, crops[0].height], [0.2, 0.5, 0.8, 0.5]) { XCTAssertEqual(part, expected, accuracy: 1e-9) }
    }

    func testAWaitingImageIsLookedAtAFewTimesASecond() throws {
        let scene = try open(Self.scrolled.replacingOccurrences(of: "k == 5", with: "k == 2")), list = scene["list"]
        let id = loom_image_create()
        defer { loom_image_close(id) }
        var asked = 0
        list.images.host = { name, _ in
            guard name == "peer:2" else { return nil }
            asked += 1
            return HostPicture(id: id)
        }
        launch(scene)
        XCTAssertEqual(try XCTUnwrap(scene.due), 0.15, accuracy: 1e-9)
        asked = 0
        for time in [0.11, 0.12, 0.13, 0.14] { scene.frame(time) }
        XCTAssertEqual(asked, 4, "only the drawing asks for the picture")
        scene.frame(0.16)
        XCTAssertEqual(asked, 6)
    }

    func testAnImageThatChangesItsNameKeepsTheSnapshotUntilItHasPixels() throws {
        let id = loom_image_create()
        defer { loom_image_close(id) }
        func fly(renamed: Bool, picture: HostPicture? = nil) throws -> Scene {
            let scene = try open("state photo = \"peer:a\"\n" + Self.list("ZStack { Image(photo).frame(width: 50, height: 40) }.frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.2, standIn: true)"), input: Self.squareComposer)
            scene["list"].images.host = { name, _ in name == "peer:b" ? picture : nil }
            XCTAssertTrue(scene["input"].launchFlight("send", timeout: 5))
            scene["list"].runtime.set("rows", rows(1...2))
            scene.frame(0.1)
            if renamed { scene["list"].runtime.set("photo", .string("peer:b")) }
            return scene
        }
        let scene = try fly(renamed: true, picture: HostPicture(id: id))
        scene.frame(0.2)
        XCTAssertEqual(scene.window.flights?.crops.count, 1)
        XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
        scene.frame(0.4)
        XCTAssertEqual(scene.painterWake, 1.0 / 60, "the snapshot fades")
        scene.frame(0.51)
        XCTAssertTrue(scene.isAtRest)
        let same = try fly(renamed: false), covered = try shot { same.frame(0.12) }
        let renamed = try fly(renamed: true)
        XCTAssertEqual(try shot { renamed.frame(0.12) }, covered)
    }

    func testOnlyAPictureThatLoadsIsCoveredByTheSnapshot() throws {
        let folder = try temporaryFolder()
        try Data("<svg width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"#00aa44\"/></svg>".utf8).write(to: folder.appendingPathComponent("tick.svg"))
        let images = try Images(icons: folder, media: nil), size = CGSize(width: 20, height: 20)
        images.host = { name, _ in name == "avatar" ? HostPicture(id: 1) : nil }
        XCTAssertEqual(["tick", "avatar", "peer:1", ""].map { images.standsIn(for: $0, size) }, [false, true, true, false])
    }

    func testASnapshotOverAnImageThatNeverLoadsEndsAfterTheTimeout() throws {
        let scene = try open(Self.scrolled.replacingOccurrences(of: "k == 5", with: "k == 2")), list = scene["list"]
        XCTAssertTrue(scene["input"].launchFlight("send", timeout: 0.3))
        list.runtime.set("rows", rows(1...2))
        scene.frame(0.1)
        scene.frame(0.59)
        XCTAssertEqual(scene.window.flights?.crops.count, 1)
        XCTAssertNil(scene.painterWake, "the snapshot stays until the timeout after the hold")
        scene.frame(0.65)
        XCTAssertEqual(scene.painterWake, 1.0 / 60)
        scene.frame(0.76)
        XCTAssertTrue(scene.isAtRest)
    }

    func testASourceThatIsGoneStillLands() throws {
        let scene = try open()
        XCTAssertTrue(scene["input"].launchFlight("send", parks: true, conceals: true))
        scene.window.runtime.set("composer", .bool(false))
        scene.frame(0.1)
        scene["list"].runtime.set("rows", rows(1...2))
        scene.frame(0.2)
        XCTAssertEqual(numbers(landings(scene["list"]).first, "x", "y", "w", "h"), [-180, -130, 200, 40])
        scene.frame(0.41)
        XCTAssertTrue(scene.isAtRest)
        XCTAssertFalse(scene["input"].launchFlight("send"), "a document outside the window launches nothing")
        let still = try open()
        still["list"].runtime.set("rows", rows(1...2))
        scene.window.runtime.set("composer", .bool(true))
        XCTAssertEqual(try shot { scene.frame(0.5) }, try shot { still.frame(0.5) })
    }

    func testANewViewInThePlaceOfAGoneSourceIsDrawn() throws {
        let field = Self.source + ".flightSource(\"send\")"
        let scene = try open(input: "state filled = true\nZStack(alignment: .topLeading) { if filled { \(field) } }.frame(width: 400, height: 60, alignment: .topLeading)"), input = scene["input"]
        let shown = try shot { scene.frame(0) }
        XCTAssertTrue(input.launchFlight("send", conceals: true))
        let hidden = try shot { scene.frame(0.1) }
        XCTAssertNotEqual(hidden, shown)
        input.runtime.set("filled", .bool(false))
        XCTAssertEqual(try shot { scene.frame(0.2) }, hidden)
        input.runtime.set("filled", .bool(true))
        XCTAssertEqual(try shot { scene.frame(0.3) }, shown)
        XCTAssertEqual(scene.window.flights?.isIdle, false)
    }

    func testADocumentThatIsNotInTheWindowLaunchesNothing() throws {
        let scene = try Scene("state shown = true\nZStack { if shown { Media(\"outer\").frame(width: 400, height: 60) } }", [
            "outer": "ZStack { Media(\"input\").frame(width: 400, height: 60) }", "input": Self.composer
        ]), input = scene["input"]
        XCTAssertFalse(input.launchFlight("send"), "no frame has shown it")
        scene.frame(0)
        XCTAssertTrue(input.launchFlight("send", timeout: 0.05))
        scene.window.runtime.set("shown", .bool(false))
        scene.frame(0.1)
        XCTAssertFalse(input.launchFlight("send"), "the document around it is gone")
        scene.window.runtime.set("shown", .bool(true))
        scene.frame(0.2)
        let content = try openCard(over: scene, at: 0.3).content
        XCTAssertTrue(content.launchFlight("send", timeout: 0.05))
        XCTAssertTrue(input.launchFlight("send", timeout: 0.05))
        XCTAssertTrue(Desktop.close(content))
        present(0.35)
        present(0.6)
        XCTAssertFalse(content.launchFlight("send"), "its card is closed")
        let next = try Self.document("ZStack { }")
        try Desktop.show(next, from: scene.window)
        present(0.65)
        present(1.3)
        present(1.3)
        XCTAssertFalse(input.launchFlight("send"), "another document fills the window")
        XCTAssertTrue(Desktop.close(next))
        present(1.35)
        XCTAssertTrue(input.launchFlight("send"))
    }

    func testAConcealedSourceIsHiddenUntilTheFlightLands() throws {
        let scene = try open(), list = scene["list"]
        let shown = try shot { scene.frame(0) }
        XCTAssertTrue(scene["input"].launchFlight("send", conceals: true))
        let hidden = try shot { scene.frame(0.1) }
        XCTAssertNotEqual(hidden, shown)
        list.runtime.set("rows", rows(1...2))
        scene.frame(0.2)
        let landing = try shot { scene.frame(0.3) }
        XCTAssertNotEqual(landing, try shot { scene.frame(0.41) })
        list.runtime.set("rows", rows(1...1))
        XCTAssertEqual(try shot { scene.frame(0.5) }, shown)
        XCTAssertTrue(scene["input"].launchFlight("send", timeout: 0.1, conceals: true))
        XCTAssertEqual(try shot { scene.frame(0.55) }, hidden)
        XCTAssertEqual(try shot { scene.frame(0.7) }, shown)
    }

    func testAFlightStaysInItsWindow() throws {
        let first = try open(), second = try open()
        Desktop.screen = first.window
        XCTAssertTrue(first["input"].launchFlight("send"))
        XCTAssertFalse(second["list"].isFlightPending("send"))
        for scene in [second, first] { scene["list"].runtime.set("rows", rows(1...2)) }
        second.frame(0.1)
        XCTAssertTrue(landings(second["list"]).isEmpty)
        first.frame(0.1)
        XCTAssertEqual(landings(first["list"]).count, 1)
        XCTAssertNil(second.window.flights)
    }

    func testAFlightReachesADocumentInsideADocument() throws {
        let scene = try Scene(Self.layout.replacingOccurrences(of: "Media(\"list\")", with: "Media(\"outer\")"), [
            "outer": "ZStack(alignment: .topLeading) { Media(\"list\").frame(width: 400, height: 200).scale(0.5).anchor(.topLeading).margin(top: 20) }.frame(width: 400, height: 300, alignment: .topLeading)",
            "list": Self.history, "input": Self.composer
        ])
        scene.frame(0)
        launch(scene)
        XCTAssertEqual(numbers(landings(scene["list"]).first, "x", "y", "w", "h"), [-160, -260, 400, 80])
        XCTAssertTrue(scene.window.flights === scene.window.top.flights && scene["list"].flights == nil && scene["outer"].flights == nil)
    }

    private func present(_ time: Double) {
        LoomHostMotion.now = { [origin] in origin + time }
        LoomDesktop.frame(Float(Self.size.width), Float(Self.size.height), 1, time)
    }

    private func host(_ scene: Scene, at time: Double) throws {
        guard Desktop.layers.isEmpty else { return }
        Desktop.screen = try Desktop.start(with: scene.window)
        present(time)
    }

    private func openCard(_ page: Screen? = nil, over scene: Scene, at time: Double) throws -> (card: OpenedDocument, content: Screen) {
        let content = try page ?? Self.document("""
        meta presentation = "modal"
        meta width = 300
        meta height = 100
        ZStack(alignment: .topLeading) { Rect().fill("#ff0000").frame(width: 200, height: 40).flightSource("send") }
        """)
        try host(scene, at: time)
        try Desktop.show(content, from: scene.window)
        let card = try XCTUnwrap(Desktop.card)
        present(time)
        return (card, content)
    }

    func testAFlightFromACardLandsInTheDocumentBelowAfterTheCardCloses() throws {
        let scene = try open(), list = scene["list"]
        var origin = CGPoint.zero
        do {
            let (card, content) = try openCard(over: scene, at: 0.1)
            origin = CGPoint(x: card.box.minX, y: card.box.minY + card.rise)
            XCTAssertTrue(content.launchFlight("send", parks: true))
            XCTAssertTrue(list.isFlightPending("send"))
            present(0.12)
            XCTAssertTrue(Desktop.close(content))
        }
        list.runtime.set("rows", rows(1...2))
        present(0.2)
        XCTAssertEqual(Desktop.leaving, 1)
        XCTAssertEqual(numbers(landings(list).first, "x", "y", "w", "h", "since"), [Double(origin.x) - 200, Double(origin.y) - 140, 200, 40, list.clock.mediaOffset + 0.2])
        XCTAssertTrue(list.isFlightLanding("send"))
        present(0.41)
        XCTAssertFalse(list.isFlightLanding("send"))
        present(0.46)
        XCTAssertTrue(scene.isAtRest)
    }

    func testAPhotoInTheAirOutlivesTheCardItCameFrom() throws {
        let folder = try temporaryFolder()
        let devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let sample = devkit.appendingPathComponent("media/fixtures/sample.png"), page = folder.appendingPathComponent("card.loom")
        try FileManager.default.copyItem(at: sample, to: folder.appendingPathComponent("photo.png"))
        try #"{"photo": "photo.png"}"#.write(to: folder.appendingPathComponent("media.json"), atomically: true, encoding: .utf8)
        try """
        meta presentation = "modal"
        meta width = 300
        meta height = 100
        ZStack(alignment: .topLeading) { Image("photo").frame(width: 200, height: 40).flightSource("send") }
        """.write(to: page, atomically: true, encoding: .utf8)
        func film(lands: Bool, keepsPhoto: Bool, flies: Bool = true) throws -> Data {
            closeWindow()
            let scene = try open(Self.scrolled.replacingOccurrences(of: "k == 5", with: "k == 2")), list = scene["list"]
            var content: Screen? = try Screen(Options([page.path, "--media", folder.appendingPathComponent("media.json").path]))
            var opened: [UInt32] = [], closed: [UInt32] = [], filled: [UInt32] = [], kept: Images?
            content?.clock.uptime = { 0 }
            content?.images.close = { closed.append($0); loom_image_close($0) }
            weak var card = content
            _ = try openCard(content, over: scene, at: 0)
            let deadline = Date(timeIntervalSinceNow: 20)
            var time = 1.0, steps = 0
            let picture = try shot(advance: { _ in
                if let page = content {
                    opened = Array(page.images.handles.values)
                    guard opened.contains(where: loom_image_visible) else { return Date() < deadline }
                    if flies { XCTAssertTrue(page.launchFlight("send", parks: true)) }
                    if keepsPhoto { kept = page.images }
                    XCTAssertTrue(Desktop.close(page))
                    content = nil
                }
                steps += 1
                time = 1 + Double(steps) * 0.15
                if steps == 4 {
                    XCTAssertNil(card)
                    XCTAssertEqual(closed, keepsPhoto ? [] : opened)
                    filled = (0..<4).map { _ in loom_image_create() }
                    for id in filled { XCTAssertTrue(loom_image_show(id, 1, 1, [0, 255, 0, 255], 4)) }
                }
                if steps == 5, lands { list.runtime.set("rows", self.rows(1...2)) }
                return steps < 7
            }) { self.present(time) }
            XCTAssertEqual(steps, 7)
            XCTAssertEqual(scene.window.top.flights?.crops.count ?? 0, lands && flies ? 1 : 0)
            withExtendedLifetime(kept) {}
            return picture
        }
        for lands in [false, true] {
            let photo = try film(lands: lands, keepsPhoto: true)
            XCTAssertEqual(try film(lands: lands, keepsPhoto: false), photo)
            XCTAssertNotEqual(try film(lands: lands, keepsPhoto: true, flies: false), photo)
        }
    }

    func testAFlightGoesOnWhenACardOpensOverIt() throws {
        let scene = try open(), list = scene["list"]
        try host(scene, at: 0.05)
        XCTAssertTrue(scene["input"].launchFlight("send"))
        _ = try openCard(over: scene, at: 0.1)
        XCTAssertTrue(landings(list).isEmpty)
        list.runtime.set("rows", rows(1...2))
        present(0.2)
        let flying = try shot { self.present(0.36) }
        XCTAssertEqual(landings(list).count, 1)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertNotEqual(flying, try shot { self.present(0.41) }, "the target is drawn above the card")
        XCTAssertFalse(list.isFlightLanding("send"))
    }

    private func pixel(of picture: Data, _ x: Double, _ y: Double) throws -> [UInt8] {
        let width = Int(Self.size.width)
        let bgra = try capturedPixels(picture, byteCount: width * Int(Self.size.height) * 4) { _ = try shot($0) }
        return Array(bgra[((Int(y) * width + Int(x)) * 4)...].prefix(4))
    }

    private static let blue: [UInt8] = [255, 0, 0, 255]

    private static func modal(_ view: String) throws -> Screen {
        try document("meta presentation = \"modal\"\nmeta width = 300\nmeta height = 100\nstate rows = [1]\nstate got = []\nZStack(alignment: .topLeading) { \(view) }")
    }

    func testAFlightIntoAnOpeningCardIsAtItsFinalPlaceAtOnce() throws {
        let scene = try open()
        try host(scene, at: 0.05)
        XCTAssertTrue(scene["input"].launchFlight("send"))
        let (card, content) = try openCard(try Self.modal(Self.target + ".onFlight { got = got + [landing] }"), over: scene, at: 0.1), origin = card.box.origin
        XCTAssertEqual(numbers(landings(content).first, "x", "y", "w", "h"), [20 - Double(origin.x), 10 - Double(origin.y), 200, 40])
        let opening = try shot { self.present(0.13) }, rise = card.rise
        XCTAssertGreaterThan(rise, 40)
        XCTAssertEqual(try pixel(of: opening, origin.x + 25, origin.y + 20), Self.blue)
        XCTAssertNotEqual(try pixel(of: opening, origin.x + 25, origin.y + 20 + rise), Self.blue)
        XCTAssertTrue(content.isFlightLanding("send"))
        let landed = try shot { self.present(0.7) }
        XCTAssertFalse(content.isFlightLanding("send"))
        XCTAssertEqual(try pixel(of: landed, origin.x + 25, origin.y + 20), Self.blue)
    }

    func testACardThatClosesTakesTheViewInTheAirAlong() throws {
        let pictures = try [true, false].map { flies in
            closeWindow()
            let scene = try open(), content = try openCard(try Self.modal("if count(rows) > 1 { \(Self.target) }"), over: scene, at: 0.1).content
            present(1)
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            content.runtime.set("rows", rows(1...2))
            present(1.1)
            XCTAssertEqual(content.isFlightLanding("send"), flies)
            XCTAssertTrue(Desktop.close(content))
            XCTAssertNotEqual(scene.window.flights?.isIdle, false)
            let closing = try [1.12, 1.2].map { time in try shot { self.present(time) } }
            XCTAssertEqual(Desktop.leaving, 1)
            return closing
        }
        XCTAssertEqual(pictures[0], pictures[1])
        XCTAssertNotEqual(pictures[0][0], pictures[0][1])
    }

    func testAFlightFromAClosingCardIsDrawnAboveItAndItsSourceStaysHidden() throws {
        let field = "Rect().fill(\"#ff0000\").frame(width: 200, height: 40).flightSource(\"send\")"
        let runs = try [(field, true), (field, false), (field + ".opacity(0)", false)].map { view, flies in
            closeWindow()
            let scene = try open(), content = try openCard(try Self.modal(view), over: scene, at: 0.1).content
            present(1)
            if flies { XCTAssertTrue(content.launchFlight("send", conceals: true)) }
            XCTAssertTrue(Desktop.close(content))
            let waiting = try [1.02, 1.1].map { time in try shot { self.present(time) } }
            scene["list"].runtime.set("rows", rows(1...2))
            let landing = try shot { self.present(1.15) }
            XCTAssertEqual(scene["list"].isFlightLanding("send"), flies)
            XCTAssertEqual(Desktop.leaving, 1)
            return (waiting: waiting, pixel: try pixel(of: landing, 270, 160))
        }
        XCTAssertEqual(runs[0].waiting, runs[2].waiting)
        XCTAssertNotEqual(runs[0].waiting, runs[1].waiting)
        XCTAssertEqual(runs[0].pixel, Self.blue)
        XCTAssertNotEqual(runs[1].pixel, Self.blue)
    }

    func testATargetOfADocumentNotYetDrawnInThisFrameIsKnown() throws {
        let scene = try open(layout: Self.layout.replacingOccurrences(of: "ZStack(alignment: .topLeading) {\n", with: "ZStack(alignment: .topLeading) {\n    Media(\"starter\").frame(width: 1, height: 1)\n"))
        let starter = try Self.document("state go = 0\nZStack { if go { Rect().onAppear { emit(\"launch\") } } }")
        let embedded = scene.window.embedded
        scene.window.embedded = { $0 == "starter" ? starter : embedded?($0) }
        var launched: Bool?
        starter.hear { _, _ in launched = scene["input"].launchFlight("send") }
        scene.frame(0.1)
        starter.runtime.set("go", .int(1))
        scene.frame(0.2)
        for step in 1...5 where launched == nil {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            scene.frame(0.2 + Double(step) / 100)
        }
        XCTAssertEqual(launched, true)
        scene.frame(0.3)
        XCTAssertTrue(landings(scene["list"]).isEmpty)
        XCTAssertTrue(scene["list"].isFlightPending("send"))
    }

    func testAFlightInARightToLeftDocumentKeepsItsDistance() throws {
        let scene = try Scene(Self.layout, ["list": Self.history, "input": Self.composer], rightToLeft: true), list = scene["list"]
        scene.frame(0)
        let source = try element("field", in: scene["input"]).layoutFrameInRoot
        XCTAssertEqual(source.minX, 180)
        launch(scene)
        let row = try element("row2", in: list).layoutFrameInRoot
        XCTAssertEqual(numbers(landings(list).first, "x", "y", "w", "h"), [180 - Double(row.minX), -130, 200, 40])
    }

    func testAShrinkingSnapshotGoesAfterItsLongestTrack() throws {
        let scene = try open()
        weak var picture: FlightPicture?
        XCTAssertTrue(scene["input"].launchFlight("send", parks: true, timeout: 0.1, drop: .shrink(to: 0.5, duration: 0.3, fadeDuration: 0.1)))
        picture = try XCTUnwrap(scene.window.flights).held.first
        scene.frame(0.11)
        scene.frame(0.4)
        XCTAssertNotNil(picture)
        XCTAssertEqual(scene.painterWake, 1.0 / 60)
        scene.frame(0.42)
        XCTAssertNil(picture)
        XCTAssertTrue(scene.isAtRest)
    }

    func testATargetWithoutAHoldIsBackAfterOneFrame() throws {
        let scene = try open(Self.history.replacingOccurrences(of: "hold: 0.2", with: "hold: 0")), list = scene["list"]
        launch(scene)
        XCTAssertEqual(landings(list).count, 1)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertEqual(try shot { scene.frame(0.12) }, try shot(of: Self.source, Self.box("#0000ff", 200, 100, 130, 30), Self.box("#0000ff", 200, 140, 140, 30)))
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertTrue(scene.isAtRest)
    }

    func testADocumentWithoutAFlightKeepsNothing() throws {
        let scene = try open()
        scene["list"].runtime.set("rows", rows(1...2))
        scene.frame(0.1)
        let card = try openCard(over: scene, at: 0.2).card
        for screen in [scene.window, scene["list"], card.screen] {
            XCTAssertNil(screen.flights)
            XCTAssertNil(screen.painter.flights)
            XCTAssertNil(screen.painter.flightsPaint)
        }
        XCTAssertTrue(landings(scene["list"]).isEmpty)
        XCTAssertTrue(scene.isAtRest)
    }

    func testDocumentsForgetAFlightThatIsOver() throws {
        let scene = try open()
        launch(scene)
        XCTAssertNotNil(scene["list"].painter.flights)
        scene.frame(0.31)
        XCTAssertNil(scene["list"].painter.flights)
    }

    func testAClosedWindowReleasesItsFlights() throws {
        weak var picture: FlightPicture?
        weak var flights: Flights?
        do {
            let scene = try open()
            XCTAssertTrue(scene["input"].launchFlight("send", parks: true))
            flights = scene.window.flights
            picture = flights?.held.first
            XCTAssertNotNil(picture)
            Desktop.screen = nil
        }
        XCTAssertNil(flights)
        XCTAssertNil(picture)
    }

    func testAFlightOfAClosedWindowKeepsThePicturesOfTheNextWindow() throws {
        var old: FlightPicture?
        _ = try shot {
            guard old == nil, let scene = try? self.open() else { return }
            XCTAssertTrue(scene["input"].launchFlight("send"))
            old = scene.window.flights?.held.first
        }
        closeWindow()
        weak var released = old
        let last = try XCTUnwrap(old).id
        var next: [UInt32] = []
        _ = try shot {
            guard next.isEmpty else { return }
            next = (0..<last).map { _ in loom_image_create() }
            for id in next { XCTAssertTrue(loom_image_show(id, 1, 1, [0, 255, 0, 255], 4)) }
            old = nil
            XCTAssertNil(released)
            XCTAssertEqual(next.filter(loom_image_visible), next)
        }
        XCTAssertTrue(next.contains(last))
    }

    func testSecondaryWindowLaunchesAFlightWhenAnotherWindowIsCurrent() throws {
        let first = try open(), second = try open()
        Desktop.screen = first.window
        let extra = Desktop.makeWindow { $0.screen = second.window }
        defer { Desktop.windows[extra.id] = nil }
        XCTAssertTrue(Desktop.window === Desktop.main)
        XCTAssertTrue(second["input"].isInWindow)
        XCTAssertTrue(second["input"].launchFlight("send"))
        XCTAssertTrue(second["list"].isFlightPending("send"))
        XCTAssertFalse(first["list"].isFlightPending("send"))
        for scene in [first, second] { scene["list"].runtime.set("rows", rows(1...2)) }
        first.frame(0.1)
        second.frame(0.1)
        XCTAssertTrue(landings(first["list"]).isEmpty)
        XCTAssertEqual(landings(second["list"]).count, 1)
        XCTAssertNil(first.window.flights)
    }

    func testANewRowCatchingAFlightCancelsItsRowMovesEntrance() throws {
        let animated = "meta structuralAnimation = 0.4\n" + Self.history
        let scene = try open(animated), list = scene["list"]
        launch(scene)
        let row = try element("row2", in: list)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertNil(list.painter.rowMoves.pose(of: row, at: list.clock.now))
        scene.frame(0.35)
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertTrue(scene["input"].launchFlight("send"))
        list.runtime.set("rows", rows(1...3))
        _ = list.session.layout(in: list.size)
        let third = try element("row3", in: list)
        list.moveRow(third, by: CGPoint(x: 0, y: 30), fades: true, from: 10, duration: 0.4, curve: "linear")
        XCTAssertNotNil(list.painter.rowMoves.pose(of: third, at: list.clock.now))
        scene.frame(0.45)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertNil(list.painter.rowMoves.pose(of: third, at: list.clock.now))
    }
}

@testable import LoomDesktop
@testable import LoomRenderer
@testable import Loom2D
@testable import LoomUI
import LoomCompiler
@testable import LoomCore
import LoomNavigation
import XCTest

final class PhysicsTests: SteppedScreenTestCase {
    override var size: CGSize { CGSize(width: 320, height: 480) }
    override var holdsClock: Bool { true }

    override func setUp() { super.setUp(); prepareDesktopText() }

    private func moves(_ screen: Screen) -> Bool { screen.hostedPage?.isMoving == true || !screen.clock.frames.isEmpty }
    private func stats(_ screen: Screen) throws -> (worlds: Int, bodies: Int, steps: Int, updates: Int, held: Bool, running: Bool) {
        if let old = screen.physicsSimulation { return (old.stats.worlds, old.world.bodyCount, old.stats.steps, old.stats.worlds, old.holdsPointer, old.stats.running) }
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("physicsStats")]))
        return try (XCTUnwrap(r.count()), XCTUnwrap(r.count()), Int(XCTUnwrap(r.integer(8))), Int(XCTUnwrap(r.integer(8))), XCTUnwrap(r.byte()) == 1, XCTUnwrap(r.byte()) == 1)
    }

    private static let example = """
    import p2d
    state hits = []
    state rests = 0
    state x = 80
    state shown = true
    state still = false
    state height = 480
    on collide(a, b, speed) { hits = hits + [a + "|" + b] }
    on settle() { rests += 1 }
    on shake() { p2d.shake(500) }
    ZStack(align: .topLeading) {
        if shown {
            Physics(gravity: [0, 1600], paused: still) {
                Text("a").padding(14).frame(width: 150, height: 86).background(.accent).cornerRadius(16)
                    .offset(x: 30, y: 20).body(.dynamic, restitution: 0.25, drag: true).id("a")
                Circle().frame(width: 44, height: 44).offset(x: x, y: 300).body(.static).id("post")
            }.frame(width: 320, height: height).id("world")
        }
    }.frame(width: 320, height: 480)
    """

    private func center(_ screen: Screen, _ id: String) throws -> CGPoint {
        let e = try element(screen, id)
        return screen.window(e).apply(CGPoint(x: e.frame.width / 2, y: e.frame.height / 2))
    }

    func testAPressGoesToASceneOrToAPhysicsContainerNeverToBoth() throws {
        let screen = try open("""
        import p2d
        on tap3d(id, x, y, z) { emit("tap3d") }
        ZStack(align: .topLeading) {
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.frame(width: 320, height: 480)
            Physics(gravity: [0, 0]) {
                Circle().frame(width: 80, height: 80).offset(x: 20, y: 20).body(.dynamic, drag: true).id("a")
            }.frame(width: 320, height: 150)
        }.frame(width: 320, height: 480)
        """)
        var events: [String] = []
        screen.hear { name, _ in events.append(name) }
        let start = try center(screen, "a")
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: start.x + 120, y: start.y), held: true)
        run(screen, 0.5)
        screen.up(CGPoint(x: start.x + 120, y: start.y), button: 0, clicks: 1, modifiers: 0)
        XCTAssertGreaterThan(try center(screen, "a").x, start.x + 60)
        XCTAssertEqual(events, [])
        let dropped = try center(screen, "a")
        screen.click(CGPoint(x: 160, y: 240))
        XCTAssertEqual(events, ["tap3d"])
        XCTAssertEqual(try center(screen, "a").x, dropped.x, accuracy: 40)
    }

    func testTheCardFallsHitsThePostAndComesToRest() throws {
        let screen = try open(Self.example)
        XCTAssertEqual(try center(screen, "a").y, 63, accuracy: 0.001)
        let frame = try element(screen, "a").frame
        run(screen, 0.25)
        XCTAssertEqual(try center(screen, "a").y, 63 + 0.5 * 1600 * 0.25 * 0.25, accuracy: 8)
        XCTAssertEqual(screen.runtime.value(of: "hits"), .list([]))
        run(screen, 0.3)
        XCTAssertEqual(screen.runtime.value(of: "hits")?.asList?.first.flatMap(\.asString).map { Set($0.split(separator: "|").map(String.init)) }, ["a", "post"])
        run(screen, 6)
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))
        XCTAssertEqual(try element(screen, "a").frame, frame)
        XCTAssertGreaterThan(try center(screen, "a").y, 200)
        let steps = try stats(screen).steps
        XCTAssertFalse(moves(screen))
        XCTAssertNil(screen.clock.next)
        run(screen, 0.5)
        XCTAssertEqual(try stats(screen).steps, steps)
        XCTAssertEqual(screen.runtime.value(of: "rests"), .int(1))
    }

    func testACardThatLandsFlatReportsOneCollision() throws {
        let screen = try open("""
        state hits = 0
        state speed = 0
        on collide(a, b, v) { hits += 1; speed = v }
        Physics(gravity: [0, 1000], bounds: false) {
            Rect().frame(width: 60, height: 40).offset(x: 100, y: 0).body(.dynamic).id("card")
            Rect().frame(width: 320, height: 20).offset(x: 0, y: 240).body(.static).id("floor")
        }.frame(width: 320, height: 480)
        """)
        run(screen, 3)
        XCTAssertEqual(screen.runtime.value(of: "hits"), .int(1))
        XCTAssertEqual(screen.runtime.value(of: "speed")?.asDouble ?? 0, (2 * 1000 * 200.0).squareRoot(), accuracy: 20)
        XCTAssertEqual(try center(screen, "card").y, 220, accuracy: 1)
        XCTAssertFalse(moves(screen))
    }

    func testATurnedBodyIsDrawnAndHitWhereItIs() throws {
        let screen = try open("""
        import p2d
        state taps = 0
        state rotation = -1 from p2d.angle("bar", 0)
        state allBodies = [:] from p2d.positions(0)
        on turn() { p2d.place("bar", 160, 300, 90) }
        Physics(gravity: [0, 0]) {
            ZStack(align: .topLeading) {
                Rect().frame(width: 20, height: 20).onTap { taps += 1 }.id("corner")
            }.frame(width: 120, height: 20).offset(x: 100, y: 100).body(.dynamic).id("bar")
        }.frame(width: 320, height: 480)
        """)
        let bar = try element(screen, "bar"), corner = try element(screen, "corner")
        _ = screen.runtime.handle("turn", [])
        run(screen, 1.0 / 30)
        let painted = screen.painter.pose(bar)
        XCTAssertEqual(painted.b, 1, accuracy: 1e-5)
        XCTAssertEqual(screen.runtime.value(of: "rotation")?.asDouble, 90)
        XCTAssertEqual(screen.runtime.value(of: "allBodies"), .record(["bar": .list([.double(160), .double(300), .double(90)])]))
        XCTAssertEqual(try center(screen, "bar").x, 160, accuracy: 0.01)
        XCTAssertEqual(try center(screen, "bar").y, 300, accuracy: 0.01)
        let end = try center(screen, "corner")
        XCTAssertEqual(end.x, 160, accuracy: 0.01)
        XCTAssertEqual(end.y, 250, accuracy: 0.01)
        XCTAssertTrue(screen.hit(end) { $0 === corner }?.element === corner)
        XCTAssertNil(screen.hit(CGPoint(x: 110, y: 110)) { $0 === corner || $0 === bar })
        screen.click(end)
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(1))
    }

    func testATurnedBodyWithPaddingIsHitWhereItIsDrawn() throws {
        let screen = try open("""
        import p2d
        on turn() { p2d.place("bar", 160, 300, 90) }
        Physics(gravity: [0, 0]) {
            Image("").frame(width: 120, height: 40).padding(leading: 40).offset(x: 100, y: 100).body(.dynamic).accessibilityLabel("Bar").id("bar")
        }.frame(width: 320, height: 480)
        """)
        let bar = try element(screen, "bar")
        _ = screen.runtime.handle("turn", [])
        run(screen, 1.0 / 30)
        let shown = try XCTUnwrap(screen.accessNodes().first { $0.label == "Bar" }).frame
        XCTAssertEqual(shown.width, 40, accuracy: 0.001)
        XCTAssertEqual(shown.height, 80, accuracy: 0.001)
        for (x, y) in [(shown.minX, shown.minY), (shown.maxX, shown.minY), (shown.minX, shown.maxY), (shown.maxX, shown.maxY)] {
            let point = CGPoint(x: x + (shown.midX - x) / 20, y: y + (shown.midY - y) / 20)
            XCTAssertTrue(screen.hit(point) { $0 === bar }?.element === bar, "\(point)")
        }
    }

    private func shot(_ source: String, _ prepare: (Screen) -> Void = { _ in }) throws -> Data {
        let screen = try open(source)
        prepare(screen)
        return try paintedData(size) { scale in screen.frame(self.size, scale: scale, time: self.time) }
    }

    func testTheLinksOfARopeAreDrawn() throws {
        func rope(_ arguments: String) -> String {
            """
            Physics(gravity: [0, 0]) {
                Circle().fill("#ff0000").frame(width: 20, height: 20).offset(x: 100, y: 200).body(.dynamic).joint(kind: .rope, anchor: [110, 40]\(arguments)).id("ball")
            }.frame(width: 320, height: 480)
            """
        }
        let bare = try shot(rope("")), drawn = try shot(rope(", links: 6, width: 8")), colored = try shot(rope(", links: 6, width: 8, color: \"#00ff00\""))
        XCTAssertEqual(Set([bare, drawn, colored]).count, 3)
    }

    private func box(_ body: String, _ content: String = "", color: String = "#ff0000") -> String {
        """
        Physics(gravity: [0, 0], paused: true) {
            VStack { \(content) }.frame(width: 80, height: 80).background("\(color)").offset(x: 100, y: 200)\(body).id("it")
        }.frame(width: 320, height: 480)
        """
    }

    func testEverySoftKindIsDrawnInItsOwnShapeAndColor() throws {
        let kinds = ["soft", "rope", "cloth", "fluid", "particles"]
        let shots = try kinds.map { try shot(box(".body(.\($0), pinned: true)")) }
        XCTAssertEqual(Set(shots + [try shot(box(""))]).count, kinds.count + 1)
        for (kind, red) in zip(kinds, shots) { XCTAssertNotEqual(red, try shot(box(".body(.\(kind), pinned: true)", color: "#00ff00")), kind) }
    }

    func testOnlyASoftBodyShowsItsContent() throws {
        let content = "Rect().fill(\"#ffffff\").frame(width: 30, height: 30)"
        XCTAssertNotEqual(try shot(box(".body(.soft)", content)), try shot(box(".body(.soft)")))
        for kind in ["cloth", "fluid"] { XCTAssertEqual(try shot(box(".body(.\(kind), pinned: true)", content)), try shot(box(".body(.\(kind), pinned: true)")), kind) }
    }

    func testASoftBodyFallsAndIsHitDraggedAndLeftToRest() throws {
        let screen = try open("""
        Physics(gravity: [0, 900]) {
            Circle().frame(width: 80, height: 80).background("#ff0000").offset(x: 40, y: 20).body(.soft, drag: true).id("it")
        }.frame(width: 320, height: 480)
        """)
        let start = try center(screen, "it"), it = try element(screen, "it")
        run(screen, 12)
        let end = try center(screen, "it")
        XCTAssertGreaterThan(end.y, start.y + 200)
        XCTAssertTrue(screen.hit(end) { $0 === it }?.element === it)
        XCTAssertNil(screen.hit(start) { $0 === it })
        XCTAssertEqual(try stats(screen).running, false)
        screen.down(end, button: 0, clicks: 1, modifiers: 0)
        for i in 1...20 {
            screen.move(CGPoint(x: end.x + Double(i) * 6, y: end.y - Double(i) * 3), held: true)
            run(screen, 1.0 / 60)
        }
        run(screen, 1)
        XCTAssertGreaterThan(try center(screen, "it").x, end.x + 60)
        screen.up(CGPoint(x: end.x + 120, y: end.y - 60), button: 0, clicks: 1, modifiers: 0)
        run(screen, 12)
        XCTAssertEqual(try stats(screen).running, false)
    }

    func testAScrolledBodyOnASpringLagsBehind() throws {
        let screen = try open("""
        ScrollView {
            VStack(spacing: 0) {
                Physics(gravity: [0, 0], inertia: 1) {
                    Rect().frame(width: 40, height: 40).offset(x: 20, y: 200).body(.dynamic).joint(kind: .spring, hertz: 3).id("row")
                }.frame(width: 320, height: 480)
                Rect().frame(width: 320, height: 600)
            }
        }.frame(width: 320, height: 480)
        """)
        run(screen, 1)
        XCTAssertFalse(moves(screen))
        XCTAssertEqual(try center(screen, "row").y, 220, accuracy: 0.01)
        XCTAssertTrue(screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -30, precise: true))
        screen.frame(size, scale: 1, time: time)
        XCTAssertEqual(try center(screen, "row").y, 220, accuracy: 0.5)
        XCTAssertTrue(moves(screen))
        run(screen, 6)
        XCTAssertEqual(try center(screen, "row").y, 190, accuracy: 0.5)
    }

    func testThePictureFollowsTheBody() throws {
        let source = """
        import p2d
        on place(x, y, angle) { p2d.place("bar", x, y, angle) }
        Physics(gravity: [0, 0]) {
            Rect().fill("#ff0000").frame(width: 60, height: 20).offset(x: 20, y: 20).body(.dynamic).id("bar")
        }.frame(width: 320, height: 480)
        """
        func place(_ x: Double, _ y: Double, _ angle: Double) -> (Screen) -> Void {
            { _ = $0.runtime.handle("place", [.double(x), .double(y), .double(angle)]) }
        }
        let start = try shot(source)
        XCTAssertEqual(try shot(source, place(50, 30, 0)), start)
        let unmoved = source.replacingOccurrences(of: ".offset(x: 20, y: 20)", with: "")
        XCTAssertEqual(try shot(unmoved, place(50, 30, 0)), start)
        XCTAssertNotEqual(try shot(unmoved), start)
        XCTAssertEqual(Set([start, try shot(source, place(200, 300, 0)), try shot(source, place(200, 300, 90)), try shot(source, place(200, 300, 30))]).count, 4)
    }

    func testADragCarriesTheCardAndAReleaseThrowsIt() throws {
        let screen = try open(Self.example)
        screen.down(CGPoint(x: 105, y: 63), button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(screen.painter.pressed)
        for i in 1...10 {
            screen.move(CGPoint(x: 105 + Double(i) * 10, y: 63), held: true)
            run(screen, 1.0 / 60)
        }
        let held = try center(screen, "a")
        XCTAssertGreaterThan(held.x, 150)
        XCTAssertLessThan(held.y, 110)
        screen.up(CGPoint(x: 205, y: 63), button: 0, clicks: 1, modifiers: 0)
        run(screen, 0.1)
        XCTAssertGreaterThan(try center(screen, "a").x, held.x + 10)
        XCTAssertGreaterThan(try center(screen, "a").y, held.y + 3)
        run(screen, 8)
        XCTAssertFalse(moves(screen))
        screen.down(try center(screen, "a"), button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(moves(screen))
        screen.move(try center(screen, "a"), held: false)
        XCTAssertEqual(try stats(screen).held, false)
    }

    func testPauseHoldsTheWorldWithoutFrames() throws {
        let screen = try open(Self.example)
        run(screen, 0.2)
        set(screen, "still", .bool(true))
        let place = try center(screen, "a")
        XCTAssertFalse(moves(screen))
        run(screen, 1)
        XCTAssertEqual(try center(screen, "a"), place)
        set(screen, "still", .bool(false))
        run(screen, 0.1)
        XCTAssertGreaterThan(try center(screen, "a").y, place.y + 20)
    }

    func testRemovalAndResizing() throws {
        let screen = try open(Self.example)
        run(screen, 5)
        XCTAssertEqual(try stats(screen).bodies, 3)
        XCTAssertLessThanOrEqual(try center(screen, "a").y, 480)
        set(screen, "x", .int(250))
        XCTAssertEqual(try center(screen, "post").x, 272, accuracy: 0.01)
        run(screen, 5)
        XCTAssertGreaterThan(try center(screen, "a").y, 480 - 87)
        XCTAssertLessThan(try center(screen, "a").y, 480 - 42)
        XCTAssertFalse(moves(screen))
        set(screen, "height", .int(900))
        run(screen, 5)
        XCTAssertGreaterThan(try center(screen, "a").y, 900 - 87)
        set(screen, "shown", .bool(false))
        XCTAssertEqual(try stats(screen).bodies, 0)
        XCTAssertFalse(moves(screen))
        set(screen, "shown", .bool(true))
        XCTAssertEqual(try stats(screen).bodies, 3)
        XCTAssertEqual(try center(screen, "a").y, 63, accuracy: 0.001)
    }

    func testBrokenBodiesAreGoneUntilAReset() throws {
        let screen = try open("""
        import p2d
        on resetWorld() { p2d.reset() }
        Physics(gravity: [0, 1000]) {
            Rect().fill("red").frame(width: 32, height: 32).offset(x: 40, y: 20).body(.breakable, breakImpulse: 0.005).id("fragile")
        }.frame(width: 320, height: 480)
        """)
        let fragile = try element(screen, "fragile"), start = CGPoint(x: 56, y: 36)
        run(screen, 2)
        XCTAssertNil(screen.hit(start) { $0 === fragile })
        XCTAssertEqual(screen.painter.bodies?.hides(fragile), true)
        _ = screen.runtime.handle("resetWorld", [])
        screen.frame(size, scale: 1, time: time)
        XCTAssertTrue(screen.hit(start) { $0 === fragile }?.element === fragile)
    }

    func testValuesAndActionsReachTheDocument() throws {
        let screen = try open("""
        import p2d
        state ball = [0, 0] from p2d.position("ball", 0)
        state under = ""
        VStack(spacing: 0, align: .leading) {
            Physics(gravity: [0, 0]) {
                Circle().frame(width: 40, height: 40).offset(x: 20, y: 20).body(.dynamic).id("ball")
            }.frame(width: 320, height: 400)
            Button("Go") {
                p2d.velocity("ball", 100, 0)
                under = p2d.pointQuery(40, 40) ?? "none"
            }.frame(width: 320, height: 40).id("go")
        }.frame(width: 320, height: 480)
        """)
        run(screen, 1)
        XCTAssertFalse(moves(screen))
        screen.click(try center(screen, "go"))
        XCTAssertEqual(screen.runtime.value(of: "under"), .string("ball"))
        run(screen, 0.5)
        XCTAssertEqual(screen.runtime.value(of: "ball")?.asList?.first?.asDouble ?? 0, 90, accuracy: 3)
        XCTAssertEqual(try center(screen, "ball").x, 90, accuracy: 3)
    }

    func testStrangeArgumentsKeepThePlacesFinite() throws {
        let strange: [Value] = [.double(.nan), .double(.infinity), .double(1e300), .double(-1e300), .double(1e-300), .string("x"), .null, .bool(true), .list([.double(1e300), .double(.nan)])]
        for value in strange {
            let screen = try open("""
            state v = 0
            Physics(gravity: [v, v], scale: v, hz: v, substeps: v, seed: v, maxBodies: 5, timeScale: v, inertia: v, world: v, fields: v) {
                Rect().frame(width: 30, height: 30).offset(x: 40, y: 40).body(.dynamic, density: v, friction: v, restitution: v, velocity: [v, v], spin: v, drag: true).id("a")
                Rect().frame(width: 30, height: 30).offset(x: 90, y: 90).body(.dynamic, shape: v, radius: v, gravityScale: v).joint(to: "a", length: v, hertz: v).id("b")
            }.frame(width: 320, height: 480)
            """)
            set(screen, "v", value)
            run(screen, 0.3)
            for id in ["a", "b"] {
                let pose = screen.window(try element(screen, id))
                XCTAssertTrue(pose.tx.isFinite && pose.ty.isFinite && pose.a.isFinite, "\(value) \(id)")
            }
        }
    }

    func testTheSameDocumentGivesTheSamePlaces() throws {
        func places() throws -> [CGPoint] {
            let screen = try open(Self.example)
            _ = screen.runtime.handle("shake", [])
            var out: [CGPoint] = []
            for _ in 0..<60 {
                run(screen, 1.0 / 60)
                out.append(try center(screen, "a"))
            }
            return out
        }
        XCTAssertEqual(try places(), try places())
    }

    func testSeveralContainersFallOnTheirOwn() throws {
        let screen = try open("""
        import p2d
        HStack(spacing: 0) {
            Physics(gravity: [0, 1000]) { Rect().frame(width: 20, height: 20).body(.dynamic, drag: true).id("left") }.frame(width: 160, height: 480)
            Physics(gravity: [0, 0]) { Rect().frame(width: 20, height: 20).body(.dynamic, drag: true).id("right") }.frame(width: 160, height: 480)
        }.frame(width: 320, height: 480)
        """)
        run(screen, 0.4)
        XCTAssertEqual(try stats(screen).worlds, 2)
        XCTAssertGreaterThan(try center(screen, "left").y, 60)
        XCTAssertEqual(try center(screen, "right").y, 10, accuracy: 0.001)
        screen.down(CGPoint(x: 170, y: 10), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 250, y: 200), held: true)
        run(screen, 0.5)
        screen.up(CGPoint(x: 250, y: 200), button: 0, clicks: 1, modifiers: 0)
        XCTAssertGreaterThan(try center(screen, "right").y, 100)
    }

    func testACancelledPressRunsNoTapAndNoDrop() throws {
        let screen = try open("""
        state taps = 0
        state drops = 0
        on drop(id, x, y, vx, vy) { drops += 1 }
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 80, height: 40).onTap { taps += 1 }.offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
        }.frame(width: 320, height: 480)
        """)
        let start = try center(screen, "card")
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try stats(screen).held, true)
        screen.settlePress()
        XCTAssertEqual(try stats(screen).held, false)
        screen.up(start, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(0))
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: start.x + 60, y: start.y), held: true)
        run(screen, 0.1)
        screen.settlePress()
        XCTAssertEqual(screen.runtime.value(of: "drops"), .int(0))
        XCTAssertEqual(try stats(screen).held, false)
    }

    func testFieldsAndPressHandlersWorkOnADraggableBody() throws {
        let screen = try open("""
        state query = ""
        state presses = []
        Physics(gravity: [0, 0]) {
            VStack(spacing: 0) {
                SearchField("Search", text: $query).frame(width: 160, height: 30).id("search")
                Rect().frame(width: 160, height: 40).onPress { presses = presses + [pressed] }.id("handle")
            }.offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
        }.frame(width: 320, height: 480)
        """)
        let search = try center(screen, "search")
        screen.down(search, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try stats(screen).held, false)
        screen.up(search, button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(try element(screen, "search") === screen.painter.field?.element)
        let handle = try center(screen, "handle")
        screen.down(handle, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try stats(screen).held, true)
        XCTAssertEqual(screen.runtime.value(of: "presses"), .list([.bool(true)]))
        screen.up(handle, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.runtime.value(of: "presses"), .list([.bool(true), .bool(false)]))
    }

    func testABodyUnderAnotherViewDoesNotTakeThePress() throws {
        let screen = try open("""
        state taps = 0
        state background = 0
        on tap(x, y) { background += 1 }
        ZStack(align: .topLeading) {
            Rect().fill("#222222").frame(width: 320, height: 480)
            Physics(gravity: [0, 0]) {
                Rect().frame(width: 120, height: 60).offset(x: 20, y: 20).body(.dynamic, drag: true).id("card")
            }.frame(width: 320, height: 480)
            Button("Go") { taps += 1 }.frame(width: 60, height: 30).offset(x: 30, y: 30).id("go")
        }.frame(width: 320, height: 480)
        """)
        let go = try center(screen, "go")
        screen.down(go, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try stats(screen).held, false)
        screen.up(go, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(1))
        screen.down(CGPoint(x: 120, y: 60), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try stats(screen).held, true)
        screen.up(CGPoint(x: 120, y: 60), button: 0, clicks: 1, modifiers: 0)
        screen.click(CGPoint(x: 250, y: 300))
        XCTAssertEqual(screen.runtime.value(of: "background"), .int(1))
    }

    func testAContainerShownAgainDoesNotJumpByTheScrollItMissed() throws {
        let screen = try open("""
        state shown = true
        ScrollView {
            VStack(spacing: 0) {
                VStack(spacing: 0) {
                    if shown {
                        Physics(gravity: [0, 0], inertia: 1) {
                            Rect().frame(width: 40, height: 40).offset(x: 20, y: 200).body(.dynamic).joint(kind: .spring, hertz: 3).id("row")
                        }.frame(width: 320, height: 480)
                    }
                }.frame(width: 320, height: 480)
                Rect().frame(width: 320, height: 600)
            }
        }.frame(width: 320, height: 480)
        """)
        run(screen, 1)
        XCTAssertTrue(screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -30, precise: true))
        run(screen, 6)
        set(screen, "shown", .bool(false))
        XCTAssertTrue(screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -30, precise: true))
        run(screen, 1)
        set(screen, "shown", .bool(true))
        XCTAssertEqual(try center(screen, "row").y, 160, accuracy: 0.5)
    }

    func testTheWorldSyncsOnlyAfterAChange() throws {
        let screen = try open("""
        state x = 0
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 20, height: 20).offset(x: x, y: 20).body(.static).id("post")
        }
        """)
        screen.frame(size, scale: 1, time: 0)
        screen.physicsSimulation?.stats.worlds = 99
        let initial = try stats(screen).updates
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(try stats(screen).updates, initial)
        set(screen, "x", .int(40))
        XCTAssertNotEqual(try stats(screen).updates, initial)
        XCTAssertEqual(try stats(screen).worlds, 1)
        XCTAssertEqual(try center(screen, "post").x, 50, accuracy: 0.001)
        screen.physicsSimulation?.stats.worlds = 99
        let changed = try stats(screen).updates
        screen.frame(CGSize(width: 400, height: 500), scale: 1, time: 0)
        XCTAssertNotEqual(try stats(screen).updates, changed)
        XCTAssertEqual(try stats(screen).worlds, 1)
    }

    private let fragile = "Rect().fill(\"#ff0000\").frame(width: 32, height: 32).offset(x: 40, y: 20).body(.breakable, breakImpulse: 0.005)"
    private let pane = "ZStack { Rect().frame(width: 8, height: 8) }.frame(width: 60, height: 40).glass(radius: 10)"

    private func shattered(_ children: String, _ style: String) throws -> Data {
        try shot("Physics(gravity: [0, 1000]) { \(children) }.frame(width: 320, height: 480)\(style)") { screen in
            screen.painter.glass.keyWindow = { true }
            run(screen, 2)
        }
    }

    func testABrokenBodyCoversNoGlass() throws {
        let panes = "\(pane).offset(x: 200, y: 200)\n\(pane).offset(x: 40, y: 20)"
        let group = ".glassGroup(spacing: 0)"
        let alone = try shattered(panes, group)
        XCTAssertNotEqual(alone, try shattered("", group))
        XCTAssertEqual(try shattered("\(pane).offset(x: 200, y: 200)\n\(fragile)\n\(pane).offset(x: 40, y: 20)", group), alone)
    }

    func testABrokenBodyCutsNoHoleInDust() throws {
        let post = "Rect().frame(width: 20, height: 20).offset(x: 200, y: 200)"
        let dust = ".particles(style: \"spoiler\", revealed: false)"
        XCTAssertEqual(try shattered("\(fragile)\n\(post)", dust), try shattered(post, dust))
    }

    func testAGameGoesOnWhenItsWindowComesBack() throws {
        DesktopStage.install()
        defer {
            LoomView.makeSurface = nil
            LoomHostMotion.onNeedsFrame = nil
        }
        let view = LoomView(document: try LoomCompiler.compile("""
        Physics(continuous: true, gravity: [0, 0], bounds: true) {
            Circle().frame(width: 20, height: 20).offset(x: 40, y: 40).body(.dynamic, velocity: [60, 0]).id("ball")
        }.frame(width: 320, height: 480)
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .user, rendersInitially: false)
        view.effectBudget = .pluginGame
        let screen = try XCTUnwrap(view.surface as? Screen)
        var isKey = false
        screen.painter.glass.keyWindow = { isKey }
        screen.clock.uptime = { 0 }
        view.updateNow()
        run(screen, 0.1)
        for shown in [false, true, false, true] {
            isKey = shown
            run(screen, 0.2)
            XCTAssertEqual(try stats(screen).running, shown)
        }
    }

    func testADocumentWithoutPhysicsHasNoWorld() throws {
        let screen = try open("VStack { Text(\"a\") Rect().frame(width: 10, height: 10) }")
        XCTAssertNil(screen.physicsSimulation)
        XCTAssertNil(screen.painter.bodies)
        XCTAssertFalse(moves(screen))
    }
}

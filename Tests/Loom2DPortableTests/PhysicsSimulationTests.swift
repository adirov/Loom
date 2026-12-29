import Foundation
import LoomCore
import LoomGame
import LoomGeometry
import LoomSIMD
import LoomUI
import XCTest
@testable import Loom2D

final class PhysicsSimulationTests: XCTestCase {
    private typealias Host = PhysicsHost

    private func record(_ pairs: (String, Value)...) -> Value { .record(LoomRecord(pairs: pairs)) }

    private func element(_ source: String) throws -> Element {
        try XCTUnwrap(Host("Physics { \(source).id(\"it\") }.frame(width: 400, height: 600)").element(withId: "it"))
    }

    func testASoundIsHeardWhereTheCameraShowsItsBody() throws {
        let host = try Host("""
        VStack { Physics(bounds: false, camera: .fixed(at: [600, 50])) {
            Rectangle().frame(width: 10, height: 10).offset(x: 595, y: 45).body(.static).id("bell")
            Rectangle().frame(width: 10, height: 10).offset(x: 615, y: 65).id("lamp")
        }.frame(width: 200, height: 100) }
        """)
        host.run(0.1)
        let origin = LoomFocusTraversal.absoluteFrame(try XCTUnwrap(host.physics.container)).origin
        for (id, x, y) in [("bell", 100.0, 50.0), ("lamp", 120.0, 70.0)] {
            let element = try XCTUnwrap(host.element(withId: id))
            XCTAssertTrue(host.physics.spatialContains(element), id)
            let position = try XCTUnwrap(host.physics.spatialPosition(of: element), id)
            XCTAssertEqual(Double(position.x), Double(origin.x) + x, accuracy: 0.6, id)
            XCTAssertEqual(Double(position.y), Double(origin.y) + y, accuracy: 0.6, id)
        }
    }

    private func assertBodiesMatchThePage(_ host: Host, _ message: String) throws {
        let physics = host.physics, container = try XCTUnwrap(physics.container)
        var count = 0
        func check(_ e: Element, _ origin: CGPoint) {
            for child in e.children {
                let corner = CGPoint(x: origin.x + child.frame.minX, y: origin.y + child.frame.minY)
                guard child.style.body != .null else {
                    check(child, corner)
                    continue
                }
                guard !child.style.hidden else { continue }
                count += 1
                guard let i = physics.index[ObjectIdentifier(child)], physics.bodies.indices.contains(i) else { return XCTFail("\(message): no body for \(child.style.id)") }
                let body = physics.bodies[i], place = CGPoint(x: origin.x + child.frame.midX + child.style.offsetX, y: origin.y + child.frame.midY + child.style.offsetY)
                XCTAssertTrue(body.element === child, message)
                XCTAssertEqual(body.spec, child.style.body, message)
                XCTAssertEqual(body.size, child.frame.size, message)
                XCTAssertEqual(body.joint, child.style.joint, message)
                XCTAssertEqual(body.layoutStart, place, message)
                XCTAssertEqual(physics.byBody[body.id], i, message)
                if physics.world.bodyType(body.id) == .static {
                    XCTAssertEqual(physics.world.position(body.id), V2(Float(place.x), Float(place.y)) / physics.config.scale, "\(message): \(child.style.id)")
                }
            }
        }
        check(container, .zero)
        XCTAssertEqual(physics.bodies.count, count, message)
        XCTAssertEqual(physics.index.count, count, message)
    }

    func testBodiesFollowEveryChangeOfThePage() throws {
        let host = try Host("""
        state n = 12
        state shift = 0
        state wide = 20
        state pick = 0
        state hide = -1
        state kind = 0
        state group = 1
        state pad = 0
        state deep = false
        state link = false
        state first = 0
        state soft = false
        VStack(spacing: 0) {
            Rectangle().frame(width: 10, height: 10 + pad)
            Physics(gravity: [0, 900], bounds: true) {
                for i in range(n) key i + first {
                    if i % 5 == 4 && deep {
                        ZStack { Rectangle().frame(width: wide, height: 18).body(.dynamic).id("b\\(i)") }.frame(width: 60, height: 40).offset(x: 20 + i * 22, y: 30)
                    } else {
                        Rectangle().frame(width: i == pick ? wide : 20, height: 18 + i % 4 * 5)
                            .offset(x: 20 + i * 22 + (i == pick ? shift : 0), y: 40 + (i % 3) * 50 + pad)
                            .body(i % 4 == 0 ? (kind == 1 ? .dynamic : .static) : i % 4 == 1 ? (kind == 2 ? .static : .kinematic) : .dynamic, category: i == pick ? group : 1)
                            .hidden(i == hide).id("b\\(i)")
                    }
                }
                if link { Rectangle().frame(width: 12, height: 12).offset(x: 200, y: 20).body(.dynamic).joint(.rope, to: "b2", length: 80).id("tail") }
            }.frame(width: 390, height: 320 + pad)
        }
        """)
        var state: UInt64 = 5
        func random(_ n: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(n))
        }
        let edits: [(String, () -> Value)] = [
            ("n", { .int(random(17)) }), ("shift", { .int(random(60) - 30) }), ("wide", { .int(8 + random(40)) }), ("pick", { .int(random(14)) }),
            ("hide", { .int(random(16) - 2) }), ("kind", { .int(random(3)) }), ("group", { .int(1 + random(3)) }), ("pad", { .int(random(3) * 7) }),
            ("deep", { .bool(random(2) == 0) }), ("link", { .bool(random(2) == 0) }), ("first", { .int(random(4)) }),
        ]
        for step in 0..<400 {
            let (name, value) = edits[random(edits.count)]
            host.runtime.set(name, value())
            if random(3) == 0 { host.physics.perform("p2d.place", [.string("b\(random(12))"), .int(random(300)), .int(random(300))]) }
            if random(4) == 0 { host.run(1 / 60) } else { host.update() }
            try assertBodiesMatchThePage(host, "step \(step), \(name)")
        }
    }

    func testBodiesMoveWithTheirViewsWhenTheDirectionChanges() throws {
        let host = try Host("""
        VStack {
            Physics(gravity: [0, 0], alignment: .top) {
                Rectangle().frame(width: 100, height: 20).offset(x: 60, y: 200).body(.static).id("wall")
                Rectangle().frame(width: 100, height: 20).offset(x: 60, y: 240).body(.kinematic).id("lift")
            }.frame(width: 300, height: 300)
        }
        """)
        XCTAssertEqual([try host.place("wall").x, try host.place("lift").x], [210, 210])
        host.session.engine.rightToLeft = true
        host.runtime.root.invalidateSubtreeLayout()
        host.update()
        XCTAssertEqual([try host.place("wall").x, try host.place("lift").x], [90, 90])
        try assertBodiesMatchThePage(host, "right to left")
    }

    func testABodyGetsTheNewSizeThatItsParentGivesIt() throws {
        let host = try Host("""
        state inset = 0
        Physics(gravity: [0, 0]) {
            ZStack { Rectangle().frame(maxWidth: 1000, height: 20).body(.static).id("bar") }.padding(horizontal: inset).frame(width: 200, height: 40)
        }.frame(width: 400, height: 300)
        """)
        let place = try host.place("bar")
        XCTAssertEqual(host.physics.bodies.map(\.size.width), [200])
        host.set("inset", .int(30))
        XCTAssertEqual(host.physics.bodies.map(\.size.width), [140])
        XCTAssertEqual(try host.place("bar"), place)
    }

    func testAnUnchangedBodyIsNotComparedAgain() throws {
        let host = try Host("""
        state tail = 0
        Physics(gravity: [0, 0]) {
            Rectangle().frame(width: 10, height: 10).offset(x: 20, y: 20).body(.dynamic).id("still")
            Rectangle().frame(width: 10, height: 10).offset(x: 60 + tail, y: 20).body(.dynamic).id("other")
        }.frame(width: 400, height: 300)
        """)
        host.physics.bodies[0].joint = .int(1)
        host.physics.bodies[1].joint = .int(1)
        host.set("tail", .int(5))
        XCTAssertEqual(host.physics.bodies.map(\.joint), [.int(1), .null])
    }

    func testAKinematicBodyAndAJointFollowTheirViews() throws {
        let host = try Host("""
        state x = 0
        state holder = "lift"
        Physics(gravity: [0, 0]) {
            Rectangle().frame(width: 20, height: 20).offset(x: 40 + x, y: 100).body(.kinematic).id("lift")
            Rectangle().frame(width: 20, height: 20).offset(x: 40, y: 200).body(.static).id("floor")
            Rectangle().frame(width: 10, height: 10).offset(x: 200, y: 100).body(.dynamic).joint(.rope, to: holder, length: 60).id("load")
        }.frame(width: 400, height: 300)
        """)
        let bodies = host.physics.bodies.map(\.id)
        XCTAssertEqual(host.physics.records.map(\.target), [bodies[0]])
        host.set("x", .int(70))
        XCTAssertEqual(try host.place("lift"), CGPoint(x: 120, y: 110))
        host.set("holder", .string("floor"))
        XCTAssertEqual(host.physics.bodies.map(\.id), bodies)
        XCTAssertEqual(host.physics.records.map(\.target), [bodies[1]])
    }

    func testTheFirstOfTwoBodiesWithOneIdAnswersAlsoAfterARename() throws {
        let host = try Host("""
        state name = "one"
        Physics(gravity: [0, 0]) {
            Rectangle().frame(width: 10, height: 10).offset(x: 20, y: 20).body(.dynamic).id(name)
            Rectangle().frame(width: 10, height: 10).offset(x: 120, y: 20).body(.dynamic).id("two")
            Rectangle().frame(width: 10, height: 10).offset(x: 220, y: 20).body(.dynamic).id("two")
        }.frame(width: 400, height: 300)
        """)
        XCTAssertEqual(host.physics.body(named: "two"), 1)
        XCTAssertNil(host.physics.body(named: "three"))
        host.set("name", .string("two"))
        XCTAssertEqual(host.physics.body(named: "two"), 0)
        XCTAssertNil(host.physics.body(named: "one"))
        host.physics.perform("p2d.velocity", [.string("two"), .int(60), .int(0)])
        host.run(0.5)
        XCTAssertEqual(host.physics.bodies.map { host.physics.world.linearVelocity($0.id).x > 0 }, [true, false, false])
    }

    func testContainerArgumentsStayInTheirRanges() {
        let wild = P2Configuration(record(("scale", .double(0)), ("gravity", .list([.double(.nan), .double(1e30)])), ("substeps", .double(1e30)), ("hz", .double(-4)),
                                          ("seed", .double(-1e300)), ("maxBodies", .double(1e18)), ("inertia", .double(7)), ("bounds", .bool(false)), ("paused", .bool(true))), trust: .app, budget: nil)
        XCTAssertEqual(wild.scale, 50)
        XCTAssertEqual(wild.gravity, V2(0, 1e6))
        XCTAssertEqual(wild.substeps, 8)
        XCTAssertEqual(wild.hz, 30)
        XCTAssertEqual(wild.seed, 9_007_199_254_740_991)
        XCTAssertEqual(wild.maxBodies, 4000)
        XCTAssertEqual(wild.inertia, 1)
        XCTAssertFalse(wild.bounds)
        XCTAssertTrue(wild.paused)
        let bad = P2Configuration(record(("scale", .double(.nan)), ("substeps", .double(.infinity)), ("hz", .double(.nan)), ("seed", .double(.nan)), ("maxBodies", .double(.nan)), ("gravity", .string("down"))), trust: .app, budget: nil)
        XCTAssertEqual(bad, P2Configuration())
    }

    func testTrustAndBudgetLimitTheContainer() {
        let wanted = record(("maxBodies", .int(4000)), ("hz", .int(240)), ("substeps", .int(8)), ("continuous", .bool(true)))
        XCTAssertEqual(P2Configuration(wanted, trust: .untrusted, budget: nil).maxBodies, 200)
        XCTAssertEqual(P2Configuration(wanted, trust: .user, budget: nil).maxBodies, 1000)
        XCTAssertFalse(P2Configuration(wanted, trust: .app, budget: nil).continuous)
        let run = P2Configuration(wanted, trust: .untrusted, budget: .plugin)
        XCTAssertEqual([Double(run.maxBodies), run.displayHz, Double(run.hz), Double(run.substeps)], [200, 60, 120, 4])
        let game = P2Configuration(wanted, trust: .user, budget: .pluginGame)
        XCTAssertTrue(game.continuous)
        XCTAssertEqual([Double(game.maxBodies), game.displayHz, Double(game.hz)], [320, 60, 60])
    }

    func testBodyArgumentsStayInTheirRanges() throws {
        let e = try element("Rect().frame(width: 40, height: 20)")
        func plan(_ pairs: (String, Value)...) -> P2BodyPlan { P2BodyPlan(e, LoomRecord(pairs: pairs), at: CGPoint(x: 100, y: 50), scale: 50, bits: { _ in nil }) }
        let wild = plan(("density", .double(1e30)), ("friction", .double(-1)), ("restitution", .double(9)), ("velocity", .list([.double(1e30), .double(.nan)])), ("spin", .double(1e9)), ("linearDamping", .double(.nan)))
        XCTAssertEqual(wild.type, .dynamic)
        XCTAssertEqual(wild.shape.density, 1000)
        XCTAssertEqual(wild.shape.friction, 0)
        XCTAssertEqual(wild.shape.restitution, 1.5)
        XCTAssertEqual(wild.body.linearVelocity, V2(400, 0))
        XCTAssertEqual(wild.body.angularVelocity, 7200 * .pi / 180, accuracy: 1e-3)
        XCTAssertEqual(wild.body.linearDamping, 0)
        XCTAssertEqual(wild.body.position, V2(2, 1))
        let ice = plan(("material", .string("ice")), ("friction", .double(0.5)))
        XCTAssertEqual([ice.shape.density, ice.shape.friction, ice.shape.restitution], [0.92, 0.5, 0.08])
        XCTAssertTrue(plan(("type", .string("sensor"))).shape.sensor)
        XCTAssertEqual(plan(("type", .string("breakable"))).breakImpulse, 1)
        XCTAssertFalse(plan(("oneWay", .bool(true))).shape.oneWay)
        XCTAssertTrue(plan(("type", .string("static")), ("oneWay", .bool(true))).shape.oneWay)
        XCTAssertEqual(plan(("collide", .bool(false))).shape.maskBits, 0)
        XCTAssertTrue(plan(("type", .string("platformer"))).body.fixedRotation)
    }

    func testShapesComeFromFramesAndCorners() throws {
        func shape(_ source: String, _ pairs: (String, Value)...) throws -> P2Geometry { P2BodyPlan.geometry(try element(source), LoomRecord(pairs: pairs), scale: 10) }
        guard case let .circle(_, radius) = try shape("Circle().frame(width: 40, height: 60)") else { return XCTFail("circle") }
        XCTAssertEqual(radius, 2)
        guard case let .box(w, h, _, _, rounding) = try shape("Rect().frame(width: 40, height: 20)") else { return XCTFail("box") }
        XCTAssertEqual([w, h, rounding], [2, 1, 0])
        guard case let .box(rw, rh, _, _, corner) = try shape("Rect().frame(width: 40, height: 20).cornerRadius(5)") else { return XCTFail("rounded") }
        XCTAssertEqual([rw, rh, corner], [1.5, 0.5, 0.5])
        guard case let .capsule(a, b, thickness) = try shape("Rect().frame(width: 20, height: 60)", ("shape", .string("capsule"))) else { return XCTFail("capsule") }
        XCTAssertEqual([a.y, b.y, thickness], [-2, 2, 1])
        guard case let .circle(_, least) = try shape("Rect().frame(width: 20, height: 60)", ("shape", .string("circle")), ("radius", .double(-5))) else { return XCTFail("radius") }
        XCTAssertEqual(least, 0.001)
    }

    func testTheClockStepsAtItsRateAndDropsWhatIsLate() throws {
        let host = try Host("Physics(gravity: [0, 0], hz: 60) { Rect().frame(width: 20, height: 20).offset(x: 50, y: 50).body(.dynamic, velocity: [60, 0]).id(\"a\") }.frame(width: 400, height: 600)")
        host.physics.tick(1.0 / 120)
        XCTAssertEqual(host.physics.stats.steps, 0)
        host.physics.tick(1.0 / 120)
        XCTAssertEqual(host.physics.stats.steps, 1)
        host.physics.tick(5)
        XCTAssertEqual(host.physics.stats.steps, 5)
        host.physics.tick(.nan)
        host.physics.tick(-1)
        XCTAssertEqual(host.physics.stats.steps, 5)
        let slow = try Host("Physics(gravity: [0, 0], hz: 60, timeScale: 0.5) { Rect().frame(width: 20, height: 20).body(.dynamic, velocity: [60, 0]) }.frame(width: 400, height: 600)")
        slow.run(1)
        XCTAssertEqual(slow.physics.stats.steps, 30)
    }

    func testEventsAreCappedAndKeepTheirOrder() throws {
        let host = try Host("""
        on collide(a, b, speed) {}
        on physicsContactBegin(a, b, impulse) {}
        on settle() {}
        on physicsSleep(id) {}
        Physics(bounds: false) {
            for i in range(20) key i { Rect().frame(width: 10, height: 10).offset(x: i * 20, y: 80).body(.dynamic).id("r\\(i)") }
            Rect().frame(width: 400, height: 20).offset(x: 0, y: 100).body(.static).id("floor")
        }.frame(width: 400, height: 600)
        """)
        while host.events.isEmpty, host.now < 2 { host.run(1.0 / 60) }
        let first = host.events
        XCTAssertEqual(first.filter { $0.hasPrefix("collide") }.count, 16)
        XCTAssertEqual(first.filter { $0.hasPrefix("physicsContactBegin") }.count, 16)
        XCTAssertTrue(first.prefix(16).allSatisfy { $0.hasPrefix("collide") })
        host.events = []
        host.run(3)
        XCTAssertEqual(host.events.last, "settle")
        XCTAssertTrue(host.frames.isEmpty)
        XCTAssertFalse(host.physics.stats.running)
    }

    func testThePointerDragsThrowsAndReports() throws {
        let host = try Host("""
        on drag(id, x, y) {}
        on drop(id, x, y, vx, vy) {}
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 40, height: 40).offset(x: 80, y: 80).body(.dynamic, drag: true).id("card")
            Rect().frame(width: 40, height: 40).offset(x: 300, y: 80).body(.dynamic).id("other")
        }.frame(width: 400, height: 600)
        """)
        XCTAssertTrue(host.physics.pointerDown(at: CGPoint(x: 100, y: 96)))
        XCTAssertTrue(host.physics.holdsPointer)
        for i in 1...12 {
            XCTAssertTrue(host.physics.pointerDragged(to: CGPoint(x: 100 + i * 8, y: 96)))
            host.run(1.0 / 60)
        }
        XCTAssertGreaterThan(try host.place("card").x, 150)
        XCTAssertTrue(host.physics.pointerUp(at: CGPoint(x: 196, y: 96)))
        XCTAssertFalse(host.physics.holdsPointer)
        XCTAssertEqual(host.events.first, "drag card 108.0 96.0")
        XCTAssertTrue(host.events.last?.hasPrefix("drop card 196.0 96.0") == true)
        let released = try host.place("card").x
        host.run(0.2)
        XCTAssertGreaterThan(try host.place("card").x, released + 30)
        XCTAssertFalse(host.physics.pointerDragged(to: .zero))
        XCTAssertFalse(host.physics.pointerUp(at: .zero))
        XCTAssertFalse(host.physics.pointerDown(at: CGPoint(x: 500, y: 100)))
    }

    func testAnUntrustedDocumentGetsItsLimits() throws {
        let host = try Host("""
        Physics(gravity: [0, 0]) {
            for i in range(300) key i { Rect().frame(width: 4, height: 4).offset(x: (i % 60) * 6, y: (i / 60) * 6).body(.dynamic).joint(kind: .spring) }
        }.frame(width: 400, height: 600)
        """, trust: .untrusted)
        XCTAssertEqual(host.physics.bodies.count, 200)
        XCTAssertEqual(host.physics.stats.joints, 100)
        var clock: UInt64 = 0
        host.physics.uptimeNanoseconds = { clock += 5_000_000; return clock }
        host.run(29.0 / 60)
        XCTAssertFalse(host.physics.stats.paused)
        host.run(1.0 / 60)
        XCTAssertTrue(host.physics.stats.paused)
        XCTAssertTrue(host.frames.isEmpty)
    }

    func testABudgetIsSharedByTheContainers() throws {
        var budget = LoomEffectBudget.plugin
        (budget.bodies, budget.containers) = (3, 2)
        let host = try Host("VStack { for i in range(3) key i { Physics { Rect().frame(width: 9, height: 9).body(.dynamic) Rect().frame(width: 9, height: 9).body(.dynamic) }.frame(width: 90, height: 90) } }", budget: budget)
        XCTAssertEqual(host.physics.worlds.map(\.bodies.count), [2, 1])
        XCTAssertEqual(host.physics.worlds[1].stats.refusedBodies, 1)
    }

    private struct Answer: Equatable {
        var pose: LoomBodyPose?
        var broken = false
        var soft = false
    }

    private func answer(_ world: LoomPhysicsSimulation, _ e: Element) -> Answer {
        Answer(pose: world.pose(of: e), broken: world.isBroken(e), soft: world.deformable(for: e) != nil)
    }

    private func checkAnswers(_ physics: LoomPhysicsSimulation, _ elements: [Element], line: UInt = #line) {
        let followers = physics.followers
        physics.followers = []
        let own = elements.map { answer(physics, $0) }
        physics.followers = followers
        for (e, mine) in zip(elements, own) {
            let known = ([mine] + followers.map { answer($0, e) }).filter { $0 != Answer() }
            XCTAssertLessThanOrEqual(known.count, 1, e.style.id, line: line)
            let asked = Answer(pose: physics.pose(of: e), broken: physics.isBroken(e), soft: physics.deformableLook(of: e)?.element === e)
            XCTAssertEqual(asked, known.first ?? Answer(), e.style.id, line: line)
        }
    }

    func testABrokenBodyIsWholeAgainInAnotherWorld() throws {
        var budget = LoomEffectBudget.plugin
        budget.containers = 2
        let host = try Host("""
        state front = false
        state first = true
        VStack {
            if front { Physics { Rect().frame(width: 9, height: 9).body(.dynamic).id("new") }.frame(width: 90, height: 90) }
            if first { Physics { Rect().frame(width: 9, height: 9).body(.dynamic).id("old") }.frame(width: 90, height: 90) }
            Physics {
                Rect().frame(width: 9, height: 9).body(.breakable, breakImpulse: 0.00001).id("cup")
                Rect().frame(width: 9, height: 9).offset(x: 40).body(.dynamic).id("lid")
            }.frame(width: 90, height: 90)
        }
        """, budget: budget)
        let cup = try XCTUnwrap(host.element(withId: "cup")), lid = try XCTUnwrap(host.element(withId: "lid")), physics = host.physics
        XCTAssertNotNil(physics.pose(of: cup))
        host.run(1)
        XCTAssertTrue(physics.isBroken(cup))
        XCTAssertNil(physics.pose(of: cup))
        XCTAssertTrue(physics.followers[0].isBroken(cup))
        host.set("front", .bool(true))
        XCTAssertFalse(physics.isBroken(cup))
        XCTAssertNil(physics.pose(of: cup))
        checkAnswers(physics, [cup, lid, try XCTUnwrap(host.element(withId: "new")), try XCTUnwrap(host.element(withId: "old"))])
        host.set("first", .bool(false))
        XCTAssertTrue(host.element(withId: "cup") === cup)
        XCTAssertTrue(physics.bodies.contains { $0.element === cup })
        XCTAssertFalse(physics.isBroken(cup))
        XCTAssertNotNil(physics.pose(of: cup))
        checkAnswers(physics, [try XCTUnwrap(host.element(withId: "new")), cup, lid])
    }

    func testEveryBodyIsFoundInItsOwnWorldAmongMany() throws {
        let host = try Host("""
        state shown = range(20)
        VStack {
            for w in shown key w {
                Physics(gravity: [0, 100 + w * 40]) {
                    Rect().frame(width: 8, height: 8).offset(x: w).body(.dynamic, velocity: [w * 3, 0]).id("box\\(w)")
                    Rect().frame(width: 8, height: 8).offset(x: 20).body(.breakable, breakImpulse: 0.00001).id("cup\\(w)")
                    Circle().frame(width: 20, height: 20).offset(x: 40).body(.soft, particles: 8).id("soft\\(w)")
                    Rect().frame(width: 8, height: 8).id("plain\\(w)")
                }.frame(width: 90, height: 60)
            }
        }
        """)
        let physics = host.physics
        func shownElements() -> [Element] {
            var found: [Element] = []
            host.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { found.append($0) } }
            return found
        }
        var elements = shownElements()
        XCTAssertEqual(elements.count, 80)
        XCTAssertEqual(physics.stats.worlds, 16)
        for shown in [Array(0..<20), Array(3..<20), [19, 0, 5, 18, 7], [7], Array((0..<20).reversed())] {
            host.set("shown", .list(shown.map { .int($0) }))
            elements += shownElements()
            for _ in 0..<4 {
                host.run(1.0 / 12)
                checkAnswers(physics, elements)
                checkAnswers(physics, elements.reversed())
            }
        }
        var poses = 0, broken = 0
        for e in shownElements() {
            poses += physics.pose(of: e) == nil ? 0 : 1
            broken += physics.isBroken(e) ? 1 : 0
        }
        XCTAssertEqual(poses + broken, 48)
        XCTAssertGreaterThan(broken, 0)
    }

    func testTheSameStepsGiveTheSamePlaces() throws {
        func places() throws -> [CGPoint] {
            let host = try Host("""
            Physics(seed: 7) {
                for i in range(12) key i { Rect().frame(width: 20, height: 14).offset(x: 40 + i * 9, y: i * 24).rotation(i * 11).body(.dynamic, restitution: 0.4).id("b\\(i)") }
            }.frame(width: 300, height: 400)
            """)
            host.run(0.5)
            host.physics.perform("p2d.shake", [.int(900)])
            host.physics.perform("p2d.toss", [.string("b3")])
            host.run(1)
            return try (0..<12).map { try host.place("b\($0)") }
        }
        XCTAssertEqual(try places(), try places())
    }

    func testActionsQueriesAndSources() throws {
        let host = try Host("""
        import p2d
        state at = [0, 0] from p2d.position("a", 0)
        state tilt = 0 from p2d.angle("a", 0)
        state all = [:] from p2d.positions(0)
        on arrive(id) {}
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 40, height: 40).offset(x: 80, y: 80).body(.dynamic).id("a")
            Rect().frame(width: 40, height: 40).offset(x: 280, y: 80).body(.kinematic).id("lift")
        }.frame(width: 400, height: 600)
        """)
        let p = host.physics
        p.perform("p2d.velocity", [.string("a"), .int(120), .int(0)])
        p.perform("p2d.spin", [.string("a"), .int(90)])
        p.perform("p2d.glide", [.string("lift"), .int(300), .int(200), .double(0.5)])
        host.run(0.5)
        XCTAssertEqual(try host.place("a").x, 160, accuracy: 1)
        XCTAssertEqual(try host.place("lift"), CGPoint(x: 300, y: 200))
        XCTAssertEqual(host.events, ["arrive lift"])
        XCTAssertEqual(host.runtime.value(of: "at")?.asList?.first?.asDouble ?? 0, 160, accuracy: 1)
        XCTAssertEqual(host.runtime.value(of: "tilt")?.asDouble ?? 0, 44, accuracy: 1.5)
        guard case let .record(all) = host.runtime.value(of: "all") else { return XCTFail("positions") }
        XCTAssertEqual(all["lift"]?.asList?.count, 3)
        XCTAssertEqual(p.query("p2d.pointQuery", [.int(300), .int(200)]), .string("lift"))
        XCTAssertEqual(p.query("p2d.pointQuery", [.int(20), .int(500)]), .null)
        guard case let .record(ray) = p.query("p2d.raycast", [.int(300), .int(400), .int(300), .int(100)]) else { return XCTFail("raycast") }
        XCTAssertEqual(ray["id"], .string("lift"))
        XCTAssertEqual(ray["y"]?.asDouble ?? 0, 220, accuracy: 0.5)
        XCTAssertEqual(p.query("p2d.regionQuery", [.int(0), .int(0), .int(400), .int(600)]), .list([.string("a"), .string("lift")]))
        p.perform("p2d.place", [.string("a"), .int(60), .int(70), .int(30)])
        XCTAssertEqual(try host.place("a"), CGPoint(x: 60, y: 70))
        p.perform("p2d.reset", [])
        XCTAssertEqual(try host.place("a"), CGPoint(x: 100, y: 100))
        for bad: [Value] in [[], [.string("a")], [.string("a"), .double(.nan), .double(.nan)], [.string("nobody"), .int(1), .int(1)], [.null, .null, .null]] {
            for f in LoomStandardLibrary.p2d.functions where f.name != "p2d.reset" {
                p.perform(f.name, bad)
                _ = p.query(f.name, bad)
            }
        }
        host.run(0.2)
        XCTAssertTrue(try host.place("lift").x.isFinite)
    }

    func testJointsHoldFollowAndBreak() throws {
        let host = try Host("""
        state x = 100
        on physicsBreak(id, kind, amount) {}
        Physics {
            HStack(spacing: 0) {
                Rect().frame(width: x, height: 20)
                Circle().frame(width: 20, height: 20).body(.dynamic, gravityScale: 0).joint(kind: .spring, hertz: 4).id("held")
            }
            Circle().frame(width: 20, height: 20).offset(x: 250, y: 100).body(.dynamic).joint(kind: .rope, anchor: [260, 40], max: 80, links: 6).id("chain")
            Circle().frame(width: 20, height: 20).offset(x: 350, y: 100).body(.dynamic).joint(kind: .distance, anchor: [360, 60], breakImpulse: 0.0001).id("weak")
        }.frame(width: 400, height: 600)
        """)
        XCTAssertEqual(host.physics.stats.joints, 10)
        host.run(1)
        XCTAssertTrue(host.events.contains { $0.hasPrefix("physicsBreak weak joint") })
        XCTAssertEqual(host.physics.stats.joints, 9)
        XCTAssertLessThan(try host.place("chain").y, 135)
        let container = try XCTUnwrap(host.physics.container)
        XCTAssertEqual(host.physics.chainLines(in: container).first?.points.count, 7)
        host.set("x", .int(160))
        host.run(2)
        XCTAssertEqual(try host.place("held").x, 170, accuracy: 2)
    }

    func testAJointWithOneLimitIsHeldOnThatSideOnly() throws {
        let host = try Host("""
        Physics {
            Rect().frame(width: 20, height: 20).offset(x: 50, y: 100).body(.dynamic).joint(kind: .prismatic, anchor: [60, 110], axis: [0, 1], upper: 60).id("lift")
            Rect().frame(width: 20, height: 20).offset(x: 150, y: 100).body(.dynamic, gravityScale: -1).joint(kind: .prismatic, anchor: [160, 110], axis: [0, 1], lower: -40).id("float")
            Rect().frame(width: 80, height: 10).offset(x: 250, y: 100).body(.dynamic).joint(kind: .revolute, anchor: [250, 105], at: [-40, 0], upper: 30).id("flap")
            Rect().frame(width: 20, height: 20).offset(x: 200, y: 100).body(.dynamic).joint(kind: .prismatic, anchor: [210, 110], axis: [0, 1], lower: -40).id("sink")
            Rect().frame(width: 20, height: 20).offset(x: 350, y: 100).body(.dynamic, gravityScale: -1).joint(kind: .prismatic, anchor: [360, 110], axis: [0, 1], upper: 60).id("rise")
        }.frame(width: 400, height: 600)
        """)
        XCTAssertEqual(host.physics.stats.joints, 5)
        host.run(3)
        XCTAssertEqual(try host.place("lift").y, 170, accuracy: 2)
        XCTAssertEqual(try host.place("float").y, 70, accuracy: 2)
        XCTAssertEqual(try host.place("flap").y, 125, accuracy: 2)
        XCTAssertEqual(try host.place("sink").y, 590, accuracy: 2)
        XCTAssertEqual(try host.place("rise").y, 10, accuracy: 2)
    }

    func testAJointWithOneLimitTurnsFreelyPastHalfATurn() throws {
        for joint in ["motor: 90, lower: -40", "motor: -90, upper: 40", "motor: 90, lower: -40, upper: 720"] {
            let host = try Host("""
            Physics(gravity: [0, 0]) {
                Rect().frame(width: 80, height: 10).offset(x: 150, y: 200).body(.dynamic).joint(kind: .revolute, \(joint)).id("wheel")
            }.frame(width: 400, height: 600)
            """)
            var last = 0.0
            for _ in 0..<360 {
                host.run(1.0 / 60)
                guard case let .record(wheel) = host.physics.query("p2d.body", [.string("wheel")]) else { return XCTFail(joint) }
                let angle = try XCTUnwrap(wheel["angle"]?.asDouble)
                XCTAssertLessThan(abs(remainder(angle - last, 360)), 2, joint)
                last = angle
            }
        }
    }

    func testPlacingABodyAtAnAngleStartsItsTurnsAnew() throws {
        let cases: [(limits: String, motor: Int, seconds: Double, angle: Double, then: Int, turn: Double, base: Int)] = [
            ("lower: -40, upper: 2000", 90, 5, 0, -90, -40, 0), ("lower: -40", 90, 9, 0, -90, -40, 0), ("upper: 400", 90, 3, 0, 90, 400, 0),
            ("lower: -40, upper: 2000", 90, 5, -20, 0, 0, 0), ("lower: 0, upper: 270", 0, 0, 200, 0, 0, 0), ("lower: -90, upper: 30", 0, 0, 60, 0, -30, 0),
            ("lower: -40, upper: 2000", -90, 6, -43.7, -90, 0, 0), ("lower: -40, upper: 2000", 0, 0, -60, 0, 20, 0), ("upper: 90", 0, 0, 90.5, 90, 0, 0),
            ("lower: 18", 0, 0, 18, -90, 0, 0), ("lower: 0, upper: 355", -90, 3, -3.7, -90, 0, 0), ("lower: 0, upper: 270", 0, 0, 740, 0, 0, 0),
            ("lower: 0, upper: 270", 90, 6, -86.3, 90, 0, 0), ("lower: -40, upper: 2000", 0, 0, 360, -90, -40, 0),
            ("lower: -40, upper: 2000", 0, 0, 200, -90, -40, 200), ("lower: -40, upper: 2000", 0, 0, 170, -90, -20, -170),
            ("lower: 0, upper: 360", 0, 0, 540, -90, -180, 0), ("lower: -360, upper: 0", 0, 0, -540, 90, 180, 0),
        ]
        for (limits, motor, seconds, angle, then, turn, base) in cases {
            let host = try Host("""
            Physics(gravity: [0, 0]) {
                Rect().frame(width: 20, height: 20).offset(x: 180, y: 195).rotation(\(base)).body(.static).id("base")
                Rect().frame(width: 80, height: 10).offset(x: 150, y: 200).rotation(\(base)).body(.dynamic).joint(kind: .revolute, to: "base", motor: \(motor), \(limits)).id("wheel")
            }.frame(width: 400, height: 600)
            """)
            XCTAssertEqual(host.physics.stats.joints, 1)
            host.run(seconds)
            let place = try host.place("wheel")
            host.physics.perform("p2d.place", [.string("wheel"), .double(Double(place.x)), .double(Double(place.y)), .double(angle)])
            host.physics.perform("p2d.motor", [.string("wheel"), .int(then)])
            var turned = 0.0, last = angle
            for _ in 0..<480 {
                host.run(1.0 / 60)
                guard case let .record(wheel) = host.physics.query("p2d.body", [.string("wheel")]) else { return XCTFail(limits) }
                let now = try XCTUnwrap(wheel["angle"]?.asDouble)
                turned += remainder(now - last, 360)
                last = now
            }
            XCTAssertEqual(turned, turn, accuracy: 7, "\(limits) placed at \(angle)")
        }
    }

    func testLettersStayViewsWithoutABodyOnAPortableHost() throws {
        let host = try Host("""
        import p2d
        Physics {
            Text("hop").letters().id("word")
            Rect().frame(width: 10, height: 10).body(.dynamic).id("box")
        }.frame(width: 200, height: 200)
        """)
        XCTAssertEqual(host.physics.bodies.map(\.element.style.id), ["box"])
        XCTAssertNil(host.physics.pose(of: try XCTUnwrap(host.element(withId: "word"))))
        host.physics.perform("p2d.jump", [.string("word")])
        host.physics.perform("p2d.burst", [.int(1), .int(1)])
        host.run(2)
        XCTAssertTrue(host.frames.isEmpty)
    }

    private static let platformer = """
    import p2d
    state held = []
    on key(code, down) { held = p2d.keys() }
    on keyUp(code) {}
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().frame(width: 400, height: 20).offset(x: 0, y: 300).body(.static)
        Rect().frame(width: 20, height: 40).offset(x: 40, y: 260).body(.platformer, speed: 100).id("hero")
    }.frame(width: 400, height: 600)
    """

    func testAPlatformerWalksWhileAKeyIsHeldAndStopsAfterItsRelease() throws {
        let host = try Host(Self.platformer)
        func press(_ key: String, _ name: String, isRepeat: Bool = false) -> Bool {
            host.physics.pressKey(key, name: name, isRepeat: isRepeat) { host.runtime.handle("key", $0) }
        }
        host.run(0.5)
        let start = try host.place("hero")
        XCTAssertTrue(press("124", "right"))
        XCTAssertEqual(host.runtime.value(of: "held"), .list([.string("right")]))
        for _ in 0..<10 {
            XCTAssertTrue(press("124", "right", isRepeat: true))
            host.run(0.1)
        }
        let walked = try host.place("hero")
        XCTAssertEqual(walked.x - start.x, 100, accuracy: 8)
        XCTAssertEqual(walked.y, start.y, accuracy: 0.5)
        XCTAssertTrue(host.physics.releaseKey("124"))
        XCTAssertEqual(host.events, ["keyUp right", "key right 0.0"])
        XCTAssertEqual(host.runtime.value(of: "held"), .list([]))
        host.run(0.3)
        let stopped = try host.place("hero").x
        XCTAssertLessThan(stopped - walked.x, 6)
        host.run(0.5)
        XCTAssertEqual(try host.place("hero").x, stopped, accuracy: 0.05)
        XCTAssertFalse(host.physics.releaseKey("124"))
        XCTAssertTrue(press("0", "a"))
        XCTAssertTrue(press("49", "space"))
        host.run(0.1)
        XCTAssertLessThan(try host.place("hero").x, stopped)
        XCTAssertLessThan(try host.place("hero").y, start.y - 10)
    }

    func testAPlatformerTakesEscapeOnlyForTheHandlerOfTheDocument() throws {
        let host = try Host(Self.platformer)
        XCTAssertFalse(host.physics.pressKey("53", name: "escape", isRepeat: false) { _ in false })
        XCTAssertFalse(host.physics.releaseKey("53"))
        XCTAssertEqual(host.physics.game.heldKeys, [])
        XCTAssertTrue(host.physics.pressKey("53", name: "escape", isRepeat: false) { _ in true })
        XCTAssertTrue(host.physics.releaseKey("53"))
        XCTAssertTrue(host.physics.pressKey("12", name: "q", isRepeat: false) { _ in false })
    }

    func testAPlatformerWithItsOwnKeysOrOutOfSightLeavesThemToTheDocument() throws {
        let own = try Host(Self.platformer.replacingOccurrences(of: "speed: 100", with: "speed: 100, keys: false"))
        own.run(0.5)
        let start = try own.place("hero")
        XCTAssertFalse(own.physics.pressKey("124", name: "right", isRepeat: false) { _ in false })
        own.run(0.5)
        XCTAssertEqual(try own.place("hero").x, start.x, accuracy: 0.05)
        let hidden = try Host("state shown = false\nif shown { Physics { Rect().frame(width: 20, height: 40).body(.platformer) }.frame(width: 400, height: 600) }")
        XCTAssertFalse(hidden.physics.pressKey("124", name: "right", isRepeat: false) { _ in true })
        XCTAssertEqual(hidden.physics.query("p2d.keys", []), .list([]))
        hidden.set("shown", .bool(true))
        XCTAssertTrue(hidden.physics.pressKey("124", name: "right", isRepeat: false) { _ in false })
        XCTAssertEqual(hidden.physics.query("p2d.keys", []), .list([.string("right")]))
    }

    private func look(_ host: Host, _ id: String) throws -> LoomDeformableLook.Form {
        try XCTUnwrap(host.physics.deformableLook(of: try XCTUnwrap(host.element(withId: id)))).form
    }

    func testEverySoftKindFallsKeepsItsShapeAndRests() throws {
        let host = try Host("""
        import p2d
        state sleeps = []
        on physicsSleep(id) { sleeps = sleeps + [id] }
        Physics(gravity: [0, 900]) {
            Circle().frame(width: 60, height: 60).offset(x: 20, y: 20).body(.soft).id("soft")
            Rect().frame(width: 60, height: 8).offset(x: 120, y: 20).body(.rope).id("rope")
            Rect().frame(width: 60, height: 60).offset(x: 200, y: 20).body(.cloth, pinned: true).id("cloth")
            Rect().frame(width: 40, height: 40).offset(x: 300, y: 20).body(.fluid, particles: 12).id("fluid")
        }.frame(width: 400, height: 300)
        """)
        XCTAssertEqual(host.physics.bodies.count, 0)
        let container = try XCTUnwrap(host.physics.container)
        XCTAssertEqual(host.physics.deformableLooks(in: container).map(\.element.style.id), ["soft", "rope", "cloth", "fluid"])
        let start = try host.place("soft").y
        host.run(1)
        XCTAssertGreaterThan(try host.place("soft").y, start + 100)
        guard case let .body(outline) = try look(host, "soft"), case let .edges(_, rope) = try look(host, "rope"),
              case let .edges(threads, cloth) = try look(host, "cloth"), case let .particles(drops, radius) = try look(host, "fluid") else { return XCTFail("forms") }
        XCTAssertGreaterThan(outline.count, 7)
        XCTAssertGreaterThan(threads.count, 4)
        XCTAssertEqual(cloth, 2)
        XCTAssertGreaterThan(rope, 0)
        XCTAssertEqual(drops.count, 12)
        XCTAssertTrue((outline + drops).allSatisfy { (0...400).contains($0.x) && (0...300).contains($0.y) })
        XCTAssertGreaterThan(radius, 0)
        host.run(20)
        XCTAssertTrue(host.frames.isEmpty)
        XCTAssertTrue(host.events.contains("physicsSleep soft"))
        let body = try XCTUnwrap(host.element(withId: "soft")), pose = try XCTUnwrap(host.physics.pose(of: body)), place = try host.place("soft")
        XCTAssertEqual(Double(body.frame.midX + pose.dx), Double(place.x), accuracy: 0.01)
        XCTAssertEqual(Double(body.frame.midY + pose.dy), Double(place.y), accuracy: 0.01)
    }

    func testASoftBodyIsFoundPushedAndDraggedWhereItIs() throws {
        let host = try Host("""
        import p2d
        on physicsWake(id) { }
        Physics(gravity: [0, 0]) {
            Circle().frame(width: 60, height: 60).offset(x: 20, y: 20).body(.soft, drag: true).id("soft")
        }.frame(width: 400, height: 300)
        """)
        host.run(8)
        XCTAssertTrue(host.frames.isEmpty)
        XCTAssertEqual(host.physics.query("p2d.pointQuery", [.int(50), .int(50)]), .string("soft"))
        XCTAssertNotEqual(host.physics.query("p2d.pointQuery", [.int(200), .int(200)]), .string("soft"))
        host.physics.perform("p2d.place", [.string("soft"), .int(200), .int(150)])
        host.run(0.1)
        XCTAssertTrue(host.events.contains("physicsWake soft"))
        XCTAssertEqual(try host.place("soft").x, 200, accuracy: 2)
        XCTAssertEqual(host.physics.query("p2d.pointQuery", [.int(200), .int(150)]), .string("soft"))
        XCTAssertTrue(host.physics.pointerDown(at: CGPoint(x: 200, y: 150)))
        XCTAssertTrue(host.physics.pointerDragged(to: CGPoint(x: 300, y: 150)))
        host.run(1)
        XCTAssertGreaterThan(try host.place("soft").x, 260)
        XCTAssertTrue(host.physics.pointerUp(at: CGPoint(x: 300, y: 150)))
        host.run(1)
        let left = try host.place("soft").x
        XCTAssertFalse(host.physics.pointerDragged(to: CGPoint(x: 50, y: 50)))
        host.run(1)
        XCTAssertEqual(try host.place("soft").x, left, accuracy: 1)
    }

    func testAnUntrustedDocumentGetsFewerParticles() throws {
        let source = """
        import p2d
        Physics {
            Rect().frame(width: 60, height: 60).body(.fluid, particles: 90).id("a")
            Rect().frame(width: 60, height: 60).body(.fluid, particles: 90).id("b")
        }.frame(width: 400, height: 300)
        """
        XCTAssertEqual(try Host(source).physics.deformables.map(\.body.positions.count), [90, 90])
        XCTAssertLessThanOrEqual(try Host(source, trust: .untrusted).physics.deformables.reduce(0) { $0 + $1.body.positions.count }, 96)
    }

    func testRemovingASoftBodyRemovesItsShape() throws {
        let host = try Host("""
        import p2d
        state on = true
        Physics(gravity: [0, 900]) {
            if on { Circle().frame(width: 60, height: 60).body(.soft).id("soft") }
        }.frame(width: 400, height: 300)
        """)
        let container = try XCTUnwrap(host.physics.container)
        XCTAssertEqual(host.physics.deformableLooks(in: container).count, 1)
        host.set("on", .bool(false))
        XCTAssertEqual(host.physics.deformableLooks(in: container).count, 0)
        host.run(0.5)
        XCTAssertTrue(host.frames.isEmpty)
    }

    func testRemovingTheContainerEmptiesTheWorld() throws {
        let host = try Host("state on = true\nVStack { if on { Physics { Rect().frame(width: 10, height: 10).body(.dynamic) }.frame(width: 90, height: 90) } }")
        weak var old = host.physics.world
        XCTAssertEqual(host.physics.world.bodyCount, 2)
        XCTAssertEqual(host.frames.count, 1)
        host.set("on", .bool(false))
        XCTAssertNil(old)
        XCTAssertEqual(host.physics.world.bodyCount, 0)
        XCTAssertTrue(host.frames.isEmpty)
        host.set("on", .bool(true))
        XCTAssertEqual(host.physics.world.bodyCount, 2)
        XCTAssertEqual(host.frames.count, 1)
    }

    private static let art = """
    import p2d
    pixels heroArt(palette: ["r": "#ff0000", "b": "#0000ff"], size: [4, 2], data: "rrbb rrbb")
    pixels tiles(palette: ["g": "#00ff00", "w": "#ffffff"], size: [4, 2], data: "gwww gggg")
    spritesheet hero(image: "heroArt", frame: 2, clips: [
        "idle": ["frames": [0], "fps": 0],
        "walk": ["frames": [0, 1], "fps": 10, "events": ["1": "step"]],
        "hop": ["frames": [1], "fps": 10, "loop": false]
    ])

    """

    private func sprite(_ host: Host, _ id: String) throws -> LoomGameRules2D.Sprite {
        let element = try XCTUnwrap(host.element(withId: id))
        return try XCTUnwrap(host.physics.game.sprites.first { $0.element === element })
    }

    private func frame(_ host: Host, _ id: String) throws -> [Int] {
        let image = try sprite(host, id)
        let rect = image.sheet.sourceRect(frame: image.animator.frame(in: image.sheet))
        return [rect.x, rect.y, rect.width, rect.height]
    }

    func testTheCameraFollowsItsTargetAndMovesThePointer() throws {
        let host = try Host("""
        import p2d
        state on = true
        state camera = true
        VStack { if on {
            Physics(gravity: [0, 0], bounds: false, camera: camera ? .follow("hero", zoom: 2, smoothing: 0) : null) {
                Rect().frame(width: 10, height: 10).offset(x: 295, y: 195).body(.dynamic, drag: true).id("hero")
            }.frame(width: 100, height: 80).id("world")
        } }
        """)
        let world = try XCTUnwrap(host.element(withId: "world"))
        let camera = try XCTUnwrap(host.physics.camera(of: world))
        XCTAssertEqual(camera.zoom, 2)
        XCTAssertEqual(camera.offset, CGPoint(x: 50 - 300 * 2, y: 40 - 200 * 2))
        XCTAssertNil(host.physics.camera(of: host.runtime.root))
        guard case let .record(view) = host.physics.query("p2d.camera", []) else { return XCTFail("no camera") }
        XCTAssertEqual([view["x"], view["y"], view["w"], view["h"]].map { $0?.asDouble }, [275, 180, 50, 40])
        XCTAssertTrue(host.physics.pointerDown(at: CGPoint(x: world.frame.minX + 50, y: world.frame.minY + 40)))
        XCTAssertTrue(host.physics.holdsPointer)
        host.physics.pointerCancelled()
        host.physics.perform("p2d.velocity", [.string("hero"), .int(60), .int(0)])
        host.run(0.5)
        XCTAssertEqual(try host.place("hero").x, 330, accuracy: 1.5)
        XCTAssertEqual(try XCTUnwrap(host.physics.camera(of: world)).offset.x, CGFloat(50 - 2 * (try host.place("hero").x)), accuracy: 3)
        host.set("on", .bool(false))
        host.set("on", .bool(true))
        XCTAssertNotNil(host.physics.camera(of: try XCTUnwrap(host.element(withId: "world"))))
        host.set("camera", .bool(false))
        XCTAssertNil(host.physics.camera(of: try XCTUnwrap(host.element(withId: "world"))))
        XCTAssertEqual(host.physics.query("p2d.camera", []), .null)
    }

    func testAStillCameraMovesWithItsPointAndLetsTheClockRest() throws {
        let host = try Host("""
        import p2d
        state x = 100
        VStack { Physics(bounds: false, paused: true, camera: .fixed(at: [x, 50])) { Rect().frame(width: 10, height: 10).body(.dynamic) }.frame(width: 100, height: 100).id("world") }
        """)
        let world = try XCTUnwrap(host.element(withId: "world"))
        XCTAssertEqual(host.physics.camera(of: world)?.offset, CGPoint(x: -50, y: 0))
        host.set("x", .int(300))
        XCTAssertEqual(host.physics.camera(of: world)?.offset, CGPoint(x: -250, y: 0))
        XCTAssertTrue(host.frames.isEmpty)
    }

    func testSpritesPlayTheirClipsAndLetTheClockRest() throws {
        let host = try Host(Self.art + """
        state clip = "idle"
        state shown = true
        on spriteEvent(name, id, clip) {}
        on spriteEnd(id, clip) {}
        VStack {
            if shown { Sprite("hero", clip: clip, scale: 3).id("free") }
            Physics(gravity: [0, 0], bounds: false) { Sprite("hero", flip: true).id("still") }.frame(width: 100, height: 100)
        }
        """)
        XCTAssertEqual(host.element(withId: "free")?.frame.size, CGSize(width: 6, height: 6))
        XCTAssertTrue(host.frames.isEmpty)
        let free = try sprite(host, "free")
        XCTAssertEqual(try frame(host, "free"), [0, 0, 2, 2])
        XCTAssertFalse(host.physics.facesLeft(free))
        XCTAssertTrue(host.physics.facesLeft(try sprite(host, "still")))
        let pixels = try XCTUnwrap(host.physics.game.arts[free.atlas])
        XCTAssertEqual(pixels.width, 4)
        XCTAssertEqual(pixels.height, 2)
        let rgba = pixels.premultipliedRGBA()
        XCTAssertEqual(Array(rgba.prefix(4)), [255, 0, 0, 255])
        XCTAssertEqual(Array(rgba.suffix(4)), [0, 0, 255, 255])

        host.set("clip", .string("walk"))
        XCTAssertEqual(host.frames.count, 1)
        host.run(0.15)
        XCTAssertEqual(try frame(host, "free")[0], 2)
        XCTAssertEqual(host.events, ["spriteEvent step free walk"])
        host.run(0.1)
        XCTAssertEqual(try frame(host, "free")[0], 0)

        host.set("clip", .string("idle"))
        host.run(0.1)
        XCTAssertTrue(host.frames.isEmpty)
        host.events = []
        host.pictureChanges = 0
        host.physics.perform("p2d.play", [.string("free"), .string("hop")])
        XCTAssertEqual(try frame(host, "free")[0], 2)
        XCTAssertEqual(host.pictureChanges, 1)
        host.run(0.3)
        XCTAssertEqual(host.events, ["spriteEnd free hop"])
        XCTAssertTrue(host.frames.isEmpty)

        let gone = try XCTUnwrap(host.element(withId: "free"))
        host.set("shown", .bool(false))
        XCTAssertFalse(host.physics.game.sprites.contains { $0.element === gone })
        XCTAssertNotNil(try sprite(host, "still"))
    }

    func testASpriteFacesTheWayItsBodyWalks() throws {
        let host = try Host(Self.art + """
        Physics(gravity: [0, 0], bounds: false) { Sprite("hero").offset(x: 80, y: 40).body(.dynamic).id("cow") }.frame(width: 100, height: 100)
        """)
        XCTAssertFalse(host.physics.facesLeft(try sprite(host, "cow")))
        host.physics.perform("p2d.steer", [.string("cow"), .int(20), .int(40), .int(60)])
        host.run(0.15)
        XCTAssertTrue(host.physics.facesLeft(try sprite(host, "cow")))
        XCTAssertEqual(try frame(host, "cow")[0], 2)
    }
}

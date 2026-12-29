@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class PointerTiltTests: XCTestCase {
    private final class Stage: PaintStage {
        init(_ modifiers: String, state: String = "", draws: Bool = true) throws {
            try super.init("""
            \(state)
            ZStack(alignment: .topLeading) { Rect().frame(width: 100, height: 100).pointerTransform(reference: "card", \(modifiers)).id("layer") }
                .frame(width: 200, height: 100).id("card")
            """, CGSize(width: 200, height: 100), paper: Ink(1, 1, 1))
            if draws { draw(after: 0) }
        }

        func aim(_ x: Double, _ y: Double) {
            painter.tilts.pointer = CGPoint(x: x, y: y)
            draw(after: 5)
        }

        func settle(_ frames: Int = 300) {
            for _ in 0..<frames { draw() }
        }

        func layer() throws -> Element { try XCTUnwrap(find("layer")) }

        func tilt() throws -> PointerTilts.Tilt { try XCTUnwrap(painter.tilts.tilt(layer(), painter.palette, painter.type.generation)) }
        func pose() throws -> (state: LoomPointerTransformState, spec: LoomPointerTransformSpec) { try XCTUnwrap(painter.tilts.pose(of: layer())) }

        func shift() throws -> Double { try tilt().matrix?.tx ?? 0 }
    }

    func testParallaxFollowsThePointerAndStopsAtItsPlace() throws {
        let stage = try Stage("parallaxX: 40, parallaxY: 20, raw: true")
        XCTAssertNil(try stage.tilt().matrix)
        stage.aim(150, 25)
        XCTAssertEqual(try stage.shift(), 0)
        XCTAssertNotNil(stage.draw())
        XCTAssertEqual(try stage.shift(), 4, accuracy: 1e-9)
        stage.draw()
        XCTAssertEqual(try stage.shift(), 7.2, accuracy: 1e-9)
        stage.settle()
        let matrix = try XCTUnwrap(try stage.tilt().matrix)
        XCTAssertEqual(matrix.tx, 20, accuracy: 1e-9)
        XCTAssertEqual(matrix.ty, -10, accuracy: 1e-9)
        XCTAssertNil(stage.draw())
    }

    func testLeavingTheCardReturnsWithASpring() throws {
        let stage = try Stage("parallaxX: 40, returnSpring: 0.3")
        stage.aim(200 - 1e-9, 50)
        stage.settle()
        XCTAssertEqual(try stage.shift(), 40, accuracy: 1e-6)
        stage.aim(250, 50)
        stage.draw(after: 0.05)
        var expected = LoomPointerTransformState()
        expected.pose = SIMD3(1, 0, 1)
        expected.step(spec: LoomPointerTransformSpec(value: ["returnSpring": 0.3]), dt: 0.05)
        XCTAssertEqual(try stage.shift(), 40 * expected.pose.x * expected.pose.z, accuracy: 1e-6)
        stage.settle()
        XCTAssertNil(try stage.tilt().matrix)
        XCTAssertNil(stage.draw())
    }

    func testSuspendedFrozenAndReducedMotionHoldTheCard() throws {
        let stage = try Stage("parallaxX: 40, suspended: off, frozen: held", state: "state off = false\nstate held = false")
        stage.aim(150, 50)
        stage.settle()
        XCTAssertEqual(try stage.shift(), 20, accuracy: 1e-6)
        stage.draw(after: 1.0 / 60, ["held": .bool(true)])
        stage.painter.tilts.pointer = CGPoint(x: 100, y: 50)
        XCTAssertNil(stage.draw())
        XCTAssertEqual(try stage.shift(), 20, accuracy: 1e-6)
        stage.draw(after: 1.0 / 60, ["held": .bool(false)])
        stage.settle()
        XCTAssertEqual(try stage.shift(), 0, accuracy: 1e-6)
        stage.aim(150, 50)
        stage.settle()
        stage.draw(after: 1.0 / 60, ["off": .bool(true)])
        stage.settle()
        XCTAssertNil(try stage.tilt().matrix)
        stage.draw(after: 1.0 / 60, ["off": .bool(false)])
        stage.settle(5)
        XCTAssertGreaterThan(try stage.shift(), 0)
        stage.painter.reducesMotion = true
        XCTAssertNil(stage.draw())
        XCTAssertNil(try stage.tilt().matrix)
    }

    func testTheRollOfAHostAddsToTheRollOfTheDocument() throws {
        let stage = try Stage("yaw: 6, perspective: 800, roll: sway", state: "state sway = 0.1")
        XCTAssertEqual(try stage.pose().state.roll, 0.1)
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        let before = try stage.tilt().matrix
        XCTAssertFalse(stage.painter.tilts.setRoll(0.2, reference: "other"))
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        XCTAssertTrue(stage.painter.tilts.setRoll(0.2, reference: "card"))
        XCTAssertFalse(stage.painter.tilts.setRoll(0.2, reference: "card"))
        XCTAssertEqual(try stage.pose().state.roll, 0.3, accuracy: 1e-12)
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        XCTAssertNotEqual(try stage.tilt().matrix?.a, before?.a)
        stage.draw()
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        XCTAssertEqual(try stage.pose().state.roll, 0.3, accuracy: 1e-12)
    }

    func testARollIsKeptForACardThatIsDrawnLater() throws {
        let stage = try Stage("yaw: 6, perspective: 800, roll: sway", state: "state sway = 0.0", draws: false)
        stage.painter.tilts.setRoll(0.2, reference: "card")
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        stage.draw()
        XCTAssertEqual(try stage.pose().state.roll, 0.2)
        XCTAssertTrue(stage.painter.tilts.takeMoved())
    }

    func testEveryPointerFrameMovesThePoseUntilItRests() throws {
        let stage = try Stage("pitch: 6, yaw: 6")
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        stage.aim(150, 25)
        stage.draw()
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        stage.draw()
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        stage.settle()
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        stage.draw()
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        XCTAssertEqual(try stage.pose().state.pose, SIMD3(0.5, -0.5, 1))
    }

    func testColorsAndTheEdgeFollowThePointer() throws {
        let colored = try Stage("raw: true, colors: [\"#ff0000\", \"#00ff00\", \"#0000ff\"]")
        XCTAssertEqual(try colored.tilt().color, Ink(0, 1, 0))
        colored.aim(190, 50)
        colored.settle()
        XCTAssertEqual(try colored.tilt().color, Ink(0, 0, 1))
        XCTAssertNil(try Stage("colors: [\"#ff0000\", 4]").tilt().color)
        let edge = try Stage("pitch: 6.5, yaw: 6.5, perspective: 800, thickness: 9, shift: true, shiftOpacity: 0.35")
        XCTAssertFalse(try edge.tilt().visible)
        edge.aim(190, 50)
        edge.settle()
        XCTAssertTrue(try edge.tilt().visible)
    }

    func testASwayingCardKeepsItsColors() throws {
        let stage = try Stage("yaw: 6.5, perspective: 800, colors: [\"#ff0000\", \"#0000ff\"], roll: sway", state: "state sway = 0.0")
        let made = stage.painter.tilts.specifications
        XCTAssertEqual(made, 1)
        let rest = try stage.tilt().matrix
        for i in 1...10 { stage.draw(after: 1.0 / 60, ["sway": .double(Double(i) / 20)]) }
        XCTAssertNotEqual(try stage.tilt().matrix?.a, rest?.a)
        XCTAssertEqual(stage.painter.tilts.specifications, made)
    }

    func testATiltedCardStaysInsideItsWidth() throws {
        let card = "pitch: 6.5, yaw: 6.5, perspective: 800, origin: [0, 0], fit: true, thickness: 2.4, returnSpring: 0"
        for (x, y) in [(1.0, 1.0), (199, 1), (1, 99), (199, 99), (199, 50)] {
            let stage = try Stage(card)
            stage.aim(x, y)
            stage.settle()
            let matrix = try XCTUnwrap(try stage.tilt().matrix)
            XCTAssertTrue(matrix.isStraight)
            let rect = matrix.bounds(CGRect(x: 0, y: 0, width: 100, height: 100))
            XCTAssertGreaterThanOrEqual(rect.minX, -1e-6)
            XCTAssertLessThanOrEqual(rect.maxX, 100 + 1e-6)
            XCTAssertLessThan(rect.width, 100)
            XCTAssertGreaterThan(rect.width, 90)
        }
    }

    func testRotationKeepsTheCenter() throws {
        let stage = try Stage("rotate: 60, raw: true")
        stage.aim(200 - 1e-9, 50)
        stage.settle()
        let matrix = try XCTUnwrap(try stage.tilt().matrix), center = matrix.apply(50, 50)
        XCTAssertEqual(center.x, 50, accuracy: 1e-6)
        XCTAssertEqual(center.y, 50, accuracy: 1e-6)
        XCTAssertEqual(atan2(matrix.b, matrix.a) * 180 / .pi, 60, accuracy: 1e-6)
    }

    func testClicksUseTheRestingPlace() throws {
        let size = CGSize(width: 200, height: 100)
        let screen = try Screen(document: LoomCompiler.compile("""
        ZStack(alignment: .topLeading) { Rect().frame(width: 40, height: 100).pointerTransform(reference: "card", parallaxX: 100, raw: true).id("layer") }
            .frame(width: 200, height: 100).id("card")
        """), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 1, time: 0)
        screen.move(CGPoint(x: 199, y: 50), held: false)
        for i in 1...100 { screen.frame(size, scale: 1, time: Double(i) / 60) }
        XCTAssertNotNil(screen.hit(CGPoint(x: 10, y: 50)) { $0.style.id == "layer" })
        XCTAssertNil(screen.hit(CGPoint(x: 120, y: 50)) { $0.style.id == "layer" })
    }

    func testThePictureMovesWithThePointer() throws {
        func shot(_ modifiers: String, _ steps: [String]) throws -> Data {
            let source = "ZStack { Rect().fill(\"#ff0000\").frame(width: 40, height: 40)\(modifiers) }.fillWidth().fillHeight().id(\"card\")"
            return try pictureData(source, CGSize(width: 100, height: 100), steps)
        }
        let tilt = ".pointerTransform(reference: \"card\", parallaxX: 20, raw: true)", waits = Array(repeating: ["--wait", "0.1"], count: 30).flatMap { $0 }
        let rest = try shot("", [])
        XCTAssertEqual(try shot(tilt, []), rest)
        XCTAssertNotEqual(try shot(tilt, ["--hover", "99,50"] + waits), rest)
        XCTAssertEqual(try shot(tilt, ["--hover", "99,50"] + waits + ["--hover", "150,50"] + waits), rest)
    }

    func testALateLayerAndRespecifiedLayerKeepThePoseOfTheirReference() throws {
        let document = try LoomCompiler.compile("""
        state extra = false
        state amount = 4
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 100)
                .pointerTransform(reference: "card", pitch: 6.5, yaw: 6.5, perspective: 800, returnSpring: 0).id("face")
            if extra {
                Rect().frame(width: 20, height: 20)
                    .pointerTransform(reference: "card", parallaxX: amount, parallaxY: amount, returnSpring: 0).id("late")
            }
        }.frame(width: 200, height: 100).id("card")
        """)
        let images = try Images(icons: nil, media: nil), type = Typesetter(palette: try Palette(file: nil, name: "Day"), images: images)
        let painter = Painter(type: type, images: images, document: document), session = LoomLayoutSession(document: document, measurer: type)
        let size = CGSize(width: 200, height: 100)
        var time = 0.0
        func draw(_ dt: Double = 1.0 / 60) {
            time += dt
            painter.time = time
            _ = painter.paint(session.layout(in: size), size: size, background: Ink(1, 1, 1))
        }
        func element(_ id: String) throws -> Element {
            func find(_ e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap(find).first }
            return try XCTUnwrap(find(session.runtime.root))
        }
        draw(0)
        painter.tilts.pointer = CGPoint(x: 190, y: 10)
        draw(5)
        for _ in 0..<240 { draw() }
        let face = try XCTUnwrap(painter.tilts.pose(of: try element("face"))).state.pose
        XCTAssertEqual(face.z, 1, accuracy: 0.01)
        session.runtime.set("extra", .bool(true))
        draw()
        let late = try XCTUnwrap(painter.tilts.pose(of: try element("late"))).state.pose
        XCTAssertEqual(late.x, face.x, accuracy: 0.01)
        XCTAssertEqual(late.y, face.y, accuracy: 0.01)
        XCTAssertEqual(late.z, face.z, accuracy: 0.01)
        session.runtime.set("amount", .double(6))
        draw()
        let respecified = try XCTUnwrap(painter.tilts.pose(of: try element("late"))).state.pose
        XCTAssertEqual(respecified.x, face.x, accuracy: 0.01)
    }

    func testARollDuringMotionWaitsForTheNextFrameAndSettlesWhenFrozen() throws {
        let stage = try Stage("yaw: 6, perspective: 800, returnSpring: 0")
        stage.aim(190, 50)
        stage.draw()
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        let before = try stage.tilt().matrix
        XCTAssertTrue(stage.painter.tilts.setRoll(0.2, reference: "card"))
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        XCTAssertEqual(try stage.tilt().matrix, before)
        stage.draw()
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        XCTAssertEqual(try stage.pose().state.roll, 0.2, accuracy: 1e-12)
        XCTAssertNotEqual(try stage.tilt().matrix, before)
        let mid = try stage.tilt().matrix
        XCTAssertTrue(stage.painter.tilts.setRoll(0.4, reference: "card"))
        XCTAssertFalse(stage.painter.tilts.takeMoved())
        stage.painter.tilts.setFrozen(true)
        XCTAssertTrue(stage.painter.tilts.takeMoved())
        XCTAssertEqual(try stage.pose().state.roll, 0.4, accuracy: 1e-12)
        XCTAssertNotEqual(try stage.tilt().matrix, mid)
    }

    func testRemovingPointerTransformClearsThePoseImmediately() throws {
        let document = try LoomCompiler.compile("""
        state active = true
        ZStack { Rect().frame(width: 100, height: 100).pointerTransform(active ? ["reference": "card", "parallaxX": 20] : null).id("layer") }
            .frame(width: 200, height: 100).id("card")
        """)
        let images = try Images(icons: nil, media: nil), type = Typesetter(palette: try Palette(file: nil, name: "Day"), images: images)
        let painter = Painter(type: type, images: images, document: document), session = LoomLayoutSession(document: document, measurer: type)
        let size = CGSize(width: 200, height: 100)
        func element() throws -> Element {
            func find(_ e: Element) -> Element? { e.style.id == "layer" ? e : e.children.lazy.compactMap(find).first }
            return try XCTUnwrap(find(session.runtime.root))
        }
        _ = painter.paint(session.layout(in: size), size: size, background: Ink(1, 1, 1))
        XCTAssertNotNil(painter.tilts.pose(of: try element()))
        session.runtime.set("active", .bool(false))
        _ = painter.paint(session.layout(in: size), size: size, background: Ink(1, 1, 1))
        XCTAssertNil(painter.tilts.pose(of: try element()))
    }
}

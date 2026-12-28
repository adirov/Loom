@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TransformMatrixTests: XCTestCase {
    private let size = CGSize(width: 240, height: 200)
    private var captured = false

    private func open(_ body: String) throws -> Screen {
        let source = "state m = nil\nZStack { \(body) }.frame(width: 240, height: 200)"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.inLayers["ink"] = try Screen(document: LoomCompiler.compile("Rect().fill(.red)"), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        return screen
    }

    private func draw(_ screen: Screen, at time: Double = 0) -> Affine? {
        screen.frame(size, scale: 1, time: time)
        guard let art = screen.hostedPage?.presentedArt() else { XCTFail("Missing Rust drawing"); return nil }
        captured = art.last?.projected == true
        return art.last?.place
    }

    private func face(_ modifiers: String) throws -> Screen {
        try open("ZStack { Media(\"ink\").frame(width: 40, height: 20) }.frame(width: 40, height: 20)\(modifiers).onTap { emit(\"tap\") }.accessibilityLabel(\"Face\")")
    }

    private func point(_ p: CGPoint, _ x: Double, _ y: Double, line: UInt = #line) {
        XCTAssertEqual(Double(p.x), x, accuracy: 1e-7, line: line)
        XCTAssertEqual(Double(p.y), y, accuracy: 1e-7, line: line)
    }

    func testMatrixPrecedesRotationScaleAndOffsetAboutTheAnchor() throws {
        let screen = try face(".anchor(x: 0.25, y: 1).transform(matrix: [1, 0.5, -1, 2, 7, 3]).rotation(90).scale(x: 2, y: 3).offset(x: 5, y: -8)")
        let pose = try XCTUnwrap(draw(screen))
        point(pose.apply(CGPoint(x: 10, y: 20)), 109, 123)
        point(pose.apply(CGPoint(x: 14, y: 18)), 113, 141)
        point(try XCTUnwrap(screen.hit(CGPoint(x: 113, y: 141), Screen.interactive)).local, 14, 18)
    }

    func testPaintHitAndAccessAgreeWithTheFourCorners() throws {
        let screen = try face(".transform(matrix: m).anchor(x: 0.25, y: 0.75)")
        var seed: UInt64 = 1585
        func next() -> Double {
            seed = seed &* 6364136223846793005 &+ 1
            return Double(seed >> 32) / 2147483648 - 1
        }
        for i in 0..<64 {
            let a = (i % 2 == 0 ? 1.1 : -1.1) + next() / 3, b = next() / 2
            let c = next() / 2, d = 1.1 + next() / 3, x = 30 * next(), y = 30 * next()
            let list = i % 4 < 2 ? [a, b, c, d, x, y] : [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, x, y, 0, 1]
            screen.show(["m": .list(list.map(Value.double))])
            let pose = try XCTUnwrap(draw(screen, at: Double(i)))
            func expected(_ u: Double, _ v: Double) -> CGPoint {
                CGPoint(x: 110 + x + a * (u - 10) + c * (v - 15), y: 105 + y + b * (u - 10) + d * (v - 15))
            }
            let frame = try XCTUnwrap(screen.accessNodes().first { $0.label == "Face" }).frame
            var xs: [CGFloat] = [], ys: [CGFloat] = []
            for (u, v) in [(0.0, 0.0), (40, 0), (40, 20), (0, 20)] {
                let q = expected(u, v)
                point(pose.apply(CGPoint(x: u, y: v)), Double(q.x), Double(q.y))
                xs.append(q.x)
                ys.append(q.y)
                let inside = expected(u == 0 ? 1 : 39, v == 0 ? 1 : 19)
                point(try XCTUnwrap(screen.hit(inside, Screen.interactive)).local, u == 0 ? 1 : 39, v == 0 ? 1 : 19)
                XCTAssertNil(screen.hit(expected(u == 0 ? -1 : 41, v), Screen.interactive))
            }
            point(frame.origin, Double(try XCTUnwrap(xs.min())), Double(try XCTUnwrap(ys.min())))
            point(CGPoint(x: frame.maxX, y: frame.maxY), Double(try XCTUnwrap(xs.max())), Double(try XCTUnwrap(ys.max())))
        }
    }

    func testPerspectiveKeepsTheTurnAndTheCorners() throws {
        let fold = [0.6, 0, 0, 0, 0.03, 0.4, 0.5, -0.002, 0, -0.8, 0.6, -0.001, 0, 0, 0, 1]
        let sticker = [0.866, 0.5, 0, 0, -0.3, 0.52, 0.8, -0.005, 0.4, -0.7, 0.6, -0.003, 0, 0, 0, 1]
        let door = [0.8, 0, 0.6, 0.003, 0, 1, 0, 0, -0.6, 0, 0.8, 0.004, 0, 0, 0, 1]
        for m in [fold, sticker, door] {
            let screen = try face(".transform(matrix: \(m))"), pose = try XCTUnwrap(draw(screen))
            var middle = (x: 0.0, y: 0.0)
            for (x, y) in [(-20.0, -10.0), (20, -10), (20, 10), (-20, 10)] {
                let k = 1 + x * m[3] + y * m[7], corner = (x: 120 + (x * m[0] + y * m[4]) / k, y: 100 + (x * m[1] + y * m[5]) / k), shown = pose.apply(x + 20, y + 10)
                XCTAssertEqual(shown.x, corner.x, accuracy: 1)
                XCTAssertEqual(shown.y, corner.y, accuracy: 1)
                middle = (middle.x + corner.x / 4, middle.y + corner.y / 4)
            }
            point(pose.apply(CGPoint(x: 20, y: 10)), middle.x, middle.y)
            let (x, y) = (-16.0, 6.0), k = 1 + x * m[3] + y * m[7], shown = CGPoint(x: 120 + (x * m[0] + y * m[4]) / k, y: 100 + (x * m[1] + y * m[5]) / k)
            point(try XCTUnwrap(screen.hit(shown, Screen.interactive)).local, 4, 16)
            XCTAssertNil(screen.hit(CGPoint(x: 102, y: 100), Screen.interactive))
        }
    }

    func testChildrenOfAViewWithoutWidthOrHeightFollowItsPerspective() throws {
        for size in ["width: 0, height: 20", "width: 40, height: 0"] {
            let turn = ".transform(matrix: [0, 1, 0, 0.002, -1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1])"
            let pose = try XCTUnwrap(draw(open("ZStack { Media(\"ink\").frame(width: 40, height: 20) }.frame(\(size))\(turn)")), size)
            point(CGPoint(x: pose.a, y: pose.b), 0, 1)
        }
    }

    func testDepthIsKeptUntilAfterRotation3D() throws {
        let screen = try face(".transform(matrix: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 12, 1]).rotation3D(30, perspective: 0)")
        let pose = try XCTUnwrap(draw(screen))
        point(pose.apply(CGPoint(x: 20, y: 10)), 126, 100)
    }

    func testBadCountsAreIgnoredAndCollapsedLayersTakeNoClicks() throws {
        let screen = try face(".transform(matrix: m)")
        for list in [[1.0, 0, 0, 1, 30], [1, 0, 0, 1, 30, 0, 0], [Double](repeating: 1, count: 15)] {
            screen.show(["m": .list(list.map(Value.double))])
            point(try XCTUnwrap(draw(screen)).apply(.zero), 100, 90)
        }
        for list in [[2.0, 1, 4, 2, 0, 0], [1, 0, 0, 0, 0, 0], [.nan, 0, 0, 1, 0, 0], [1, 0, 0, 1, .infinity, 0],
                     [1, 1, 0, 0.01, 1, 1, 0, 0.02, 0, 0, 1, 0, 0, 0, 0, 1]] {
            screen.show(["m": .list(list.map(Value.double))])
            XCTAssertNil(draw(screen))
            XCTAssertNil(screen.hit(CGPoint(x: 120, y: 100), Screen.interactive))
        }
        screen.show(["m": .null])
        point(try XCTUnwrap(draw(screen)).apply(.zero), 100, 90)
    }

    func testTheMatrixOfASceneIsNotAPose() throws {
        let screen = try open("Scene3D(camera: .perspective) { Mesh(.box) }.frame(width: 40, height: 20).transform(matrix: [1, 0, 0, 1, 90, 0]).onTap {}")
        _ = draw(screen)
        XCTAssertNotNil(screen.hit(CGPoint(x: 120, y: 100), Screen.interactive))
        XCTAssertNil(screen.hit(CGPoint(x: 210, y: 100), Screen.interactive))
    }

    func testAChildCanMoveOutsideItsParentUntilTheParentClips() throws {
        for clip in ["", ".clip()"] {
            let screen = try open("""
            ZStack {
                Rect().frame(width: 40, height: 20).transform(matrix: [1, 0, 0, 1, 30, 0]).onTap { emit("tap") }
            }.frame(width: 40, height: 20)\(clip).transform(matrix: [1, 0, 0.5, 1, 10, 10])
            """)
            _ = draw(screen)
            XCTAssertNotNil(screen.hit(CGPoint(x: 145, y: 110), Screen.interactive))
            XCTAssertEqual(screen.hit(CGPoint(x: 170, y: 110), Screen.interactive) != nil, clip.isEmpty)
        }
    }

    func testClickHoverDragAndWheelUseTheTransformedChild() throws {
        let screen = try open("""
        ZStack {
            Rect().frame(width: 40, height: 20)
                .onTap { emit("tap") }.onHover { emit("hover", hovering, x, y) }
                .onDrag { emit("drag", x, y, ended) }.onScroll { emit("wheel", x, y) }
        }.frame(width: 40, height: 20).transform(matrix: [1, 0, 0.5, 1, 60, 0])
        """)
        var events: [String] = []
        screen.emitted = { events.append(([$0] + $1.map(\.text)).joined(separator: " ")); return true }
        _ = draw(screen)
        let p = CGPoint(x: 168, y: 96), q = CGPoint(x: 190, y: 100)
        screen.move(p, held: false)
        screen.click(p)
        screen.scroll(p, dx: 0, dy: 3, precise: true)
        screen.down(p, button: 0, clicks: 1, modifiers: 0)
        screen.move(q, held: true)
        screen.up(q, button: 0, clicks: 1, modifiers: 0)
        for expected in ["hover true 10 6", "tap", "wheel 10 6", "drag 10 6 false", "drag 10 6 true"] {
            XCTAssertTrue(events.contains(expected), "\(events)")
        }
        XCTAssertNil(screen.hit(CGPoint(x: 120, y: 100), Screen.interactive))
    }

    func testAScrolledChildKeepsItsLocalHitAndAccessFrame() throws {
        let screen = try open("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40)
                Rect().frame(width: 40, height: 20).onTap { emit("tap") }.accessibilityLabel("Row")
                Rect().frame(width: 40, height: 120)
            }
        }.frame(width: 40, height: 60).transform(matrix: [1, 0, 0.5, 1, 60, 0])
        """)
        _ = draw(screen)
        let center = CGPoint(x: 180, y: 100)
        screen.scroll(center, dx: 0, dy: -20, precise: true)
        _ = draw(screen, at: 1)
        point(try XCTUnwrap(screen.hit(center, Screen.interactive)).local, 20, 10)
        let frame = try XCTUnwrap(screen.accessNodes().first { $0.label == "Row" }).frame
        point(frame.origin, 155, 90)
        point(CGPoint(x: frame.maxX, y: frame.maxY), 205, 110)
    }

    func testAReversedFaceIsDifferentFromAMirror() throws {
        let screen = try face(".transform(matrix: m).backface(false)")
        screen.show(["m": [-1, 0, 0, 1, 0, 0]])
        point(try XCTUnwrap(draw(screen)).apply(.zero), 140, 90)
        screen.show(["m": [-1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1]])
        XCTAssertNil(draw(screen))
        XCTAssertNil(screen.hit(CGPoint(x: 120, y: 100), Screen.interactive))
    }

    func testMatrixKeyframesPlayAloneAndReturnToTheModel() throws {
        let screen = try face("""
        .keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0.5, 1, 40, 0], [1, 0, 0, 1, 0, 10]],
                   times: [0, 0.25, 1], duration: 2, curve: "easeIn", matrixCurve: "linear")
        """)
        _ = draw(screen)
        point(try XCTUnwrap(draw(screen, at: 0.5)).apply(.zero), 135, 90)
        point(try XCTUnwrap(draw(screen, at: 1.25)).apply(.zero), 117.5, 95)
        point(try XCTUnwrap(draw(screen, at: 3)).apply(.zero), 100, 90)
    }

    func testAnimationCanRemoveAndRetargetAMatrix() throws {
        let screen = try face(".transform(matrix: m).animation(1, curve: \"linear\")")
        _ = draw(screen)
        screen.show(["m": [1, 0, 1, 1, 60, 0]])
        for time in [1, 1.1, 1.2, 1.4] { _ = draw(screen, at: time) }
        point(try XCTUnwrap(draw(screen, at: 1.5)).apply(.zero), 125, 90)
        screen.show(["m": .null])
        _ = draw(screen, at: 1.5)
        point(try XCTUnwrap(draw(screen, at: 2)).apply(.zero), 112.5, 90)
        point(try XCTUnwrap(draw(screen, at: 3)).apply(.zero), 100, 90)
    }

    func testWithAnimationMixesTheMatrix() throws {
        let source = """
        state m = [1, 0, 0, 1, 0, 0]
        on turn() { withAnimation(1) { m = [1, 0, 1, 1, 60, 0] } }
        ZStack { ZStack { Media("ink").frame(width: 40, height: 20) }.frame(width: 40, height: 20).transform(matrix: m).onTap {} }.frame(width: 240, height: 200)
        """
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        var now = 0.0
        screen.clock.uptime = { now }
        _ = draw(screen)
        now = 1
        XCTAssertTrue(screen.send("turn"))
        point(try XCTUnwrap(draw(screen, at: 1)).apply(.zero), 100, 90)
        point(try XCTUnwrap(screen.hit(CGPoint(x: 180, y: 100), Screen.interactive)).local, 20, 10)
        now = 1.5
        let half = try XCTUnwrap(draw(screen, at: 1.5)).apply(.zero)
        XCTAssertGreaterThan(half.x, 105)
        XCTAssertLessThan(half.x, 145)
        now = 3
        point(try XCTUnwrap(draw(screen, at: 3)).apply(.zero), 150, 90)
    }

    func testAMovingViewFollowsItsMatrix() throws {
        let slanted = "[1, 0, 1, 1, 60, 0]"
        let ways: [(look: String, slant: ((Double) -> Double)?, last: Double)] = [
            (".transform(matrix: m).animation(1, curve: \"linear\")", { $0 - 1.25 }, 1),
            (".transform(matrix: m)", nil, 1),
            (".keyframes(matrix: [[1, 0, 0, 1, 0, 0], \(slanted)], duration: 4, curve: \"linear\")", { $0 / 4 }, 0),
        ]
        for way in ways {
            let source = """
            state gap = 0
            state m = [1, 0, 0, 1, 0, 0]
            on slide() { withAnimation(2) { gap = 100 - gap } }
            on turn() { withAnimation(1) { m = \(slanted) } }
            HStack(spacing: 0) {
                Rect().frame(width: gap, height: 20)
                ZStack { Media("ink").frame(width: 40, height: 20) }.frame(width: 40, height: 20)\(way.look)
            }.frame(width: 240, height: 200)
            """
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            var now = 0.0
            screen.clock.uptime = { now }
            func shown(at time: Double) throws -> (slant: Double, place: Double) {
                now = time
                let pose = try XCTUnwrap(draw(screen, at: time))
                return (pose.c, Double(pose.apply(CGPoint(x: 20, y: 10)).x) - 60 * pose.c)
            }
            _ = try shown(at: 0)
            now = 1
            XCTAssertTrue(screen.send("slide"))
            for time in [1, 1.1, 1.2] { _ = try shown(at: time) }
            now = 1.25
            XCTAssertTrue(screen.send("turn"))
            var before = try shown(at: 1.25)
            for time in [1.4, 1.6, 1.8] {
                let next = try shown(at: time)
                XCTAssertGreaterThan(next.place, before.place, way.look)
                XCTAssertGreaterThan(next.slant, before.slant, way.look)
                if let slant = way.slant { XCTAssertEqual(next.slant, slant(time), accuracy: 1e-7, way.look) }
                before = next
            }
            _ = try shown(at: 5)
            XCTAssertTrue(screen.send("slide"))
            before = try shown(at: 5)
            for time in [5.2, 5.4, 5.6] {
                let next = try shown(at: time)
                XCTAssertLessThan(next.place, before.place, way.look)
                XCTAssertEqual(next.slant, way.last, accuracy: 1e-7, way.look)
                before = next
            }
        }
    }

    func testKeyframeMatrixComesBeforeTheModelAndMatchingOffsetsComeLast() throws {
        let screen = try face("""
        .transform(matrix: [2, 0, 0, 1, 5, 0]).offset(x: 7)
        .keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 20, 0]], x: [0, 6], y: [0, 8], duration: 1, curve: "linear")
        """)
        _ = draw(screen)
        point(try XCTUnwrap(draw(screen, at: 0.5)).apply(.zero), 115, 94)
        point(try XCTUnwrap(draw(screen, at: 2)).apply(.zero), 92, 90)
        let other = try face(".keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 40, 0]], x: [0, 60, 0], duration: 1, curve: \"linear\")")
        _ = draw(other)
        point(try XCTUnwrap(draw(other, at: 0.5)).apply(.zero), 180, 90)
    }

    func testACurveThatOvershootsStaysBetweenItsTwoMatrices() throws {
        let screen = try face("""
        .keyframes(matrix: [[1, 0, 0, 1, 0, 0], [1, 0, 0, 1, 40, 0], [1, 0, 0, 1, 40, 60]], curves: [[0.3, 2, 0.7, 2], "linear"], duration: 2)
        """)
        _ = draw(screen)
        let place = try XCTUnwrap(draw(screen, at: 0.6)).apply(.zero)
        XCTAssertGreaterThan(place.x, 141)
        XCTAssertEqual(place.y, 90)
    }

    private func pointed(_ modifiers: String) throws -> (screen: Screen, pose: Affine) {
        let screen = try face(modifiers)
        _ = draw(screen)
        screen.move(CGPoint(x: 130, y: 105), held: false)
        for i in 1...120 { _ = draw(screen, at: Double(i) / 60) }
        return (screen, try XCTUnwrap(draw(screen, at: 3)))
    }

    func testThePointerMovesThePictureBeforeTheMatrixAndLeavesTheClicks() throws {
        let (screen, pose) = try pointed(".pointerTransform(parallaxX: 40, raw: true).transform(matrix: [2, 0, 0, 1, 0, 0])")
        point(pose.apply(.zero), 120, 90)
        XCTAssertTrue(captured)
        point(try XCTUnwrap(screen.hit(CGPoint(x: 100, y: 100), Screen.interactive)).local, 10, 10)
        XCTAssertNil(screen.hit(CGPoint(x: 180, y: 100), Screen.interactive))
    }

    func testAPointerTiltIsTheSameUnderAnIdentityMatrix() throws {
        let tilt = ".pointerTransform(pitch: 10, yaw: 30, perspective: 200, raw: true)"
        let pose = try pointed(tilt).pose, stretched = captured, same = try pointed(tilt + ".transform(matrix: [1, 0, 0, 1, 0, 0])").pose
        XCTAssertLessThan(pose.a, 0.99)
        XCTAssertTrue(stretched && captured)
        for corner in [CGPoint.zero, CGPoint(x: 40, y: 20)] {
            let place = pose.apply(corner)
            point(same.apply(corner), Double(place.x), Double(place.y))
        }
    }

    func testAPressShrinksTheViewBeforeItsMatrix() throws {
        let screen = try face(".pressScale(0.5).transform(matrix: [2, 0, 0.5, 1, 30, 0])")
        point(try XCTUnwrap(draw(screen)).apply(.zero), 105, 90)
        screen.down(CGPoint(x: 150, y: 100), button: 0, clicks: 1, modifiers: 0)
        _ = draw(screen)
        point(try XCTUnwrap(draw(screen, at: 1)).apply(.zero), 127.5, 95)
    }

    func testASwipedRowMovesAlongItsMatrix() throws {
        let reportsLift = Screen.reportsLift
        Screen.reportsLift = true
        defer { Screen.reportsLift = reportsLift }
        let screen = try open("""
        ZStack { Media("ink").frame(width: 100, height: 40) }.frame(width: 100, height: 40).id("row")
            .reveal(leading: [["id": "read", "title": "Read"]]) { }.transform(matrix: [1, 0.5, 0, 1, 0, 0])
        """)
        var now = 0.0
        screen.clock.uptime = { now }
        point(try XCTUnwrap(draw(screen)).apply(.zero), 70, 55)
        for _ in 0..<10 {
            now += 0.05
            screen.scroll(CGPoint(x: 120, y: 100), dx: 5, dy: 0, precise: true)
        }
        let place = try XCTUnwrap(draw(screen, at: now)).apply(CGPoint(x: 90, y: 30))
        XCTAssertGreaterThan(place.x, 180)
        XCTAssertEqual(place.y, 50 + place.x / 2, accuracy: 1e-7)
        point(try XCTUnwrap(screen.hit(place) { $0.style.id == "row" }).local, 90, 30)
    }

    func testDayAndNightPicturesOfSlantedContentsAndClips() throws {
        let folder = try temporaryFolder()
        try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGNgYGD4//8/AAYBAv4CsjmuAAAAAElFTkSuQmCC")).write(to: folder.appendingPathComponent("two.png"))
        let media = folder.appendingPathComponent("media.json")
        try Data(#"{"two": "two.png"}"#.utf8).write(to: media)
        let file = folder.appendingPathComponent("page.loom"), output = folder.appendingPathComponent("shot.png")
        for theme in ["Day", "Night"] {
            func shot(_ body: String, _ modifier: String = "") throws -> Data {
                try Data("ZStack { \(body)\(modifier) }.fillWidth().fillHeight().background(.background)".utf8).write(to: file)
                let options = try Options([file.path, "--media", media.path, "--theme", theme, "--size", "160x120", "--scale", "1", "--wait", "0.1", "--shot", output.path])
                let screen = try Screen(options)
                screen.clock.uptime = { 0 }
                XCTAssertTrue(try Desktop.run(screen, options))
                return try Data(contentsOf: output)
            }
            let slant = ".transform(matrix: [1, 0, 0.5, 1, 0, 0])"
            let views = [
                "Text(\"Loom\").font(24).foreground(.text)",
                "Image(\"two\").contentMode(\"stretch\").frame(width: 60, height: 40)",
                "Rect().frame(width: 60, height: 40).gradient(colors: [.accent, .red]).border(.text, width: 3)",
                "Rect().fill(.accent).frame(width: 60, height: 40).shadow(radius: 6, y: 8)",
                "Path(\"M0 0 L60 20 L0 40 Z\").frame(width: 60, height: 40).fill(.accent)"
            ]
            for view in views {
                let base = try shot(view), tilted = try shot(view, slant)
                XCTAssertNotEqual(tilted, base, view)
                XCTAssertNotEqual(tilted, try shot(view, ".transform(matrix: [1, 0, -0.5, 1, 0, 0])"), view)
                XCTAssertEqual(base, try shot(view, ".transform(matrix: [1, 0, 0, 1, 0, 0])"), view)
                XCTAssertEqual(tilted, try shot(view, ".transform(matrix: [1, 0, 0, 0, 0.5, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1])"), view)
            }
            XCTAssertEqual(try shot(views[0], ".keyframes(matrix: [[2, 0, 0, 1, 0, 0], [2, 0, 0, 1, 0, 0]], duration: 1).scrub(by: 0.5)"),
                           try shot(views[0], ".transform(matrix: [2, 0, 0, 1, 0, 0])"))
            let blended = "Rect().fill(.accent).frame(width: 30, height: 40).cornerRadius(10).blend(\"multiply\")"
            func over(_ modifier: String) throws -> Data { try shot("Rect().fill(.red).frame(width: 60, height: 60)\n\(blended)\(modifier)") }
            XCTAssertEqual(try over(".transform(matrix: [2, 0, 0, 1, 0, 0])"), try over(".scale(x: 2, y: 1)"))
            let box = "Rect().fill(.accent).frame(width: 40, height: 40)"
            let hidden = "ZStack { \(box).transform(matrix: [1, 0, 0, 1, 50, 0]) }.frame(width: 40, height: 40)"
            XCTAssertEqual(try shot(hidden, ".clip()"), try shot("ZStack {}"))
            XCTAssertNotEqual(try shot(hidden), try shot("ZStack {}"))
        }
    }
}

@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import Loom3D
import LoomCompiler
import LoomCore
import XCTest

final class ScenePanelTests: ScreenTestCase {
    override var holdsClock: Bool { true }

    private func scene(_ nodes: String, camera: String = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])") -> String {
        "Scene3D(camera: \(camera), background: \"#000000\") { \(nodes) }.frame(width: 200, height: 200)"
    }

    private func panel(_ views: String, _ look: String = ".material(.unlit)") -> String {
        "Panel3D(.texture, width: 2) { \(views) }.frame(width: 100, height: 100)\(look)"
    }

    private func pixel(_ screen: Screen, _ x: Int, _ y: Int) throws -> [UInt8] {
        let picture = try XCTUnwrap(screen.scenes?.picture(0)), at = (y * picture.width + x) * 4
        return Array(picture.pixels[at..<at + 4])
    }

    private var initialDraws: UInt64 = 0

    override func setUp() {
        super.setUp()
        initialDraws = loom_panel_draws()
    }

    private func drawings(_ screen: Screen) throws -> Int {
        _ = try XCTUnwrap(screen.scenes?.panels)
        return Int(loom_panel_draws() &- initialDraws)
    }

    func testTheViewsOfAPanelAreInTheScene() throws {
        let views = "HStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 50, height: 100); VStack(spacing: 0) { Rect().fill(\"#00ff00\").frame(width: 50, height: 50); Rect().fill(\"#0000ff\").frame(width: 50, height: 50) } }"
        let screen = try open(scene(panel(views)))
        XCTAssertEqual(try pixel(screen, 75, 100), [255, 0, 0, 255])
        XCTAssertEqual(try pixel(screen, 125, 75), [0, 255, 0, 255])
        XCTAssertEqual(try pixel(screen, 125, 125), [0, 0, 255, 255])
        XCTAssertEqual(try pixel(screen, 20, 100), [0, 0, 0, 255])
    }

    func testAFadedRoundedAndTurnedViewIsDrawnLikeInTheWindow() throws {
        let views = "ZStack { Rect().fill(\"#ffffff\").frame(width: 100, height: 100); Rect().fill(\"#ff0000\").frame(width: 40, height: 40).rotation(45).opacity(0.5) }"
        let screen = try open(scene(panel(views, ".cornerRadius(50).clip().material(.unlit)")))
        XCTAssertEqual(try pixel(screen, 54, 54), [0, 0, 0, 255])
        let middle = try pixel(screen, 100, 100), corner = try pixel(screen, 120, 120)
        XCTAssertEqual(middle[0], 255)
        XCTAssertEqual(Int(middle[1]), 128, accuracy: 1)
        XCTAssertEqual(Int(corner[1]), 255, accuracy: 1)
        XCTAssertEqual(Int(try pixel(screen, 124, 100)[1]), 128, accuracy: 1)
    }

    func testAViewWithDepthIsATrapezoidInAPanel() throws {
        func heights(_ perspective: Int) throws -> (left: Int, right: Int) {
            let screen = try make(scene(panel("Rect().fill(\"#ff0000\").frame(width: 80, height: 60).rotation3D(45, axis: \"y\", perspective: \(perspective))")))
            let picture = try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--size", "200,200", "--scale", "1"])))
            func height(_ x: Int) -> Int { (0..<picture.height).filter { picture.rgb(x, $0).r > 127 }.count }
            return (height(76), height(116))
        }
        let flat = try heights(100_000), deep = try heights(120)
        XCTAssertEqual(flat.left, 60, accuracy: 1)
        XCTAssertEqual(flat.right, 60, accuracy: 1)
        XCTAssertGreaterThan(deep.left, deep.right + 10)
    }

    func testAPanelIsDrawnAgainOnlyWhenItsViewsChange() throws {
        let screen = try open("state on = false\nstate other = 0\nVStack { " + scene(panel("Rect().fill(on ? \"#00ff00\" : \"#ff0000\")") + "; " + panel("Rect().fill(\"#0000ff\")", ".position([5, 0, 0])"))
            + "; Rect().frame(width: other + 1, height: 1) }")
        XCTAssertEqual(try drawings(screen), 2)
        XCTAssertNil(screen.clock.next)
        screen.frame(size, scale: 1, time: 1)
        screen.runtime.set("other", .int(5))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(try drawings(screen), 2)
        screen.runtime.set("on", .bool(true))
        screen.frame(size, scale: 1, time: 3)
        XCTAssertEqual(try drawings(screen), 3)
        XCTAssertEqual(try pixel(screen, 100, 90), [0, 255, 0, 255])
        XCTAssertNil(screen.clock.next)
        XCTAssertEqual(screen.scenes?.isRunning, false)
    }

    func testAPanelFollowsAnAnimationInItsViewsToTheEnd() throws {
        let screen = try open("state wide = false\n" + scene(panel("Rect().fill(\"#ff0000\").frame(width: wide ? 100 : 20, height: 100).animation(.linear(0.2))")))
        XCTAssertEqual(try pixel(screen, 60, 100)[0], 0)
        screen.runtime.set("wide", .bool(true))
        for step in 0...20 { screen.frame(size, scale: 1, time: 1 + Double(step) / 60) }
        XCTAssertEqual(try pixel(screen, 60, 100)[0], 255)
        let count = try drawings(screen)
        XCTAssertGreaterThan(count, 6)
        for step in 0...5 { screen.frame(size, scale: 1, time: 2 + Double(step) / 60) }
        XCTAssertEqual(try drawings(screen), count)
    }

    private let button = "Rect().fill(\"#ff0000\").frame(width: 40, height: 40).onTap { emit(\"tap\", round(x), round(y)) }"

    func testATapReachesAViewThroughThePerspective() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let screen = try open(scene(panel("\(button)", ".rotation([0, 30, 0])"), camera: camera))
        let scenes = try XCTUnwrap(screen.scenes), element = try XCTUnwrap(screen.runtime.root.children.first)
        let projection = try XCTUnwrap(scenes.panels?.driver?.panelProjection(of: element))
        var taps = 0
        for y in stride(from: 5.0, to: 200, by: 10) {
            for x in stride(from: 5.0, to: 200, by: 10) {
                events = []
                screen.click(CGPoint(x: x, y: y))
                let local = projection.unproject(CGPoint(x: x, y: y)).map { CGPoint(x: $0.x - 30, y: $0.y - 30) }
                let expected = local.flatMap { $0.x >= 0 && $0.y >= 0 && $0.x < 40 && $0.y < 40 ? "tap \(Int($0.x.rounded())) \(Int($0.y.rounded()))" : nil }
                XCTAssertEqual(events, expected.map { [$0] } ?? [], "\(x) \(y)")
                taps += events.count
            }
        }
        XCTAssertGreaterThan(taps, 3)
    }

    func testFocusAndAccessibilityFramesStayStillWhenThePointerMovesOverAPerspectivePanel() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = "Button(\"Focus\") { }.frame(width: 40, height: 40).id(\"focus\")"
        let screen = try open(scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        let projection = try XCTUnwrap(screen.scenes?.panels?.driver?.panelProjection(of: element))
        func assertFrame(_ actual: CGRect, _ expected: CGRect, file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertEqual(actual.minX, expected.minX, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.minY, expected.minY, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.width, expected.width, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.height, expected.height, accuracy: 1e-6, file: file, line: line)
        }

        let middle = CGPoint(x: element.frame.width / 2, y: element.frame.height / 2)
        screen.move(try projected(by: projection, middle), held: false)
        screen.key("tab", modifiers: 0)
        let control = try XCTUnwrap(screen.focused)
        XCTAssertEqual(control.style.id, "focus")
        let local = CGRect(origin: .zero, size: control.frame.size)
        let centerFrame = screen.window(control).bounds(local)
        let ring = try XCTUnwrap(screen.focusRing)
        let access = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control })
        XCTAssertFalse(access.frame.isEmpty)
        XCTAssertTrue(access.focused)
        assertFrame(ring.frame, centerFrame.insetBy(dx: -3, dy: -3))
        assertFrame(access.frame, centerFrame)

        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            let image = try projected(by: projection, point)
            screen.move(image, held: false)
            let pointerFrame = screen.window(control).bounds(local)
            XCTAssertGreaterThan(abs(pointerFrame.width - centerFrame.width) + abs(pointerFrame.height - centerFrame.height), 0.1)
            assertFrame(try XCTUnwrap(screen.focusRing).frame, ring.frame)
            let node = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control })
            assertFrame(node.frame, access.frame)
            XCTAssertTrue(node.focused)
            XCTAssertEqual(screen.window(control).bounds(local), pointerFrame)
        }
    }

    func testOffCenterNestedControlKeepsItsProjectedCenterAsThePointerMoves() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = """
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Rect().frame(width: 20, height: 20)
                Button("Focus") { }.frame(width: 20, height: 20).id("focus")
            }.frame(width: 40, height: 20).rotation(90).offset(x: 25, y: -18).id("turned")
        }.frame(width: 100, height: 100).id("container")
        """
        let screen = try open(scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        let projection = try XCTUnwrap(screen.scenes?.panels?.driver?.panelProjection(of: element))
        screen.key("tab", modifiers: 0)
        let control = try XCTUnwrap(screen.focused)
        let row = try XCTUnwrap(control.parent)
        let container = try XCTUnwrap(row.parent)
        XCTAssertEqual(control.style.id, "focus")
        XCTAssertEqual(row.style.id, "turned")
        XCTAssertEqual(container.style.id, "container")
        XCTAssertTrue(container.parent === element)

        let relativeX = control.frame.midX - row.frame.width / 2
        let relativeY = control.frame.midY - row.frame.height / 2
        let expected = CGPoint(x: container.frame.minX + row.frame.midX - relativeY + 25,
                               y: container.frame.minY + row.frame.midY + relativeX - 18)
        XCTAssertGreaterThan(abs(expected.x - element.frame.width / 2) + abs(expected.y - element.frame.height / 2), 20)
        func checkCenter(_ rect: CGRect, file: StaticString = #filePath, line: UInt = #line) throws {
            XCTAssertFalse(rect.isEmpty, file: file, line: line)
            let local = try XCTUnwrap(projection.unproject(CGPoint(x: rect.midX, y: rect.midY)), file: file, line: line)
            XCTAssertEqual(local.x, expected.x, accuracy: 1e-5, file: file, line: line)
            XCTAssertEqual(local.y, expected.y, accuracy: 1e-5, file: file, line: line)
        }

        let firstRing = try XCTUnwrap(screen.focusRing).frame
        let firstNode = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
        try checkCenter(firstRing)
        try checkCenter(firstNode)
        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            let t = try XCTUnwrap(projection.tangent(at: point))
            let x = Double(point.x), y = Double(point.y)
            screen.move(CGPoint(x: t.a * x + t.c * y + t.tx, y: t.b * x + t.d * y + t.ty), held: false)
            let ring = try XCTUnwrap(screen.focusRing).frame
            let node = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
            try checkCenter(ring)
            try checkCenter(node)
            XCTAssertEqual(ring, firstRing)
            XCTAssertEqual(node, firstNode)
        }
    }

    func testPaddedSliderAccessibilityKeepsItsLayerFrameWhenThePointerMoves() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = "Slider(value: $value, min: 0, max: 1).padding(leading: 12, top: 8).frame(width: 60, height: 40).id(\"slider\")"
        let screen = try open("state value = 0.0\n" + scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        let projection = try XCTUnwrap(screen.scenes?.panels?.driver?.panelProjection(of: element))
        let control = try XCTUnwrap(screen.element(withId: "slider"))
        XCTAssertTrue(control.parent === element)
        XCTAssertGreaterThan(control.frame.width, control.layerFrame.width)
        XCTAssertGreaterThan(control.frame.height, control.layerFrame.height)
        let middle = CGPoint(x: control.layerFrame.midX, y: control.layerFrame.midY)
        screen.move(try projected(by: projection, middle), held: false)
        let local = CGRect(origin: .zero, size: control.layerFrame.size)
        let initial = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
        XCTAssertFalse(initial.isEmpty)
        let expected = screen.layer(control).bounds(local)
        XCTAssertEqual(initial.minX, expected.minX, accuracy: 1e-6)
        XCTAssertEqual(initial.minY, expected.minY, accuracy: 1e-6)
        XCTAssertEqual(initial.width, expected.width, accuracy: 1e-6)
        XCTAssertEqual(initial.height, expected.height, accuracy: 1e-6)
        let localCenter = try XCTUnwrap(projection.unproject(CGPoint(x: initial.midX, y: initial.midY)))
        XCTAssertEqual(localCenter.x, middle.x, accuracy: 1e-5)
        XCTAssertEqual(localCenter.y, middle.y, accuracy: 1e-5)
        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            screen.move(try projected(by: projection, point), held: false)
            let native = screen.layer(control).bounds(local)
            let actual = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
            XCTAssertEqual(actual, initial)
            XCTAssertGreaterThan(abs(native.width - initial.width) + abs(native.height - initial.height), 0.1)
        }
    }

    func testASlantedViewInAPanelIsDrawnAndTappedInItsPlace() throws {
        let screen = try open(scene(panel(button.replacingOccurrences(of: ".onTap", with: ".transform(matrix: [1, 0, 1, 1, 0, 0]).onTap"))))
        for (x, y, tap) in [(64.0, 82.0, "tap 2 2"), (100, 100, "tap 20 20"), (134, 118, "tap 36 38"), (84, 118, nil), (116, 82, nil)] {
            events = []
            screen.click(CGPoint(x: x, y: y))
            XCTAssertEqual(events, tap.map { [$0] } ?? [], "\(x) \(y)")
            XCTAssertEqual(try pixel(screen, Int(x), Int(y))[0], tap == nil ? 0 : 255, "\(x) \(y)")
        }
    }

    func testTheNearestSolidPanelTakesTheTap() throws {
        func make(_ cover: String) throws -> Screen {
            try self.open(scene(panel(button) + "; " + panel(cover, ".position([0, 0, 1])")))
        }
        for (cover, expected) in [("Rect().fill(\"#ffffff\")", []), ("Rect().fill(.clear)", ["tap 20 20"])] {
            events = []
            let screen = try make(cover)
            screen.click(CGPoint(x: 100, y: 100))
            XCTAssertEqual(events, expected, cover)
        }
    }

    func testOnlyInteractiveViewsOfAPanelKeepATapFromTheScene() throws {
        for (look, expected) in [("", ["tap 20 20", "tap3d"]), (".hoverable(false)", ["tap3d", "tap3d"])] {
            events = []
            let screen = try open("on tap3d(id, x, y, z) { emit(\"tap3d\") }\n" + scene("Mesh(.box).size([4, 4, 0.2]).position([0, 0, -1]); " + panel(button, look)))
            screen.click(CGPoint(x: 100, y: 100))
            screen.click(CGPoint(x: 60, y: 60))
            XCTAssertEqual(events, expected, look)
        }
    }

    func testASliderInAPanelFollowsTheDragThroughTheProjection() throws {
        let screen = try open("state value = 0.0\n" + scene(panel("Slider(value: $value, min: 0, max: 1).frame(width: 100, height: 40)")))
        screen.down(CGPoint(x: 80, y: 100), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 100, y: 100), held: true)
        XCTAssertTrue(screen.awaitsFrame)
        XCTAssertEqual(try XCTUnwrap(screen.runtime.value(of: "value")?.asDouble), 0.5, accuracy: 0.02)
        screen.up(CGPoint(x: 100, y: 100), button: 0, clicks: 1, modifiers: 0)
    }

    func testAMouseMoveOverAPanelAsksForAFrameOnlyWhenItChangesItsViews() throws {
        let views = "VStack(spacing: 0) { Rect().fill(\"#ff0000\").hoverColor(\"#00ff00\").frame(width: 100, height: 50); Rect().fill(\"#0000ff\").frame(width: 100, height: 50) }"
        let screen = try open(scene(panel(views)))
        func asks(_ x: Double, _ y: Double) -> Bool {
            screen.move(CGPoint(x: x, y: y), held: false)
            return screen.awaitsFrame
        }
        _ = asks(100, 125)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(asks(110, 125))
        XCTAssertFalse(asks(20, 20))
        XCTAssertTrue(asks(100, 75))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(try pixel(screen, 100, 75), [0, 255, 0, 255])
        XCTAssertFalse(asks(120, 80))
        XCTAssertTrue(asks(120, 125))
        screen.frame(size, scale: 1, time: 3)
        XCTAssertEqual(try pixel(screen, 100, 75), [255, 0, 0, 255])
        XCTAssertFalse(asks(120, 130))
        XCTAssertEqual(try drawings(screen), 3)
    }

    func testAHiddenSceneGivesBackThePicturesAndDrawsThemAgain() throws {
        let screen = try open("state shown = true\nVStack { " + scene(panel("Rect().fill(\"#ff0000\")")) + ".hidden(!shown) }")
        XCTAssertGreaterThan(try XCTUnwrap(screen.scenes).bufferBytes, 200 * 200 * 4 + 100 * 100 * 4)
        screen.runtime.set("shown", .bool(false))
        screen.frame(size, scale: 1, time: 1)
        XCTAssertLessThan(try XCTUnwrap(screen.scenes).bufferBytes, 1000)
        screen.runtime.set("shown", .bool(true))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(try drawings(screen), 2)
        XCTAssertEqual(try pixel(screen, 100, 100), [255, 0, 0, 255])
    }

    func testAPanelThatTradesPlacesWithAnotherIsDrawnAgain() throws {
        let screen = try make("state first = true\n" + scene(panel("Rect().fill(\"#ff0000\")", ".visible(first).material(.unlit)") + "; " + panel("Rect().fill(\"#00ff00\")", ".visible(!first).material(.unlit)")))
        for (time, first) in [true, false, true].enumerated() {
            screen.runtime.set("first", .bool(first))
            screen.frame(size, scale: 1, time: Double(time))
            XCTAssertEqual(try pixel(screen, 100, 100), first ? [255, 0, 0, 255] : [0, 255, 0, 255])
        }
        XCTAssertEqual(try drawings(screen), 3)
    }

    func testOnlyTheFirstSceneHoldsPanelsAndASceneWithoutThemKeepsNone() throws {
        let views = scene(panel("Rect().fill(\"#ff0000\")")).replacingOccurrences(of: "height: 200)", with: "height: 100)")
        let screen = try open("VStack(spacing: 0) { \(views); \(views) }")
        XCTAssertEqual(try drawings(screen), 1)
        let plain = try open(scene("Mesh(.box)"))
        XCTAssertNotNil(plain.scenes)
        XCTAssertNil(plain.scenes?.panels)
    }

    func testBodiesBesideAPanelAreDrawnAsWithoutIt() throws {
        func shot(_ node: String, body: String = ".body(.soft)", links: String = ", links: 6, width: 8") throws -> Data {
            let screen = try make("""
            VStack(spacing: 0) {
                Physics(gravity: [0, 0], paused: true) {
                    VStack { }.frame(width: 60, height: 60).background("#ff0000").offset(x: 20, y: 20)\(body)
                    Circle().fill("#00ff00").frame(width: 20, height: 20).offset(x: 150, y: 70).body(.dynamic).joint(kind: .rope, anchor: [120, 10]\(links))
                }.frame(width: 200, height: 100)
                Scene3D(camera: .ortho(size: 4)) { \(node).visible(false) }.frame(width: 200, height: 100)
            }
            """)
            let picture = try pictureData(screen)
            XCTAssertEqual(screen.scenes?.panels == nil, node == "Mesh(.box)")
            return picture
        }
        let beside = panel("Rect()", ""), drawn = try shot(beside)
        XCTAssertEqual(drawn, try shot("Mesh(.box)"))
        XCTAssertNotEqual(drawn, try shot(beside, body: ""))
        XCTAssertNotEqual(drawn, try shot(beside, links: ""))
    }

    func testALayersPanelIsNotDrawnAndTakesNoTap() throws {
        let screen = try open(scene("Panel3D(width: 2) { \(button) }.frame(width: 100, height: 100)"))
        screen.click(CGPoint(x: 100, y: 100))
        XCTAssertEqual(events, [])
        XCTAssertEqual(try pixel(screen, 100, 100), [0, 0, 0, 255])
    }

    private func projected(by projection: PanelProjection3D, _ point: CGPoint) throws -> CGPoint {
        let t = try XCTUnwrap(projection.tangent(at: point))
        return CGPoint(x: t.a * point.x + t.c * point.y + t.tx, y: t.b * point.x + t.d * point.y + t.ty)
    }
}

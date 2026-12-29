@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ThumbLensTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 400, height: 70) }
    private let slider = #"StepSlider(value: step, steps: ["1h", "1d", "1w", "Never"]).padding(h: 14, v: 12).fillWidth().onChange { step = newValue }"#
    private let toggle = "ZStack { Toggle(isOn: $on).frame(width: 44, height: 24) }.fillWidth().fillHeight()"
    private let sides: [KeyPath<CGRect, CGFloat>] = [\.minX, \.minY, \.width, \.height]
    private var programs = 0

    override func setUp() {
        GlassSetting.requested = .gpui
        GlassSetting.supported = { true }
    }

    override func tearDown() {
        GlassSetting.requested = nil
        LoomStandardLibrary.reduceMotionOverride = nil
        Desktop.draw = nil
    }

    private func open(_ control: String) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("state step = 0\nstate on = false\n\(control)"), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        screen.painter.glass.keyWindow = { true }
        screen.painter.glass.send = { [unowned self] in
            programs += $0.isEmpty ? 0 : 1
            return true
        }
        draw(screen, at: 0)
        return screen
    }

    private func draw(_ screen: Screen, at time: Double) { screen.frame(size, scale: 1, time: time) }

    private func find(_ kind: NodeKind, in screen: Screen) throws -> Element {
        func search(_ e: Element) -> Element? { e.kind == kind ? e : e.children.lazy.compactMap(search).first }
        return try XCTUnwrap(search(screen.runtime.root))
    }

    private func press(_ screen: Screen, _ x: CGFloat, y: CGFloat = 47) { screen.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func release(_ screen: Screen, _ x: CGFloat, y: CGFloat = 47) { screen.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func openSlider() throws -> (screen: Screen, track: LoomStepSliderGeometry) {
        let screen = try open(slider)
        return (screen, screen.painter.track(try find(.stepSlider, in: screen)))
    }

    private func thumb(_ screen: Screen) throws -> StepThumb { try XCTUnwrap(screen.painter.stepThumbs.values.first) }

    private func slide(_ screen: Screen) throws -> SwitchSlide { try XCTUnwrap(screen.painter.look(find(.toggle, in: screen)).slide) }

    private func lifted(_ thumb: CGRect) -> CGRect { thumb.insetBy(dx: -7, dy: -4) }

    private func assertMoves(_ look: (Double) -> ThumbLens.Look?, from: CGRect, to: CGRect, lift: (Double, Double), shares: [(steps: Double, share: Double)], since start: Double, line: UInt = #line) throws {
        for (steps, share) in shares {
            let shown = try XCTUnwrap(look(start + steps / 300), line: line)
            XCTAssertTrue(shown.moves, line: line)
            XCTAssertEqual(shown.lift, lift.0 + (lift.1 - lift.0) * share, accuracy: 2e-4, line: line)
            for side in sides {
                let start = Double(from[keyPath: side]), end = Double(to[keyPath: side])
                XCTAssertEqual(Double(shown.frame[keyPath: side]), start + (end - start) * share, accuracy: 0.03, line: line)
            }
        }
    }

    private let travel = [(15.5, 0.2446), (30.5, 0.5507), (60.5, 0.8742), (90.5, 0.9686)]
    private let growth = [(15.5, 0.3857), (30.5, 0.7278), (60.5, 0.9571), (90.5, 0.9937)]

    func testAPressAndAReleaseMoveTheLensOfAStepSliderWithTheSpringsOfTheMac() throws {
        let (screen, track) = try openSlider(), rest = [0, 2].map { track.thumbRect(at: $0) }
        press(screen, track.center(2))
        let look = { (time: Double) in screen.painter.stepThumbs.values.first?.lens.look(at: time)?.glass }
        try assertMoves(look, from: rest[0], to: lifted(rest[1]), lift: (0, 1), shares: travel, since: 0)
        draw(screen, at: 2)
        release(screen, track.center(2))
        try assertMoves(look, from: lifted(rest[1]), to: rest[1], lift: (1, 0), shares: growth, since: 2)
        draw(screen, at: 2.1)
        XCTAssertEqual(try XCTUnwrap(screen.painter.wake), 1.0 / 120, accuracy: 1e-9)
        draw(screen, at: 4)
        XCTAssertNil(screen.painter.wake)
        XCTAssertTrue(screen.painter.stepThumbs.isEmpty)
        press(screen, track.center(2))
        try assertMoves(look, from: rest[1], to: lifted(rest[1]), lift: (0, 1), shares: growth, since: 4)
    }

    func testADragPutsTheLensAtThePointerAtOnceAndAReleaseCarriesItToTheStep() throws {
        let (screen, track) = try openSlider()
        press(screen, track.center(0))
        draw(screen, at: 0.05)
        let x = track.center(1) + 20
        screen.move(CGPoint(x: x, y: 47), held: true)
        let thumb = try thumb(screen), held = lifted(track.thumbRect(at: 1).offsetBy(dx: 20, dy: 0))
        for time in [0.05, 1] {
            let look = try XCTUnwrap(thumb.lens.look(at: time)).glass
            for side in sides { XCTAssertEqual(look.frame[keyPath: side], held[keyPath: side], accuracy: 1e-6) }
            XCTAssertEqual(look.lift, 1)
            XCTAssertFalse(look.moves)
        }
        draw(screen, at: 0.1)
        XCTAssertEqual(try XCTUnwrap(screen.painter.wake), 1.0 / 120, accuracy: 1e-9)
        draw(screen, at: 1)
        XCTAssertNil(screen.painter.wake)
        release(screen, x)
        try assertMoves({ thumb.lens.look(at: $0)?.glass }, from: held, to: track.thumbRect(at: 1), lift: (1, 0), shares: travel, since: 1)
    }

    func testTheThumbOfAStepSliderFadesUnderItsLensAndBack() throws {
        let (screen, track) = try openSlider()
        func fades(_ times: [Double], _ expected: [Double], line: UInt = #line) throws {
            let thumb = try thumb(screen)
            for (time, opacity) in zip(times, expected) { XCTAssertEqual(try XCTUnwrap(thumb.lens.look(at: time)).thumb, opacity, accuracy: 1e-3, "\(time)", line: line) }
        }
        press(screen, track.center(0))
        try fades([0, 0.05, 0.1], [1, 0.6219, 0.3154])
        draw(screen, at: 0.1)
        release(screen, track.center(0))
        try fades([0.1, 0.2], [0.3154, 0.3154 + 0.6846 * 0.6846])
        draw(screen, at: 2)
        press(screen, track.center(0))
        draw(screen, at: 3)
        release(screen, track.center(0))
        try fades([3, 3.05, 3.1, 3.2], [0, 0.3781, 0.6846, 1])
    }

    func testTheLensAndTheThumbOfASwitchMoveAsOnTheMac() throws {
        let screen = try open(toggle.replacingOccurrences(of: "width: 44, height: 24", with: "width: 66, height: 36"))
        let rest = CGRect(x: -19.5, y: -12, width: 39, height: 24), held = CGRect(x: -30, y: -18, width: 60, height: 36)
        XCTAssertFalse(try slide(screen).lens.isInstalled)
        press(screen, 190, y: 35)
        draw(screen, at: 1)
        let slide = try slide(screen), look = { (time: Double) in slide.lens.look(at: time)?.glass }
        XCTAssertEqual([1, 1.05, 1.1, 1.2].map { ((slide.lens.look(at: $0)?.thumb ?? -1) * 100).rounded() }, [100, 87, 50, 0])
        try assertMoves(look, from: rest, to: held, lift: (0, 1), shares: growth, since: 1)
        release(screen, 190, y: 35)
        draw(screen, at: 3)
        XCTAssertEqual([3, 3.05, 3.1, 3.2].map { ((slide.lens.look(at: $0)?.thumb ?? -1) * 100).rounded() }, [0, 13, 50, 100])
        try assertMoves(look, from: held, to: rest, lift: (1, 0), shares: growth, since: 3)
        draw(screen, at: 5)
        XCTAssertFalse(slide.lens.isInstalled)
    }

    func testASwitchThatComesBackShowsNoOldLens() throws {
        let screen = try open("state away = false\n\(toggle).hidden(away)")
        press(screen, 190, y: 35)
        draw(screen, at: 1)
        draw(screen, at: 1.4)
        XCTAssertTrue(try slide(screen).lens.isInstalled)
        screen.show(["away": .bool(true)])
        draw(screen, at: 1.41)
        release(screen, 190, y: 35)
        screen.show(["away": .bool(false)])
        draw(screen, at: 1.42)
        XCTAssertFalse(try slide(screen).lens.isInstalled)
    }

    private func red(_ screen: Screen, _ point: CGPoint, at time: Double) throws -> Double {
        Desktop.draw = { [unowned self] _ in
            PressFades.areInstant = false
            draw(screen, at: time)
        }
        return Double(try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--scale", "1"]))).rgb(Int(point.x), Int(point.y)).r)
    }

    private func thumbPoint(_ control: String, in screen: Screen) throws -> CGPoint {
        let element = try find(control == slider ? .stepSlider : .toggle, in: screen)
        let rest = control == slider ? screen.painter.track(element).dotRect(0) : CGRect(x: 2, y: 4, width: 26, height: 16)
        return screen.layer(element).apply(CGPoint(x: rest.midX, y: rest.midY))
    }

    func testTheLensLiesOverTheThumbOfAStepSliderAndUnderThatOfASwitch() throws {
        for (control, shown) in [(slider, 0), (toggle, 127.5)] {
            let screen = try open(control), point = try thumbPoint(control, in: screen)
            screen.painter.glass.send = { [size] _ in
                Canvas().fill(CGRect(origin: .zero, size: size), Radii(0), Ink(0, 0, 0))
                return true
            }
            press(screen, point.x, y: point.y)
            _ = try red(screen, point, at: 0)
            XCTAssertEqual(try red(screen, point, at: 0.1), shown, accuracy: 3, control)
            screen.painter.glass.send = { _ in false }
            XCTAssertEqual(try red(screen, point, at: 0.1), 255, control)
        }
    }

    func testTheThumbIsDrawnWithItsFade() throws {
        for (control, opacity, shadow) in [(slider, 0.3154, 0), (toggle, 0.5, 0.12)] {
            let screen = try open(control), point = try thumbPoint(control, in: screen)
            XCTAssertEqual(try red(screen, point, at: 0), 255)
            press(screen, point.x, y: point.y)
            XCTAssertEqual(try red(screen, point, at: 0), 255)
            let half = try red(screen, point, at: 0.1), bare = try red(screen, point, at: 2), below = bare * (1 - shadow * opacity)
            XCTAssertLessThan(bare, 230, control)
            XCTAssertEqual(half, below + (255 - below) * opacity, accuracy: 3, control)
        }
    }

    func testLessMotionShowsNoLens() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        for (control, x, y) in [(slider, 200, 47), (toggle, 190, 35)] as [(String, CGFloat, CGFloat)] {
            let screen = try open(control)
            press(screen, x, y: y)
            draw(screen, at: 0.1)
            screen.move(CGPoint(x: x + 20, y: y), held: true)
            draw(screen, at: 0.2)
            XCTAssertEqual(programs, 0, control)
            release(screen, x + 20, y: y)
            draw(screen, at: 0.3)
            XCTAssertEqual(programs, 0, control)
        }
    }

    func testAPressAboveTheTrackShowsNoLens() throws {
        let screen = try open(slider)
        press(screen, 200, y: 19)
        draw(screen, at: 0.1)
        XCTAssertEqual(programs, 0)
        press(screen, 200, y: 32)
        draw(screen, at: 0.2)
        XCTAssertEqual(programs, 1)
    }

    func testTheLensGoesAtOnceWithoutMotionOrGlassAndAfterACancel() throws {
        let known = LoomStandardLibrary.reduceMotionOverride
        for (name, holds) in [("less motion", true), ("flat", true), ("cancel", false)] {
            for control in [slider, toggle] {
                let screen = try open(control), x: CGFloat = control == slider ? 200 : 190, y: CGFloat = control == slider ? 47 : 35
                press(screen, x, y: y)
                draw(screen, at: 0.1)
                XCTAssertEqual(programs, 1, name)
                switch name {
                case "less motion": LoomStandardLibrary.reduceMotionOverride = true
                case "flat": GlassSetting.requested = .flat
                default: screen.settlePress()
                }
                if holds { screen.move(CGPoint(x: x + 10, y: y), held: true) }
                programs = 0
                draw(screen, at: 0.12)
                XCTAssertEqual(programs, 0, "\(name) \(control)")
                if control == slider { XCTAssertEqual(screen.painter.stepThumbs.values.map(\.state.tracking), holds ? [true] : [], name) }
                LoomStandardLibrary.reduceMotionOverride = known
                GlassSetting.requested = .gpui
            }
        }
    }

    func testTheLensGoesWhenTheButtonWasReleasedElsewhere() throws {
        let (screen, track) = try openSlider()
        press(screen, track.center(2))
        draw(screen, at: 0.1)
        XCTAssertEqual(programs, 1)
        screen.move(CGPoint(x: track.center(2), y: 47), held: false)
        draw(screen, at: 0.12)
        XCTAssertEqual(programs, 1)
        XCTAssertFalse(try thumb(screen).lens.isInstalled)
    }

    func testTheLensStaysOnTheThumbOfASliderThatIsResized() throws {
        let screen = try open(slider), e = try find(.stepSlider, in: screen)
        press(screen, 256)
        draw(screen, at: 1)
        screen.frame(CGSize(width: 300, height: 70), scale: 1, time: 1.01)
        let look = try XCTUnwrap(try thumb(screen).lens.look(at: 1.01)).glass
        XCTAssertEqual(screen.painter.track(e).center(2), 190, accuracy: 1)
        XCTAssertEqual(look.frame, lifted(screen.painter.track(e).thumbRect(at: 2)))
        XCTAssertFalse(look.moves)
    }

    func testAStepFromTheAppOrAScreenReaderMovesTheLensAtOnce() throws {
        for reads in [false, true] {
            let (screen, track) = try openSlider(), x = track.center(2) + 20
            press(screen, x)
            draw(screen, at: 1)
            release(screen, x)
            draw(screen, at: 1.45)
            XCTAssertTrue(try thumb(screen).lens.isInstalled)
            if reads { screen.perform(try XCTUnwrap(screen.accessNodes().first), .decrement, value: .nan, text: "") } else { screen.show(["step": .int(1)]) }
            draw(screen, at: 1.46)
            XCTAssertTrue(screen.painter.stepThumbs.isEmpty, "\(reads)")
        }
    }
}

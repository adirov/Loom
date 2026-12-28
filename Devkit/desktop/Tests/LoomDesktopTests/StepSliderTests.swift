@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class StepSliderTests: XCTestCase {
    private let size = CGSize(width: 400, height: 70)
    private var picked: [String] = []

    private func make(_ steps: String, value: Double = 0, modifier: String = ".padding(h: 14, v: 12)", change: String = "step = newValue; ", meta: String = "", rightToLeft: Bool = false) throws -> Screen {
        let document = try LoomCompiler.compile("""
        \(meta)
        state step = 0
        StepSlider(value: step, steps: \(steps))\(modifier).fillWidth().onChange { \(change)emit("pick", newValue) }
        """)
        let screen = try Screen(document: document, title: "", size: size, state: ["step": .double(value)], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        screen.emitted = { [unowned self] in picked.append($1.map(\.text).joined()); return true }
        return screen
    }

    private func open(_ steps: String, value: Double = 0, modifier: String = ".padding(h: 14, v: 12)", change: String = "step = newValue; ", meta: String = "", rightToLeft: Bool = false) throws -> Screen {
        let screen = try make(steps, value: value, modifier: modifier, change: change, meta: meta, rightToLeft: rightToLeft)
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func press(_ screen: Screen, _ x: CGFloat, _ y: CGFloat = 47) -> String? {
        picked = []
        screen.click(CGPoint(x: x, y: y))
        screen.frame(size, scale: 1, time: screen.clock.now + 0.42)
        return picked.last
    }

    private func thumb(_ screen: Screen, at time: Double) -> (position: CGFloat?, wake: Double?) {
        guard RustHostedPage.rustOnly || screen.drawsRustPage else { return (screen.painter.stepThumbs.values.first?.state.position(at: time), screen.painter.wake) }
        guard screen.drawsRustPage, var slider = screen.runtime.root else { XCTFail("No root on the page"); return (nil, nil) }
        slider.forEachDescendant { if $0.kind == .stepSlider { slider = $0 } }
        guard let page = screen.hostedPage, let id = page.handles([slider]).first?.id,
              var value = page.observe([.string("stepThumb"), .int(id), .double(time)]) else { XCTFail("No step slider on the page"); return (nil, nil) }
        return (value.double().map { CGFloat($0) }, value.double())
    }

    private func drag(_ screen: Screen, _ points: [CGFloat]) {
        screen.down(CGPoint(x: points[0], y: 47), button: 0, clicks: 1, modifiers: 0)
        for x in points.dropFirst() {
            screen.move(CGPoint(x: x, y: 10), held: true)
            screen.frame(size, scale: 1, time: 0)
        }
    }

    private func release(_ screen: Screen, _ x: CGFloat) {
        screen.up(CGPoint(x: x, y: 10), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: screen.clock.now + 0.42)
    }

    private func titles(_ count: Int, _ shown: [Int: String]) -> String { "[" + (0..<count).map { "[\"title\": \"\(shown[$0] ?? "")\"]" }.joined(separator: ", ") + "]" }

    func testAPressPicksTheNearestDrawnStep() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        XCTAssertEqual([388, 87, 86, 256, 199, 200, 325].map { press(screen, $0) }, ["3", "1", "0", "2", "1", "2", "3"])
    }

    func testAPressAboveTheTrackDoesNothing() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        XCTAssertNil(press(screen, 262, 19))
        XCTAssertEqual(press(screen, 262, 32), "2")
    }

    func testADragReportsItsStepOnRelease() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        drag(screen, [14, 77, 201, 500])
        XCTAssertEqual(picked, [])
        release(screen, 500)
        XCTAssertEqual(picked, ["3"])
        drag(screen, [386, 201, 77, 386])
        release(screen, 386)
        XCTAssertEqual(picked, ["3"])
    }

    func testTheThumbFollowsThePointerAndSnapsOnRelease() throws {
        let steps = #"[["label": "1h"], ["label": "1d"], ["label": "1w"], ["label": "Never"]]"#
        let screen = try open(steps), first = try pictureData(screen), second = try pictureData(open(steps, value: 1))
        screen.down(CGPoint(x: 14, y: 30), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 90, y: 30), held: true)
        let held = try pictureData(screen)
        XCTAssertNotEqual(held, first)
        XCTAssertNotEqual(held, second)
        release(screen, 90)
        screen.frame(size, scale: 1, time: screen.clock.now + 2)
        XCTAssertEqual(try pictureData(screen), second)
    }

    func testADisabledOrBusySliderDropsItsDrag() throws {
        for modifier in ["disabled", "busy"] {
            let screen = try open(#"["1h", "1d", "1w", "Never"]"#, modifier: ".padding(h: 14, v: 12).\(modifier)(locked)", meta: "state locked = false")
            drag(screen, [14, 201])
            screen.show(["locked": .bool(true)])
            screen.frame(size, scale: 1, time: 0)
            XCTAssertNil(thumb(screen, at: 0).position, modifier)
            release(screen, 201)
            XCTAssertEqual(picked, [], modifier)
        }
    }

    func testAClickReportsItsStepOnceTheThumbHasSettled() throws {
        hold(GlassSetting.requested, .flat) { GlassSetting.requested = $0 }
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        screen.click(CGPoint(x: 386, y: 47))
        XCTAssertEqual(picked, [])
        screen.frame(size, scale: 1, time: 0.1)
        let moving = try XCTUnwrap(thumb(screen, at: 0.1).position)
        XCTAssertGreaterThan(moving, 1)
        XCTAssertLessThan(moving, 2.5)
        XCTAssertEqual(thumb(screen, at: screen.clock.now).wake, 1.0 / 60)
        screen.frame(size, scale: 1, time: 0.36)
        XCTAssertEqual(thumb(screen, at: 0.36).position, 3)
        XCTAssertEqual(picked, [])
        screen.frame(size, scale: 1, time: 0.42)
        XCTAssertEqual(picked, ["3"])
        XCTAssertNil(thumb(screen, at: screen.clock.now).wake)
    }

    func testReducedMotionMovesTheThumbAtOnceAndReportsAsLate() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        screen.click(CGPoint(x: 386, y: 47))
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(thumb(screen, at: 0).position, 3)
        screen.frame(size, scale: 1, time: 0.41)
        XCTAssertEqual(picked, [])
        screen.frame(size, scale: 1, time: 0.42)
        XCTAssertEqual(picked, ["3"])
    }

    func testOnlyAnEffectiveStepReplacesAPendingClick() throws {
        for keyboard in [false, true] {
            for up in [false, true] {
                picked = []
                let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
                screen.click(CGPoint(x: 386, y: 47))
                screen.frame(size, scale: 1, time: 0.1)
                if keyboard {
                    screen.key("tab", modifiers: 0)
                    XCTAssertTrue(screen.takes(up ? "right" : "left", modifiers: 0))
                } else {
                    screen.perform(try XCTUnwrap(screen.accessNodes().first), up ? .increment : .decrement, value: .nan, text: "")
                }
                XCTAssertEqual(picked, up ? [] : ["2"])
                screen.frame(size, scale: 1, time: 1)
                XCTAssertEqual(picked, [up ? "3" : "2"])
            }
        }
    }

    func testADisabledSliderDropsItsPendingClick() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#, modifier: ".padding(h: 14, v: 12).disabled(locked)", meta: "state locked = false")
        screen.click(CGPoint(x: 386, y: 47))
        screen.show(["locked": .bool(true)])
        screen.frame(size, scale: 1, time: 0.2)
        XCTAssertNil(thumb(screen, at: 0.2).position)
        screen.show(["locked": .bool(false)])
        screen.frame(size, scale: 1, time: 0.3)
        screen.frame(size, scale: 1, time: 0.5)
        XCTAssertEqual(picked, [])
    }

    func testABusySliderReportsAnEarlierClickAndKeepsItsThumb() throws {
        for busyAt in [0.2, 0.42] {
            picked = []
            let screen = try open(#"["1h", "1d", "1w", "Never"]"#, modifier: ".padding(h: 14, v: 12).busy(saving)", change: "saving = true; ", meta: "state saving = false")
            screen.click(CGPoint(x: 386, y: 47))
            if busyAt < 0.42 { screen.show(["saving": .bool(true)]) }
            for time in [busyAt, 0.42, 1] {
                screen.frame(size, scale: 1, time: time)
                let node = try XCTUnwrap(screen.accessNodes().first)
                XCTAssertEqual(node.value, "Never, Loading")
                XCTAssertEqual(node.range?.value, 3)
                XCTAssertEqual(picked, time < 0.42 ? [] : ["3"])
            }
            screen.show(["step": .int(3), "saving": .bool(false)])
            screen.frame(size, scale: 1, time: 1.1)
            XCTAssertEqual(screen.accessNodes().first?.value, "Never")
            screen.frame(size, scale: 1, time: 3)
            XCTAssertEqual(picked, ["3"])
        }
    }

    func testAClickTakenBackBeforeItsReportReportsNothing() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        screen.click(CGPoint(x: 386, y: 47))
        XCTAssertNil(press(screen, 14))
    }

    func testEverySliderReportsItsOwnClickUnlessItIsGone() throws {
        let document = try LoomCompiler.compile("""
        state shown = true
        VStack(spacing: 0) {
            StepSlider(value: 0, steps: ["A", "B", "C"]).padding(h: 14, v: 12).fillWidth().onChange { emit("first", newValue) }
            if shown { StepSlider(value: 0, steps: ["A", "B", "C"]).padding(h: 14, v: 12).fillWidth().onChange { emit("second", newValue) } }
        }
        """)
        let size = CGSize(width: 400, height: 140), screen = try Screen(document: document, title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        screen.emitted = { [unowned self] in picked.append("\($0) \($1.map(\.text).joined())"); return true }
        screen.frame(size, scale: 1, time: 0)
        screen.click(CGPoint(x: 386, y: 47))
        screen.frame(size, scale: 1, time: 0.1)
        screen.click(CGPoint(x: 200, y: 117))
        screen.frame(size, scale: 1, time: 0.45)
        XCTAssertEqual(picked, ["first 2"])
        screen.frame(size, scale: 1, time: 0.6)
        XCTAssertEqual(picked, ["first 2", "second 1"])
        screen.click(CGPoint(x: 386, y: 117))
        screen.show(["shown": .bool(false)])
        screen.frame(size, scale: 1, time: 0.8)
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(picked, ["first 2", "second 1"])
    }

    func testARefusedStepCanBePickedAgain() throws {
        hold(GlassSetting.requested, .flat) { GlassSetting.requested = $0 }
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#, change: "")
        XCTAssertEqual(press(screen, 386), "3")
        XCTAssertEqual(press(screen, 386), "3")
        XCTAssertEqual(press(screen, 14), "0")
        XCTAssertEqual(press(screen, 386), "3")
        XCTAssertEqual(try XCTUnwrap(thumb(screen, at: screen.clock.now).wake), 1, accuracy: 0.001)
        XCTAssertEqual(screen.accessNodes().first?.value, "Never")
        screen.frame(size, scale: 1, time: 3)
        XCTAssertNil(thumb(screen, at: screen.clock.now).wake)
        XCTAssertEqual(screen.accessNodes().first?.value, "1h")
        XCTAssertEqual(press(screen, 386), "3")
    }

    func testAValueSetDuringADragCountsAsTheOldStep() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#)
        drag(screen, [14, 201])
        screen.show(["step": .int(1)])
        screen.frame(size, scale: 1, time: 0)
        screen.move(CGPoint(x: 14, y: 10), held: true)
        release(screen, 14)
        XCTAssertEqual(picked, ["0"])
    }

    func testScreenReadersHearTheStepUnderTheThumb() throws {
        let screen = try open(#"["1h", "1d", "1w", "Never"]"#, change: "")
        XCTAssertEqual(press(screen, 386), "3")
        screen.frame(size, scale: 1, time: 0.5)
        let node = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertEqual(node.value, "Never")
        screen.perform(node, .decrement, value: .nan, text: "")
        XCTAssertEqual(picked.last, "2")
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.accessNodes().first?.value, "1h")
    }

    func testStepsTakenBeforeAFrameAddUp() throws {
        let screen = try open(#"["A", "B", "C"]"#), node = try XCTUnwrap(screen.accessNodes().first)
        for action in [Access.Action.increment, .increment, .increment, .decrement] { screen.perform(node, action, value: .nan, text: "") }
        XCTAssertEqual(picked, ["1", "2", "1"])
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().first?.value, "B")
    }

    func testAValueOutsideTheStepsIsNotAChange() throws {
        for (steps, value, action) in [(#"["A", "B", "C"]"#, 1e300, .increment), (#"["A", "B", "C"]"#, -5, .decrement), ("[]", 5, .increment)] as [(String, Double, Access.Action)] {
            let screen = try open(steps, value: value)
            screen.perform(try XCTUnwrap(screen.accessNodes().first), action, value: .nan, text: "")
            XCTAssertEqual(picked, [])
        }
    }

    func testEveryPartIsDrawn() throws {
        let markers = #"["A", "B", "C"], markers: [11, 15]"#
        let pictures = try [
            make(titles(3, [:])), make(titles(3, [:]), value: 1), make(titles(4, [:])), make(#"["A", "B", "C"]"#), make(markers),
            make(markers, meta: #"meta tokens = ["text": "accent"]"#), make(markers, meta: #"meta tokens = ["card": "accent"]"#),
        ].map { try pictureData($0) }
        XCTAssertEqual(Set(pictures).count, pictures.count)
    }

    func testCrowdedStepsKeepTheirTitles() throws {
        let pictures = try [[:], [0: "First"], [100: "Last"], [0: "First", 50: "Middle", 100: "Last"]].map { try pictureData(make(titles(101, $0))) }
        XCTAssertEqual(Set(pictures).count, pictures.count)
    }

    func testRightToLeftStepsStartOnTheRight() throws {
        let screen = try open(#"["1h", "1d", "1w"]"#, modifier: ".padding(leading: 60, top: 12, bottom: 12, trailing: 20)", rightToLeft: true)
        XCTAssertEqual([20, 251, 253, 324, 109, 107].map { press(screen, $0) }, ["2", "1", "0", nil, "1", "2"])
    }

    private func inks(_ screen: Screen, in parts: [ClosedRange<Double>]) throws -> [(columns: ClosedRange<Int>, pixels: [[UInt8]])] {
        let picture = try XCTUnwrap(TestPNG.decode(pictureData(screen))), band = 0..<30 * (picture.width / Int(size.width))
        func pixel(_ x: Int, _ y: Int) -> [UInt8] { Array(picture.rgba[(y * picture.width + x) * 4..<(y * picture.width + x) * 4 + 4]) }
        let page = pixel(0, 0)
        return try parts.map { part in
            let columns = (Int(part.lowerBound * Double(picture.width))..<Int(part.upperBound * Double(picture.width))).filter { x in band.contains { pixel(x, $0) != page } }
            let shown = try XCTUnwrap(columns.first)...XCTUnwrap(columns.last)
            return (shown, shown.map { x in band.flatMap { pixel(x, $0) } })
        }
    }

    private func letters(_ screen: Screen) throws -> [[UInt8]] { try inks(screen, in: [0...1])[0].pixels }

    func testRightToLeftStepsKeepTheirTitlesAndPicturesReadable() throws {
        let folder = try temporaryFolder()
        let flag = try LoomCompiler.compile(##"HStack(spacing: 0) { Rect().fill("#ff0000").frame(width: 6, height: 16); Rect().fill("#0000ff").frame(width: 10, height: 16) }"##)
        XCTAssertTrue(try Desktop.run(Screen(document: flag, title: "", size: CGSize(width: 16, height: 16), state: [:]),
                                      Options(["flag.loom", "--scale", "1", "--shot", folder.appendingPathComponent("flag.png").path])))
        let media = folder.appendingPathComponent("media.json")
        try JSONEncoder().encode(["flag": "flag.png"]).write(to: media)
        for steps in [#"["", "Rag", ""]"#, #"["Rag"]"#, #"["", ["title": "", "image": "flag"], ""]"#] {
            let document = try LoomCompiler.compile("StepSlider(value: 0, steps: \(steps)).padding(h: 14, v: 12).fillWidth()")
            func open(_ rightToLeft: Bool) throws -> [[UInt8]] {
                try letters(Screen(document: document, title: "", size: size, state: [:], rightToLeft: rightToLeft, images: Images(icons: nil, media: media)))
            }
            let (left, right) = try (open(false), open(true))
            XCTAssertNotEqual(left, left.reversed(), steps)
            XCTAssertEqual(left.count, right.count, steps)
            XCTAssertTrue(zip(left.joined(), right.joined()).allSatisfy { abs(Int($0) - Int($1)) <= 1 }, steps)
        }
    }

    func testRightToLeftTitlesKeepTheirDistanceToTheOtherEdge() throws {
        let steps = #"["Rag", "", "Forever"]"#, halves = [0...0.5, 0.5...1.0]
        let left = try inks(make(steps), in: halves), right = try inks(make(steps, rightToLeft: true), in: halves)
        let last = try XCTUnwrap(TestPNG.decode(pictureData(make(steps)))).width - 1
        for (title, mirrored) in [(left[0], right[1]), (left[1], right[0])] {
            XCTAssertEqual(mirrored.columns.lowerBound, last - title.columns.upperBound, accuracy: 2)
            XCTAssertEqual(mirrored.columns.upperBound, last - title.columns.lowerBound, accuracy: 2)
            XCTAssertEqual(mirrored.pixels.count, title.pixels.count)
            XCTAssertTrue(zip(mirrored.pixels.joined(), title.pixels.joined()).allSatisfy { abs(Int($0) - Int($1)) <= 1 })
        }
        XCTAssertGreaterThan(left[1].columns.count, left[0].columns.count + 10)
    }

    func testALeftToRightPartOfARightToLeftPageKeepsItsSteps() throws {
        func open(_ modifier: String, rightToLeft: Bool) throws -> Data {
            let source = ##"VStack { StepSlider(value: 1, steps: ["Rag", "", "Forever"]).padding(h: 14, v: 12).fillWidth() }.fillWidth()"## + modifier
            return try pictureData(Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft))
        }
        let left = try open("", rightToLeft: false)
        XCTAssertEqual(try open(".layoutDirection(.leftToRight)", rightToLeft: true), left)
        XCTAssertNotEqual(try open("", rightToLeft: true), left)
    }

    func testScreenReadersHearTheStep() throws {
        let screen = try open(#"[["title": "1h", "label": "1 hour"], ["title": "1d"], ["label": "1 week"]]"#)
        func node() throws -> Access.Node { try XCTUnwrap(screen.accessNodes().first) }
        XCTAssertEqual(try node().label, "1 hour \u{2013} 1 week")
        XCTAssertEqual(try node().value, "1 hour")
        for spoken in ["1d", "1 week", "1 week"] {
            screen.perform(try node(), .increment, value: .nan, text: "")
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(try node().value, spoken)
        }
    }

    func testAStepSliderKeepsItsOwnLabelAndValue() throws {
        let screen = try open(#"["A", "B"]"#, modifier: ".accessibility(label: \"Size\", value: \"Small\")")
        let node = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertEqual(node.label, "Size")
        XCTAssertEqual(node.value, "Small")
    }

    func testValuesOutsideTheStepsUseTheNearestOne() throws {
        for (value, spoken, next) in [(-1, "A", "B"), (1e300, "C", "C"), (-1e300, "A", "B"), (.infinity, "A", "B"), (.nan, "A", "B")] as [(Double, String, String)] {
            XCTAssertEqual(press(try open(#"["A", "B", "C"]"#, value: value), 200), "1")
            let screen = try open(#"["A", "B", "C"]"#, value: value)
            XCTAssertEqual(screen.accessNodes().first?.value, spoken)
            screen.perform(try XCTUnwrap(screen.accessNodes().first), .increment, value: .nan, text: "")
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(screen.accessNodes().first?.value, next)
        }
    }
}

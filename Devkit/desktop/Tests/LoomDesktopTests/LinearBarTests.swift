@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class LinearBarTests: XCTestCase {
    private let size = CGSize(width: 200, height: 40)
    private var changes: [Double] = []

    private func open(_ slider: String, state: String = "", rightToLeft: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        state at = 0.25
        \(state)
        VStack(spacing: 0) { \(slider).frame(width: 200, height: 40).id("bar").onChange { at = newValue; emit("change", newValue) } }
        """), title: "", size: size, state: [:], rightToLeft: rightToLeft)
        screen.clock.uptime = { 1000 }
        changes = []
        screen.hear { [unowned self] _, args in changes += args.compactMap(\.asDouble) }
        draw(screen)
        return screen
    }

    private func bar(_ options: String, _ modifiers: String = "") -> String { "Slider(at, min: 0, max: 1, lineWidth: 4).linear(\(options))\(modifiers)" }

    private func draw(_ screen: Screen, at time: Double = 0, scale: Double = 1) { screen.frame(size, scale: scale, time: time) }

    private func slider(_ screen: Screen) throws -> Element {
        var sliders: [Element] = []
        screen.change(0) { $0.root.forEachDescendant { if $0.kind == .slider { sliders.append($0) } } }
        XCTAssertEqual(sliders.count, 1)
        return try XCTUnwrap(sliders.first)
    }

    private typealias Bar = (container: CGRect, progress: CGRect, fetching: CGRect, preview: CGRect?, ranges: [CGRect], hasScrubber: Bool, wait: Double?)
    private func linear(_ screen: Screen) throws -> Bar? {
        let element = try slider(screen)
        if screen.drawsRustPage {
            guard var r = screen.hostedPage?.observe([.string("linearBar"), .string(element.style.id)]) else { return nil }
            let wait = try XCTUnwrap(r.double()), scrubber = try XCTUnwrap(r.byte())
            let hasPreview = try XCTUnwrap(r.byte()), count = try XCTUnwrap(r.count())
            let container = try XCTUnwrap(r.rect()), progress = try XCTUnwrap(r.rect()), fetching = try XCTUnwrap(r.rect())
            let preview = hasPreview == 0 ? nil : try XCTUnwrap(r.rect())
            let ranges = try (0..<count).map { _ in try XCTUnwrap(r.rect()) }
            XCTAssertTrue(r.isAtEnd)
            return (container, progress, fetching, preview, ranges, scrubber != 0, wait < 0 ? nil : wait)
        }
        guard let bar = (element.renderObject as? Look)?.linear else { return nil }
        let p = try XCTUnwrap(bar.shown)
        return (p.container, p.progress, p.fetching, p.preview, p.ranges, p.scrubber != nil, bar.wait)
    }
    private func shown(_ screen: Screen) throws -> Bar { try XCTUnwrap(linear(screen)) }
    private func wait(_ screen: Screen) throws -> Double? { try shown(screen).wait }

    func testEveryOptionGivesTheRectanglesOfLoomUI() throws {
        let opened = try open(bar("[:]")), plain = try shown(opened)
        XCTAssertEqual(plain.container, CGRect(x: 0, y: 36, width: 200, height: 4))
        XCTAssertEqual(plain.progress, CGRect(x: 0, y: 0, width: 50, height: 4))
        XCTAssertEqual(plain.fetching.width, 0)
        XCTAssertTrue(plain.ranges.isEmpty && plain.preview == nil && !plain.hasScrubber)
        XCTAssertNil(try wait(opened))
        XCTAssertEqual(try shown(open(bar("[\"align\": \"top\"]"))).container.minY, 0)
        let padded = try shown(open(bar("[\"align\": \"center\"]", ".padding(leading: 20, trailing: 30)")))
        XCTAssertEqual(padded.container, CGRect(x: 20, y: 18, width: 150, height: 4))
        XCTAssertEqual(padded.progress.width, 37)
        let loaded = try shown(open(bar("[\"fetching\": 0.5, \"ranges\": [[0.2, 0.8], [0.9, 1]], \"preview\": 0.6]")))
        XCTAssertEqual(loaded.fetching, CGRect(x: 0, y: 0, width: 100, height: 4))
        XCTAssertEqual(loaded.ranges.map(\.minX), [40])
        XCTAssertEqual(loaded.ranges.first?.width ?? 0, 120, accuracy: 1e-9)
        XCTAssertEqual(loaded.preview, CGRect(x: 0, y: 0, width: 120, height: 4))
        XCTAssertNil(try shown(open(bar("[\"preview\": 0.2]"))).preview)
        XCTAssertEqual(try shown(open("Slider(0, min: 0, max: 1, lineWidth: 4).linear([\"minimum\": true])")).progress.width, 4)
    }

    func testRoundAndRadiusSetTheCorners() throws {
        func radii(_ options: String) throws -> [CGFloat] {
            let geometry = try LoomSeekBar.geometry(slider(open(bar(options))))
            return [geometry.radius, geometry.progressRadius]
        }
        XCTAssertEqual(try radii("[:]"), [0, 0])
        XCTAssertEqual(try radii("[\"round\": true]"), [2, 2])
        XCTAssertEqual(try radii("[\"round\": true, \"radius\": 1]"), [2, 1])
    }

    func testTheScrubberStaysInsideTheBarExceptWhileItPlays() throws {
        let size = CGSize(width: 12, height: 12), bounds = CGRect(x: 0, y: 0, width: 200, height: 40)
        func scrubber(_ slider: String) throws -> CGRect? {
            try LinearBar().show(self.slider(open(slider)), scrubbed: nil, in: bounds, scale: 1, visible: true, curve: nil, turn: 1, at: 0, media: 1000, size: { _ in size }).scrubber
        }
        XCTAssertEqual(try scrubber("Slider(0, min: 0, max: 1, lineWidth: 4).linear([\"scrubber\": \"dot\"])"), CGRect(x: 0, y: 14, width: 12, height: 12))
        XCTAssertEqual(try scrubber("Slider(1, min: 0, max: 1, lineWidth: 4).linear([\"scrubber\": \"dot\"])")?.minX, 188)
        XCTAssertEqual(try scrubber("Slider(1, min: 0, max: 1, lineWidth: 4).linear([\"scrubber\": \"dot\"]).playback([\"duration\": 10, \"speed\": 0])")?.minX, -6)
    }

    func testRightToLeftTheBarIsMirrored() throws {
        let screen = try open(bar("[\"align\": \"center\"]"), rightToLeft: true)
        XCTAssertEqual(try shown(screen).progress, CGRect(x: 0, y: 0, width: 50, height: 4))
        XCTAssertEqual(try Painter.window(slider(screen)).apply(.zero).x, 200)
        screen.click(CGPoint(x: 50, y: 20))
        XCTAssertEqual(changes, [0.75])
    }

    func testLeavingTheLinearTrackResetsItsPlaybackClock() throws {
        let screen = try open(bar("options", ".playback([\"duration\": 100])"), state: "state options = [:]")
        draw(screen, at: 5)
        XCTAssertEqual(try shown(screen).progress.width, 10)
        screen.show(["options": .null])
        draw(screen, at: 10)
        XCTAssertNil(try linear(screen))
        screen.show(["options": .record([:])])
        draw(screen, at: 30)
        XCTAssertEqual(try shown(screen).progress.width, 0)
    }

    func testPlaybackFollowsTheMediaClockSpeedAndSeekAndStopsAtItsEnd() throws {
        let screen = try open(bar("[:]", ".playback(clock)"), state: "state clock = [\"duration\": 100, \"begin\": 990, \"offset\": 10, \"seek\": 1]")
        func width(_ clock: Value? = nil, at time: Double) throws -> CGFloat {
            if let clock { screen.show(["clock": clock]) }
            draw(screen, at: time)
            return try shown(screen).progress.width
        }
        XCTAssertEqual(try width(at: 0), 40)
        XCTAssertEqual(try width(at: 29.95), 99)
        XCTAssertEqual(try width(["duration": 100, "begin": 990, "offset": 10.15, "seek": 1], at: 29.95), 99)
        XCTAssertEqual(try width(["duration": 100, "begin": 990, "offset": 10.15, "seek": 2], at: 29.95), 100)
        XCTAssertEqual(try width(["duration": 100, "begin": 1030, "offset": 20, "speed": 2, "seek": 3], at: 40), 80)
        XCTAssertEqual(try width(at: 500), 200)
        XCTAssertEqual(try width(at: 501), 200)
        XCTAssertEqual(try width(["duration": 100, "offset": 25, "speed": 0], at: 502), 50)
        XCTAssertEqual(try width(at: 600), 50)
        XCTAssertEqual(try width(.null, at: 601), 50)
    }

    func testOnlyAPlayingBarOnScreenAsksForFrames() throws {
        let playing = try open(bar("[:]", ".playback([\"duration\": 100])"))
        XCTAssertEqual(try wait(playing) ?? 0, 0.5, accuracy: 1e-9)
        draw(playing, at: 1, scale: 2)
        XCTAssertEqual(try wait(playing) ?? 0, 0.25, accuracy: 1e-9)
        draw(playing, at: 200)
        XCTAssertNil(try wait(playing))
        XCTAssertNil(try wait(open(bar("[:]", ".playback([\"duration\": 100, \"speed\": 0])"))))

        let scrolled = try Screen(document: LoomCompiler.compile("""
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 200, height: 60)
                    Slider(0, min: 0, max: 1, lineWidth: 4).linear([:]).playback(["duration": 100]).frame(width: 200, height: 40).id("bar")
                    Rect().frame(width: 200, height: 200)
                }
            }.frame(width: 200, height: 40)
        }
        """), title: "", size: size, state: [:])
        scrolled.clock.uptime = { 1000 }
        draw(scrolled)
        XCTAssertNil(try wait(scrolled))
        for (offset, plays) in [(20, false), (21, true), (30, true), (99, true), (100, false), (120, false)] as [(CGFloat, Bool)] {
            scrolled.change(0) { $0.root.forEachDescendant { if $0.kind == .scroll { $0.scrollOffset.y = offset } } }
            draw(scrolled, at: 10)
            XCTAssertEqual(try wait(scrolled) != nil, plays, "\(offset)")
            XCTAssertEqual(try shown(scrolled).progress.width, 20)
        }
    }

    func testADragHoldsAPlayingBarUnderThePointerUntilTheRelease() throws {
        let screen = try open(bar("[\"live\": false]", ".playback([\"duration\": 100, \"begin\": 1000, \"speed\": 0]).padding(h: 50)"))
        XCTAssertEqual(try shown(screen).progress.width, 0)
        screen.down(CGPoint(x: 100, y: 20), button: 0, clicks: 1, modifiers: 0)
        draw(screen)
        XCTAssertEqual(try shown(screen).progress.width, 50)
        screen.move(CGPoint(x: 125, y: 20), held: true)
        draw(screen)
        XCTAssertEqual(try shown(screen).progress.width, 75)
        XCTAssertNil(try wait(screen))
        XCTAssertEqual(changes, [])
        screen.up(CGPoint(x: 125, y: 20), button: 0, clicks: 1, modifiers: 0)
        draw(screen)
        XCTAssertEqual(changes, [0.75])
        XCTAssertEqual(try shown(screen).progress.width, 0)
    }

    private func storage(_ width: String = ".frame(width: width, height: 4)", _ animation: String = ".animation(duration: 0.2, curve: \"linear\")", reduced: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        state progress = 0.2
        state width = 200
        state gone = false
        component StorageUsageBar(width, progress) {
            Slider(progress, lineWidth: 4).linear(["round": true]).tint("accent@0.8").background("accent@0.2")
                \(width)\(animation)
                .layoutDirection(.leftToRight).hitThrough().accessibility(role: "none").id("usageProgress")
        }
        VStack(spacing: 0) { StorageUsageBar(width: width, progress: progress).hidden(gone) }.opacity(env.reduceMotion ? 1 : 0.9)
        """), title: "", size: size, state: ["env.reduceMotion": .bool(reduced)])
        screen.clock.uptime = { 1000 }
        draw(screen)
        return screen
    }

    private func check(_ screen: Screen, at time: Double, width: CGFloat, moves: Bool, line: UInt = #line) throws {
        draw(screen, at: time)
        XCTAssertEqual(try shown(screen).progress.width, width, accuracy: 1, line: line)
        XCTAssertEqual(try wait(screen), moves ? 1.0 / 60 : nil, line: line)
    }

    func testTheBarOfTheStoragePageGlidesToItsNewLength() throws {
        let screen = try storage()
        try check(screen, at: 0.5, width: 40, moves: false)
        screen.show(["progress": 0.8])
        try check(screen, at: 1, width: 40, moves: true)
        try check(screen, at: 1.1, width: 100, moves: true)
        try check(screen, at: 1.119, width: 111, moves: true)
        XCTAssertEqual(try shown(screen).progress.width, 111)
        try check(screen, at: 1.3, width: 160, moves: false)
        XCTAssertEqual(try shown(screen).progress.width, 160)
    }

    func testAChangeInTheMiddleStartsFromTheShownLength() throws {
        let screen = try storage()
        screen.show(["progress": 0.8])
        draw(screen, at: 1)
        try check(screen, at: 1.05, width: 70, moves: true)
        screen.show(["progress": 0.2])
        try check(screen, at: 1.1, width: 100, moves: true)
        try check(screen, at: 1.2, width: 70, moves: true)
        try check(screen, at: 1.4, width: 40, moves: false)
    }

    func testABarThatAlsoGetsAnotherWidthGlidesOnceToItsFinalLength() throws {
        let screen = try storage()
        screen.show(["progress": 0.8, "width": 100])
        try check(screen, at: 1, width: 40, moves: true)
        try check(screen, at: 1.1, width: 60, moves: true)
        XCTAssertEqual(try shown(screen).container.width, 100)
        try check(screen, at: 1.3, width: 80, moves: false)
        XCTAssertEqual(try shown(screen).container.width, 100)
    }

    func testAnAnimatedUpdateMovesABarWithoutAnAnimationOfItsOwn() throws {
        let screen = try storage(".frame(width: width, height: 4)", "")
        screen.change(0) {
            $0.animateNextFlush(0.2, curve: LoomCurve(kind: .timing("linear"), duration: 0.2, delay: 0))
            $0.set("progress", 0.8)
        }
        try check(screen, at: 1, width: 40, moves: true)
        try check(screen, at: 1.1, width: 100, moves: true)
        try check(screen, at: 1.3, width: 160, moves: false)
        screen.show(["progress": 0.5])
        try check(screen, at: 2, width: 100, moves: false)
    }

    func testReduceMotionAPictureAndANewWindowSizePlaceTheBarAtOnce() throws {
        let reduced = try storage(reduced: true), fixture = try storage(), resized = try storage(".fillWidth().frame(height: 4)")
        fixture.painter.isFixture = true
        for screen in [reduced, fixture] {
            screen.show(["progress": 0.8])
            try check(screen, at: 1, width: 160, moves: false)
        }
        resized.frame(CGSize(width: 100, height: 40), scale: 1, time: 1)
        XCTAssertEqual(try shown(resized).progress.width, 20)
        XCTAssertNil(try wait(resized))
    }

    func testABarThatWasAwayDoesNotGlideWhenItComesBack() throws {
        let screen = try storage()
        screen.show(["gone": true])
        draw(screen, at: 1)
        screen.show(["gone": false, "progress": 0.8])
        try check(screen, at: 2, width: 160, moves: false)
        screen.show(["progress": 0.2])
        try check(screen, at: 3, width: 160, moves: true)
    }

    func testAPressedBarFollowsThePointerWithoutAGlide() throws {
        let screen = try open(bar("[\"live\": false]", ".animation(duration: 0.2, curve: \"linear\")"))
        screen.show(["at": 0.75])
        draw(screen, at: 1)
        try check(screen, at: 1.1, width: 100, moves: true)
        screen.down(CGPoint(x: 40, y: 20), button: 0, clicks: 1, modifiers: 0)
        try check(screen, at: 1.1, width: 40, moves: false)
        screen.move(CGPoint(x: 180, y: 20), held: true)
        try check(screen, at: 1.15, width: 180, moves: false)
        screen.up(CGPoint(x: 180, y: 20), button: 0, clicks: 1, modifiers: 0)
        try check(screen, at: 1.2, width: 180, moves: false)
        XCTAssertEqual(changes, [0.9])
    }

    func testAReleasedBarWhoseValueStaysGoesBackAtOnce() throws {
        let screen = try open("Slider(0.25, min: 0, max: 1, lineWidth: 4).linear([\"live\": false]).animation(duration: 0.2, curve: \"linear\")")
        screen.down(CGPoint(x: 180, y: 20), button: 0, clicks: 1, modifiers: 0)
        try check(screen, at: 1, width: 180, moves: false)
        screen.up(CGPoint(x: 180, y: 20), button: 0, clicks: 1, modifiers: 0)
        try check(screen, at: 1.01, width: 50, moves: false)
        XCTAssertEqual(changes, [0.9])
    }

    func testABarThatStopsPlayingGlidesFromThePlaceItReached() throws {
        let screen = try open(bar("[:]", ".playback(clock).animation(duration: 0.2, curve: \"linear\")"), state: "state clock = null")
        screen.show(["clock": ["duration": 100]])
        draw(screen, at: 1)
        draw(screen, at: 41)
        XCTAssertEqual(try shown(screen).progress.width, 80)
        screen.show(["clock": .null])
        try check(screen, at: 41, width: 80, moves: true)
        try check(screen, at: 41.1, width: 65, moves: true)
        try check(screen, at: 41.3, width: 50, moves: false)
    }

    func testAGlidingBarOutOfSightAsksForNoFrames() throws {
        let screen = try Screen(document: LoomCompiler.compile("""
        state progress = 0.2
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 200, height: 60)
                    Slider(progress, lineWidth: 4).linear([:]).frame(width: 200, height: 40).id("bar").animation(duration: 0.2, curve: "linear")
                    Rect().frame(width: 200, height: 200)
                }
            }.frame(width: 200, height: 40)
        }
        """), title: "", size: size, state: [:])
        draw(screen)
        screen.show(["progress": 0.8])
        try check(screen, at: 1, width: 40, moves: false)
        try check(screen, at: 1.1, width: 100, moves: false)
        screen.change(0) { $0.root.forEachDescendant { if $0.kind == .scroll { $0.scrollOffset.y = 60 } } }
        try check(screen, at: 1.15, width: 130, moves: true)
    }

    func testTheScrubberArrivesBeforeASlowBar() throws {
        let screen = try open(bar("[\"scrubber\": \"dot\"]")), bar = LinearBar(), curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
        func show(_ turn: Int, at time: Double, on screen: Screen, width: CGFloat = 200) throws -> [CGFloat] {
            let parts = try bar.show(slider(screen), scrubbed: nil, in: CGRect(x: 0, y: 0, width: width, height: 40), scale: 1, visible: true, curve: curve, turn: turn, at: time, media: 0, size: { _ in CGSize(width: 12, height: 12) })
            return [parts.progress.width, parts.scrubber?.minX ?? -1].map { $0.rounded() }
        }
        XCTAssertEqual(try show(1, at: 0, on: screen), [50, 44])
        screen.show(["at": 0.75])
        draw(screen)
        XCTAssertEqual(try show(2, at: 0, on: screen), [50, 44])
        XCTAssertEqual(try show(3, at: 0.105, on: screen), [60, 97])
        XCTAssertEqual(try show(4, at: 0.205, on: screen), [70, 144])
        XCTAssertEqual(try show(5, at: 1, on: screen), [150, 144])
        XCTAssertEqual(try show(6, at: 1, on: screen, width: 199), [149, 143])
        XCTAssertNil(bar.wait)
        let another = try open(self.bar("[\"scrubber\": \"dot\"]"))
        XCTAssertEqual(try show(7, at: 1, on: another), [50, 44])
        XCTAssertNil(bar.wait)
    }

    func testArrowKeysMoveAFocusedBar() throws {
        let screen = try open("Slider(at, min: 0, max: 1, step: 0.25, lineWidth: 4).linear([\"round\": true])")
        for key in ["tab", "right", "right", "left"] {
            screen.key(key, modifiers: 0)
            draw(screen)
        }
        XCTAssertEqual(changes, [0.5, 0.75, 0.5])
        XCTAssertEqual(try shown(screen).progress.width, 100)
    }

    func testASliderWithoutTheOptionsKeepsItsKnob() throws {
        for slider in ["Slider(at, min: 0, max: 1, lineWidth: 4)", "Slider(at, min: 0, max: 1).linear([:])"] {
            let screen = try open(slider)
            XCTAssertNil(try linear(screen), slider)
        }
    }
}

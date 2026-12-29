@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomAudio
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class DocumentAudioTests: ScreenTestCase {
    private final class Device: LoomAudioDevice {
        weak var mixer: LoomAudioMixer?
        var isRendering = false
        var isLate = false

        func start() -> Bool {
            isRendering = !isLate
            return true
        }

        func pause() { isRendering = false }

        func loudest(within seconds: Double) -> Float {
            var loudest: Float = 0
            for _ in 0..<Int(seconds * 100) {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
                var block = [Float](repeating: 0, count: 960)
                if isRendering { mixer?.render(into: &block) }
                loudest = max(loudest, block.max() ?? 0)
            }
            return loudest
        }
    }

    private func channels() -> SIMD2<Float> {
        var energy = SIMD2<Float>.zero
        for _ in 0..<20 {
            var block = [Float](repeating: 0, count: 960)
            device.mixer?.render(into: &block)
            for frame in 0..<480 { energy += SIMD2(block[frame * 2] * block[frame * 2], block[frame * 2 + 1] * block[frame * 2 + 1]) }
        }
        return SIMD2(energy.x.squareRoot(), energy.y.squareRoot())
    }

    override var size: CGSize { CGSize(width: 200, height: 100) }
    private let device = Device()

    override func setUp() {
        LoomAudio.install()
        LoomAudioMixer.makeDevice = { [device] mixer in
            device.mixer = mixer
            return device
        }
        LoomAudioEngine.shared = LoomAudioEngine(offline: false)
    }

    override func tearDown() {
        Desktop.screen = nil
        LoomAudioMixer.makeDevice = nil
    }

    private func show(_ body: String) throws -> Screen {
        let screen = try make(body)
        Desktop.screen = screen
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func tap(_ screen: Screen, at point: CGPoint) {
        screen.click(point)
        screen.frame(size, scale: 1, time: 0.1)
    }

    func testATapPlaysASound() throws {
        let screen = try show("""
        import audio
        Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:blip") }
        """)
        XCTAssertEqual(screen.sound?.session.activeVoices, 0)
        XCTAssertFalse(device.isRendering)
        tap(screen, at: CGPoint(x: 50, y: 50))
        XCTAssertEqual(screen.sound?.session.activeVoices, 1)
        XCTAssertTrue(device.isRendering)
    }

    func testAShortSoundIsHeardWhenTheOutputStartsLate() throws {
        device.isLate = true
        let screen = try show("""
        import audio
        Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:blip") }
        """)
        tap(screen, at: CGPoint(x: 50, y: 50))
        XCTAssertEqual(device.loudest(within: 0.6), 0)
        device.isRendering = true
        XCTAssertGreaterThan(device.loudest(within: 0.6), 0.1)
        XCTAssertEqual(screen.sound?.session.activeVoices, 0)
    }

    func testAShortSoundIsHeardWhenTheOutputOpensOnTheSecondTry() throws {
        device.isLate = true
        let screen = try show("""
        import audio
        Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:blip") }
        """)
        tap(screen, at: CGPoint(x: 50, y: 50))
        XCTAssertEqual(device.loudest(within: 0.6), 0)
        device.isLate = false
        device.mixer?.deviceLost()
        XCTAssertGreaterThan(device.loudest(within: 0.6), 0.1)
        XCTAssertEqual(screen.sound?.session.activeVoices, 0)
        XCTAssertEqual(device.loudest(within: 0.3), 0)
    }

    func testASoundThatWasPlayingIsNotRepeatedByANewOutput() throws {
        let screen = try show("""
        import audio
        Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:coin") }
        """)
        tap(screen, at: CGPoint(x: 50, y: 50))
        XCTAssertGreaterThan(device.loudest(within: 0.05), 0.1)
        device.mixer?.deviceLost()
        XCTAssertEqual(device.loudest(within: 0.4), 0)
    }

    func testTheNewRowIsHeardWhenTwoKeysArriveBetweenFrames() throws {
        let screen = try show("""
        state typed = 0
        VStack {
            KeyEntry(text: "12.5", selection: [4, 4]).id("entry").frame(width: 100, height: 40).onChange { typed = typed + 1 }
            for row in [typed] key row { Text("Row").sound("builtin:blip") }
        }
        """)
        XCTAssertTrue(screen.focus(on: "entry"))
        screen.frame(size, scale: 1, time: 0.1)
        let sound = try XCTUnwrap(screen.sound), before = sound.session.stats.plays
        for frame in 1...10 {
            screen.key("left", modifiers: 0)
            screen.key("left", modifiers: 0)
            screen.frame(size, scale: 1, time: 0.1 + Double(frame) * 0.1)
        }
        XCTAssertEqual(sound.session.stats.plays, before + 10)
    }

    func testALoopFollowsState() throws {
        let screen = try show("""
        state on = false
        Rect().frame(width: 200, height: 100).sound("builtin:engine", loop: true, playing: on, fade: 0)
        """)
        XCTAssertEqual(screen.sound?.session.activeVoices, 0)
        screen.change(0) { $0.set("on", .bool(true)) }
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(screen.sound?.session.activeVoices, 1)
    }

    func testAnotherScreenPausesTheSound() throws {
        let screen = try show("Rect().frame(width: 200, height: 100).sound(\"builtin:engine\", loop: true)")
        XCTAssertEqual(screen.sound?.session.paused, false)
        Desktop.screen = nil
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.4))
        XCTAssertEqual(screen.sound?.session.paused, true)
    }

    func testAScrolledViewIsPlacedWhereItIsSeen() throws {
        let screen = try show("""
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 300); Rect().frame(width: 50, height: 50).id("horn") } }.frame(width: 200, height: 100)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn"))
        let before = screen.absoluteFrame(horn)
        screen.runtime.root.forEachDescendant { if $0.kind == .scroll { $0.scrollOffset.y = 250 } }
        if screen.runtime.root.kind == .scroll { screen.runtime.root.scrollOffset.y = 250 }
        XCTAssertEqual(before.minY, 300)
        XCTAssertEqual(screen.absoluteFrame(horn).minY, 50)
    }

    func testAMovedViewIsHeardWhereItIsSeen() throws {
        let screen = try show("""
        ZStack { Rect().frame(width: 20, height: 20).id("horn").sound("builtin:hum", loop: true).offset(x: 40, y: 10) }.frame(width: 200, height: 100)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn"))
        let seen = screen.window(horn).bounds(CGRect(origin: .zero, size: horn.frame.size))
        XCTAssertEqual(seen.midX, 140)
        XCTAssertEqual(screen.sound?.session.position?(horn), SIMD3(Float(seen.midX), Float(seen.midY), 0))
    }

    func testARowThatAWheelBringsIsHeardWhereItIsSeen() throws {
        let screen = try show("""
        ScrollView { List { for i in range(0, 60) key i { Rect().frame(width: 40, height: 40).id("row-\\(i)").sound("builtin:hum", loop: true) } } }.frame(width: 200, height: 100)
        """)
        XCTAssertNil(screen.element(withId: "row-30"))
        XCTAssertTrue(screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: -1200, precise: true))
        for frame in 1...3 { screen.frame(size, scale: 1, time: Double(frame) / 10) }
        let row = try XCTUnwrap(screen.element(withId: "row-31"))
        XCTAssertEqual(screen.window(row).apply(.zero).y, 40)
        XCTAssertEqual(screen.sound?.session.position?(row)?.y, 60)
    }

    func testAnEmbeddedDocumentIsSilentWhileItIsNotShown() throws {
        let child = try make("Rect().frame(width: 50, height: 50).sound(\"builtin:hum\", loop: true)")
        let screen = try show("""
        state open = false
        VStack { if open { Media("screen:child").frame(width: 50, height: 50) } }
        """)
        screen.embedded = { $0 == "screen:child" ? child : nil }
        for (frame, open) in [true, false, true].enumerated() {
            screen.change(0) { $0.set("open", .bool(open)) }
            screen.frame(size, scale: 1, time: Double(frame + 1))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.4))
            XCTAssertEqual(child.sound?.session.paused, !open)
        }
    }

    func testASoundFollowsItsBody() throws {
        let screen = try show("""
        Physics(gravity: [0, 0], bounds: false) {
            Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.dynamic, velocity: [320, 0]).sound("builtin:engine", loop: true).id("horn")
        }.frame(width: 200, height: 100)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn")), session = try XCTUnwrap(screen.sound).session
        XCTAssertNotNil(try XCTUnwrap(screen.hostedPage).placement(of: horn))
        XCTAssertEqual(session.position?(horn), SIMD3(20, 50, 0))
        session.update()
        _ = channels()
        let left = channels()
        XCTAssertEqual(left.y / left.x, 0.2, accuracy: 0.01)
        XCTAssertEqual(session.voices.first?.player.volume ?? 0, 0.648, accuracy: 0.001)
        for frame in 1...30 { screen.frame(size, scale: 1, time: Double(frame) / 60) }
        let x = try XCTUnwrap(session.position?(horn)).x
        XCTAssertEqual(x, 180, accuracy: 3)
        session.update()
        _ = channels()
        let right = channels()
        XCTAssertEqual(right.x / right.y, 1 - (x - 100) / 100, accuracy: 0.01)
    }

    func testABodyCanBeTheEar() throws {
        let screen = try show("""
        state ear = "ear"
        Physics(gravity: [0, 0], bounds: false) {
            Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.static).sound("builtin:engine", loop: true)
            Circle().frame(width: 20, height: 20).offset(x: 20, y: 40).body(.kinematic, velocity: [60, 0]).id("ear")
        }.frame(width: 200, height: 100).audio(listener: ear)
        """)
        let sound = try XCTUnwrap(screen.sound), ear = try XCTUnwrap(screen.element(withId: "ear"))
        XCTAssertNotNil(try XCTUnwrap(screen.hostedPage).placement(of: ear))
        XCTAssertEqual(sound.session.listener2D.x, 30, accuracy: 0.01)
        for frame in 1...30 { screen.frame(size, scale: 1, time: Double(frame) / 60) }
        XCTAssertEqual(sound.session.listener2D.x, 60, accuracy: 2)
        screen.change(0) { $0.set("ear", .string("")) }
        screen.frame(size, scale: 1, time: 0.5)
        XCTAssertEqual(sound.session.listener2D, SIMD3(100, 50, 0))
    }

    func testAPausedWorldPausesTheSound() throws {
        for world in ["Physics(paused: still)", "Scene3D(paused: still)"] {
            let screen = try show("""
            state still = false
            VStack {
                \(world) { }.frame(width: 100, height: 50)
                Rect().frame(width: 20, height: 20).sound("builtin:engine", loop: true)
            }
            """)
            for (frame, still) in [true, false].enumerated() {
                screen.change(0) { $0.set("still", .bool(still)) }
                screen.frame(size, scale: 1, time: Double(frame + 1) / 10)
                XCTAssertEqual(screen.sound?.session.paused, still, world)
            }
        }
    }

    func testABodyInAMovedAndScaledViewIsHeardWhereItIsSeen() throws {
        let screen = try show("""
        VStack {
            Physics(gravity: [0, 0], bounds: false) {
                Circle().frame(width: 20, height: 20).offset(x: 10, y: 10).body(.static).sound("builtin:engine", loop: true).id("horn")
            }.frame(width: 100, height: 100)
        }.frame(width: 100, height: 100).offset(x: 40).scale(0.5)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn"))
        let heard = try XCTUnwrap(screen.sound?.session.position?(horn))
        let container = try XCTUnwrap(Screen.chain(horn).first { !$0.style.physics.isNull })
        let seen = screen.window(container).apply(CGPoint(x: 20, y: 20))
        XCTAssertEqual(heard.x, Float(seen.x), accuracy: 0.01)
        XCTAssertEqual(heard.y, Float(seen.y), accuracy: 0.01)
        XCTAssertNotEqual(seen.x, LoomFocusTraversal.absoluteFrame(container).minX + 20, accuracy: 1)
    }

    func testOnlyTheFirstSceneIsHeard() throws {
        let screen = try show("""
        VStack(spacing: 0) {
            Scene3D(background: "#000000") { Mesh(.box) }.frame(width: 200, height: 50)
            Scene3D(paused: true) { Mesh(.box).position([3, 0, 0]).sound("builtin:engine", loop: true).id("horn") }.frame(width: 200, height: 50)
        }
        """)
        let session = try XCTUnwrap(screen.sound).session
        XCTAssertEqual(screen.spatialAudioSources.count, 1)
        XCTAssertFalse(session.paused)
        XCTAssertNotEqual(session.position?(try XCTUnwrap(screen.element(withId: "horn"))), SIMD3(3, 0, 0))
    }

    func testANodeOfASceneIsHeardByTheCamera() throws {
        let screen = try show("""
        state x = 3
        state ear = ""
        Scene3D(camera: .perspective(position: [0, 0, 10], target: [0, 0, 0])) {
            Mesh(.box).position([x, 0, 0]).sound("builtin:engine", loop: true).id("horn")
            Mesh(.box).position([6, 0, 0]).id("hero")
        }.frame(width: 200, height: 100).audio(listener: ear)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn")), session = try XCTUnwrap(screen.sound).session
        let camera = LoomAudioListener(position: SIMD3(0, 0, 10), forward: SIMD3(0, 0, -1), up: SIMD3(0, 1, 0))
        func heard(_ x: Float, from ear: SIMD3<Float>) {
            session.update()
            _ = channels()
            let offset = SIMD3(x, 0, 0) - ear, distance = (offset * offset).sum().squareRoot()
            let angle = (offset.x / distance + 1) * .pi / 4, sides = channels()
            XCTAssertEqual(sides.y / sides.x, sin(angle) / cos(angle), accuracy: 0.02)
        }
        XCTAssertEqual(session.position?(horn), SIMD3(3, 0, 0))
        XCTAssertEqual(session.listener3D, camera)
        heard(3, from: camera.position)
        screen.change(0) { $0.set("x", .int(-4)) }
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(session.position?(horn), SIMD3(-4, 0, 0))
        heard(-4, from: camera.position)
        screen.change(0) { $0.set("ear", .string("hero")) }
        screen.frame(size, scale: 1, time: 0.2)
        XCTAssertEqual(session.listener3D, LoomAudioListener(position: SIMD3(6, 0, 0), forward: camera.forward, up: camera.up))
    }

    func testASilentDocumentHasNoSession() throws {
        XCTAssertNil(try show("Text(\"Quiet\")").sound)
    }
}

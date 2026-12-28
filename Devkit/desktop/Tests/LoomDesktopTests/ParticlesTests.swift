@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class ParticlesTests: XCTestCase {
    private let size = CGSize(width: 100, height: 100)

    override func setUp() { loom_panel_begin(100, 100) }
    override func tearDown() { _ = loom_panel_end(0, 0) }

    private func open(_ arguments: String, trust: LoomTrust = .app) throws -> Screen {
        try open(source: """
        state on = true
        on halt(v) { on = !v }
        VStack(spacing: 0) {
            Particles(playing: on, \(arguments)).frame(width: 100, height: 100)
        }
        """, trust: trust)
    }

    private func open(source: String, trust: LoomTrust = .app) throws -> Screen {
        let screen = try Screen(document: try LoomCompiler.compile(source), title: "", size: size, state: [:], trust: trust)
        screen.painter.isActive = { true }
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func element(_ screen: Screen) throws -> Element {
        try XCTUnwrap(screen.hit(CGPoint(x: 1, y: 1)) { $0.kind == .particles }).element
    }

    @discardableResult
    private func spriteStep(_ screen: Screen, _ time: Double) throws -> Particles {
        screen.frame(size, scale: 1, time: time)
        return Particles.of(try element(screen))
    }

    @discardableResult
    private func step(_ screen: Screen, _ time: Double) throws -> RustHostedPage.ParticleFrame {
        screen.frame(size, scale: 1, time: time)
        return try XCTUnwrap(screen.hostedPage?.particles())
    }

    private func more(_ screen: Screen, _ time: Double) throws -> Bool {
        try step(screen, time)
        return screen.hostedPage?.nextWake != nil
    }

    private func paced(_ arguments: String, x: Int = 0) throws -> Double? {
        let screen = try open(source: "ZStack { Particles(\(arguments)).frame(width: 40, height: 40).offset(x: \(x), y: 0) }")
        screen.frame(size, scale: 1, time: 0.5)
        XCTAssertNil(screen.painter.wake)
        return screen.hostedPage?.nextWake
    }

    func testSlowParticlesAskForFewerFramesThanFastOnes() throws {
        XCTAssertEqual(try paced("birthRate: 6, lifetime: 1.5, velocity: 0.1, scale: 0.05, scaleRange: 0.02"), Particles.slowFrame)
        XCTAssertEqual(try paced("birthRate: 6, lifetime: 1.5, velocity: 60"), Particles.frame)
        XCTAssertEqual(try paced("birthRate: 6, lifetime: 1.5, velocity: 0, yAcceleration: 200"), Particles.frame)
        XCTAssertEqual(try paced("birthRate: 6, lifetime: 0.3, velocity: 0"), Particles.frame)
    }

    func testParticlesOutsideTheWindowAskForNoFrames() throws {
        XCTAssertNil(try paced("birthRate: 6, lifetime: 1.5, velocity: 0.1, scale: 0.05", x: 110))
    }

    func testParticlesThatFlyInFromOutsideKeepMoving() throws {
        XCTAssertEqual(try paced("birthRate: 6, lifetime: 20, velocity: 200, direction: 180", x: 110), Particles.frame)
        XCTAssertEqual(try paced("x: -2, birthRate: 6, lifetime: 1.5, velocity: 0.1, scale: 0.05", x: 110), Particles.slowFrame)
    }

    func testParticlesThatComeBackMoveAtOnceAndAFinishedBurstStaysOver() throws {
        for (burst, away) in [(true, 110), (true, 2000), (false, 110), (false, 2000)] {
            let screen = try open(source: """
            state x = 0
            on move(to) { x = to }
            ZStack { Particles(\(burst ? "duration: 0.5, " : "")birthRate: 10, lifetime: 1, velocity: 1, scale: 0.05).frame(width: 40, height: 40).offset(x: x, y: 0) }
            """)
            XCTAssertEqual(screen.hostedPage?.nextWake, Particles.slowFrame)
            for (time, x) in [(0.1, away), (3, 0)] {
                XCTAssertTrue(screen.send("move", [.int(x)]))
                screen.frame(size, scale: 1, time: time)
                XCTAssertEqual(screen.hostedPage?.nextWake, x == 0 && !burst ? Particles.slowFrame : nil, "\(burst) \(away) \(time)")
            }
            XCTAssertEqual(try XCTUnwrap(screen.hostedPage?.particles()).sparks.isEmpty, burst)
        }
    }

    func testParticlesAreBornAndDieWithTheClock() throws {
        let screen = try open("birthRate: 10, lifetime: 1, velocity: 0")
        XCTAssertEqual(try step(screen, 0).sparks.count, 1)
        XCTAssertEqual(try step(screen, 0.55).sparks.count, 6)
        XCTAssertEqual(try step(screen, 3).sparks.count, 10)
    }

    func testTheSameClockGivesTheSameParticles() throws {
        let arguments = "birthRate: 20, lifetime: 1.5, lifetimeRange: 0.5, velocity: 30, velocityRange: 10, emissionRange: 360, spin: 90, scaleRange: 0.3, colorRange: 0.2, alphaRange: 0.2"
        let walked = try open(arguments), jumped = try open(arguments)
        for time in stride(from: 0.0, through: 3, by: 1.0 / 60) { try step(walked, time) }
        let sparks = try step(jumped, 3).sparks
        XCTAssertFalse(sparks.isEmpty)
        XCTAssertEqual(try step(walked, 3).sparks, sparks)
    }

    func testParticlesFlyAlongTheirDirection() throws {
        let right = try step(try open("birthRate: 1, lifetime: 2, velocity: 100, direction: 0"), 0.5).sparks
        XCTAssertEqual(right.count, 1)
        XCTAssertEqual(try XCTUnwrap(right.first).x, 100, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(right.first).y, 50, accuracy: 1e-9)
        let up = try step(try open("birthRate: 1, lifetime: 2, velocity: 100"), 0.5).sparks
        XCTAssertEqual(try XCTUnwrap(up.first).x, 50, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(up.first).y, 0, accuracy: 1e-9)
        let falling = try step(try open("birthRate: 1, lifetime: 2, velocity: 0, yAcceleration: 100, scaleSpeed: -1"), 0.5).sparks
        XCTAssertEqual(try XCTUnwrap(falling.first).y, 62.5, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(falling.first).scale, 0.5, accuracy: 1e-9)
    }

    func testColoursAndAlphaFollowTheLifetime() throws {
        let blend = try step(try open("birthRate: 1, lifetime: 2, colors: [\"#ff0000\", \"#0000ff\"]"), 1).sparks
        XCTAssertEqual(try XCTUnwrap(blend.first).ink.r, 0.5, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(blend.first).ink.b, 0.5, accuracy: 0.01)
        let fading = try step(try open("birthRate: 1, lifetime: 2, alphaSpeed: -1"), 0.25).sparks
        XCTAssertEqual(try XCTUnwrap(fading.first).ink.a, 0.75, accuracy: 1e-9)
    }

    func testForegroundRecoloursLiveParticlesAndPreservesEmission() throws {
        let screen = try open(source: """
        state changed = false
        on recolour() { changed = true }
        VStack(spacing: 0) {
            Particles(birthRate: 2, lifetime: 1, duration: 0.75, velocity: 100, direction: 0,
                cells: [["size": 8], ["color": "#00ff00"]])
                .foreground(changed ? "#0000ff" : "#ff0000").frame(width: 100, height: 100)
        }
        """)
        let particles = try step(screen, 0.625)
        let original = particles.sparks
        XCTAssertEqual(particles.cells, [0, 0, 1, 1])
        XCTAssertEqual(original.map(\.ink), [Ink(1, 0, 0), Ink(1, 0, 0), Ink(0, 1, 0), Ink(0, 1, 0)])
        var expected = original
        for i in particles.cells.indices where particles.cells[i] == 0 { expected[i].ink = Ink(0, 0, 1) }

        XCTAssertTrue(screen.send("recolour"))
        let updated = try step(screen, 0.625)
        XCTAssertEqual(updated.id, particles.id)
        XCTAssertEqual(updated.sparks, expected)
        XCTAssertEqual(try step(screen, 1.125).sparks.map(\.x), [112.5, 112.5])
        XCTAssertTrue(try step(screen, 1.5).sparks.isEmpty)
    }

    func testPaletteTokenUpdatesReachParticleColourKeys() throws {
        let screen = try open(source: """
        meta tokensState = "palette"
        state palette = ["spark": "#ff0000"]
        on recolour() { palette = ["spark": "#0000ff"] }
        VStack(spacing: 0) {
            Particles(birthRate: 1, lifetime: 2, color: "#00ff00", colors: ["spark", "#ffffff"])
                .foreground("#000000").frame(width: 100, height: 100)
        }
        """)
        let particles = try step(screen, 0.5)
        var expected = try XCTUnwrap(particles.sparks.first)
        XCTAssertEqual(expected.ink, Ink(1, 0.25, 0.25))

        XCTAssertTrue(screen.send("recolour"))
        expected.ink = Ink(0.25, 0.25, 1)
        XCTAssertEqual(try step(screen, 0.5).sparks, [expected])
    }

    func testPaletteChangesPreservePerParticleVariation() throws {
        func scene(_ tint: String, _ accent: String) throws -> Screen {
            try open(source: """
            meta tokensState = "palette"
            state palette = ["spark": "\(tint)", "accent": "\(accent)"]
            on recolour() { palette = ["spark": "#3366aa", "accent": "#44aa33"] }
            VStack(spacing: 0) {
                Particles(birthRate: 4, lifetime: 2, velocityRange: 25, colorRange: 0.1,
                    cells: [["size": 6], ["color": "accent"], ["color": "#112233"]])
                    .foreground("spark").frame(width: 100, height: 100)
            }
            """)
        }
        let screen = try scene("#aa6633", "#aa3344")
        let reference = try scene("#3366aa", "#44aa33")
        let before = try step(screen, 0.75).sparks
        let expected = try step(reference, 0.75).sparks
        XCTAssertEqual(before.count, 12)
        XCTAssertNotEqual(before.prefix(4), expected.prefix(4))
        XCTAssertNotEqual(before.dropFirst(4).prefix(4), expected.dropFirst(4).prefix(4))
        XCTAssertEqual(before.suffix(4), expected.suffix(4))
        XCTAssertTrue(screen.send("recolour"))
        XCTAssertEqual(try step(screen, 0.75).sparks, expected)
    }

    func testTheEmitterAreaShapesWhereParticlesStart() throws {
        let line = try step(try open("birthRate: 50, lifetime: 1, velocity: 0, shape: \"line\", width: 0.5"), 0.9).sparks
        XCTAssertGreaterThan(line.count, 20)
        XCTAssertTrue(line.allSatisfy { $0.y == 50 && $0.x >= 25 && $0.x <= 75 })
        XCTAssertGreaterThan(Set(line.map(\.x)).count, 10)
        let box = try step(try open("birthRate: 50, lifetime: 1, velocity: 0, shape: \"rectangle\", mode: \"outline\""), 0.9).sparks
        XCTAssertTrue(box.allSatisfy { $0.x == 0 || $0.x == 100 || $0.y == 0 || $0.y == 100 })
    }

    func testACircularEmitterUsesItsWidthForBothAxes() throws {
        let options = "birthRate: 50, lifetime: 1, velocity: 0, shape: \"circle\", width: 0.1, height: 0.05"
        let rim = try step(try open(options + ", mode: \"outline\""), 0.9).sparks
        XCTAssertGreaterThan(rim.count, 20)
        for spark in rim { XCTAssertEqual(hypot(spark.x - 50, spark.y - 50), 5, accuracy: 1e-9) }
        let disc = try step(try open(options + ", mode: \"surface\""), 0.9).sparks
        XCTAssertEqual(disc, try step(try open(options.replacingOccurrences(of: "0.05", with: "0.1") + ", mode: \"surface\""), 0.9).sparks)
    }

    func testMovingThePlayheadOnlyMovesNewSparks() throws {
        let screen = try open(source: """
        state x = 0.1
        on move(v) { x = v }
        VStack {
            Particles(x: x, y: x, direction: 0, velocity: 10, lifetime: 1,
                      cells: [["birthRate": 4], ["birthRate": 2]]).frame(width: 100, height: 100)
        }
        """)
        XCTAssertTrue(screen.send("move", [.double(0.5)]))
        try step(screen, 0.375)
        XCTAssertTrue(screen.send("move", [.double(0.75)]))
        let sparks = try step(screen, 0.75).sparks
        XCTAssertEqual(sparks.map(\.x), [17.5, 15, 52.5, 75, 17.5, 52.5])
        XCTAssertEqual(sparks.map(\.y), [10, 10, 50, 75, 10, 50])
        XCTAssertTrue(try step(screen, 2).sparks.allSatisfy { $0.y == 75 })
    }

    func testChangingTheSourceBetweenBurstsPreservesTheFirstBurst() throws {
        let screen = try open(source: """
        state on = true
        state small = false
        on stop() { on = false; small = true }
        on start() { on = true }
        VStack {
            Particles(playing: on, birthRate: 4, duration: 0.5, lifetime: 3, velocity: 0,
                      shape: "rectangle", width: small ? 0 : 1, height: small ? 0 : 1).frame(width: 100, height: 100)
        }
        """)
        let first = try step(screen, 0.5).sparks
        XCTAssertEqual(first.count, 2)
        XCTAssertTrue(screen.send("stop"))
        XCTAssertEqual(try step(screen, 1).sparks, first)
        XCTAssertTrue(screen.send("start"))
        try step(screen, 1.5)
        let both = try step(screen, 2).sparks
        XCTAssertEqual(Array(both.prefix(2)), first)
        XCTAssertEqual(both.dropFirst(2).map(\.x), [50, 50])
        XCTAssertEqual(both.dropFirst(2).map(\.y), [50, 50])
    }

    func testQuickRestartsAndMovesKeepAShortHistory() throws {
        let screen = try open(source: """
        state on = true
        state x = 0
        on toggle(v) { on = !on; x = v }
        VStack { Particles(playing: on, x: x, birthRate: 4, duration: 0.5, lifetime: 600, lifetimeRange: 600, velocity: 0).frame(width: 100, height: 100) }
        """)
        for turn in 1...3300 {
            XCTAssertTrue(screen.send("toggle", [.double(Double(turn) / 3300)]))
            try step(screen, Double(turn) / 2)
        }
        let particles = try step(screen, 1650)
        XCTAssertEqual(particles.runs, Particles.bursts)
        XCTAssertLessThanOrEqual(particles.sources, Int(Particles.most))
        XCTAssertFalse(particles.sparks.isEmpty)
    }

    func testFramesAreRequestedOnlyWhileParticlesLiveOrAreBorn() throws {
        let screen = try open("birthRate: 10, lifetime: 1, velocity: 0, duration: 0.5")
        XCTAssertTrue(try more(screen, 0.4))
        XCTAssertTrue(try more(screen, 1))
        XCTAssertFalse(try more(screen, 1.6))
        XCTAssertTrue(try step(screen, 1.6).sparks.isEmpty)
        let steady = try open("birthRate: 0, lifetime: 1")
        XCTAssertFalse(try more(steady, 0))
    }

    func testABurstPausesInAnInactiveWindowAndResumesWithoutCatchingUp() throws {
        let options = "birthRate: 8, duration: 0.5, lifetime: 1, velocity: 20, spin: 90, alphaSpeed: -1"
        let screen = try open(options)
        let before = try step(screen, 0.25).sparks
        XCTAssertNotNil(screen.hostedPage?.nextWake)
        screen.painter.glass.keyWindow = { false }
        screen.painter.isActive = { false }
        XCTAssertEqual(try step(screen, 2).sparks, before)
        XCTAssertNil(screen.painter.wake ?? screen.hostedPage?.nextWake)
        screen.painter.isActive = { true }
        XCTAssertEqual(try step(screen, 10).sparks, before)
        XCTAssertNotNil(screen.hostedPage?.nextWake)
        XCTAssertEqual(try step(screen, 10.25).sparks, try step(try open(options), 0.5).sparks)
        XCTAssertTrue(try step(screen, 12).sparks.isEmpty)
        XCTAssertNil(screen.painter.wake ?? screen.hostedPage?.nextWake)
    }

    func testPausingStopsBirthsAndResumingContinues() throws {
        let screen = try open("birthRate: 10, lifetime: 1, velocity: 0")
        XCTAssertEqual(try step(screen, 0.55).sparks.count, 6)
        screen.send("halt", [.bool(true)])
        XCTAssertEqual(try step(screen, 0.55).sparks.count, 6)
        XCTAssertTrue(try more(screen, 0.8))
        XCTAssertFalse(try more(screen, 5))
        XCTAssertTrue(try step(screen, 5).sparks.isEmpty)
        screen.send("halt", [.bool(false)])
        XCTAssertEqual(try step(screen, 5).sparks.count, 0)
        XCTAssertEqual(try step(screen, 5.2).sparks.count, 2)
    }

    func testTheLiveParticleCountIsBounded() throws {
        let sparks = try step(try open("birthRate: 100000, lifetime: 10"), 20).sparks
        XCTAssertGreaterThan(sparks.count, 0)
        XCTAssertLessThanOrEqual(Double(sparks.count), Particles.most)
    }

    func testFadedSparksLeaveRoomForTheNextBurst() throws {
        let screen = try open(source: """
        state on = true
        on play(v) { on = v }
        VStack { Particles(playing: on, birthRate: 3000, duration: 0.5, lifetime: 10, velocity: 0, alphaSpeed: -2).frame(width: 100, height: 100) }
        """)
        XCTAssertFalse(try step(screen, 0.4).sparks.isEmpty)
        XCTAssertTrue(screen.send("play", [.bool(false)]))
        XCTAssertTrue(try step(screen, 1.5).sparks.isEmpty)
        XCTAssertNotNil(screen.hostedPage?.nextWake)
        XCTAssertTrue(screen.send("play", [.bool(true)]))
        try step(screen, 1.5)
        XCTAssertGreaterThan(try step(screen, 2).sparks.count, 1000)
    }

    func testRecolouringAPausedEmitterKeepsTheLiveSparks() throws {
        let screen = try open(source: """
        state on = true
        state blue = false
        on pause() { on = false }
        on recolour() { blue = true }
        VStack {
            Particles(playing: on, birthRate: 4, lifetime: 1, velocity: 10, direction: 0)
                .foreground(blue ? "#0000ff" : "#ff0000").frame(width: 100, height: 100)
        }
        """)
        try step(screen, 0.25)
        XCTAssertTrue(screen.send("pause"))
        let before = try step(screen, 0.375).sparks
        XCTAssertEqual(before.map(\.ink), [Ink(1, 0, 0), Ink(1, 0, 0)])
        XCTAssertTrue(screen.send("recolour"))
        let after = try step(screen, 0.5).sparks
        XCTAssertEqual(after.map(\.ink), [Ink(0, 0, 1), Ink(0, 0, 1)])
        XCTAssertEqual(after.map(\.x), [55, 52.5])
        XCTAssertTrue(try step(screen, 1.5).sparks.isEmpty)
    }

    func testTheModifierDrawsItsParticlesWhenItAsksForSpriteKit() throws {
        let screen = try open(source: """
        VStack(spacing: 0) {
            Rect().frame(width: 100, height: 100).particles(birthRate: 10, lifetime: 1, velocity: 0, engine: "spritekit")
        }
        """)
        let view = try XCTUnwrap(screen.hit(CGPoint(x: 1, y: 1)) { $0.style.particles != .null }).element
        let particles = Particles()
        let palette = try Palette(file: nil, name: "Day")
        _ = particles.update(view, palette, 0, in: size)
        _ = particles.update(view, palette, 0.55, in: size)
        XCTAssertEqual(particles.sparks.count, 6)
    }

    func testSpriteBurstMovesInScreenCoordinatesAndStopsAtItsLastDeath() throws {
        let screen = try open(#"engine: "spritekit", count: 2, birthRate: 2, lifetime: 1, velocity: 20, xAcceleration: 8, yAcceleration: 4, spin: 180"#)
        let particles = try spriteStep(screen, 0.5)
        XCTAssertEqual(particles.sparks.count, 2)
        let first = try XCTUnwrap(particles.sparks.first)
        XCTAssertEqual(first.x, 51, accuracy: 1e-8)
        XCTAssertEqual(first.y, 40.5, accuracy: 1e-8)
        XCTAssertEqual(first.turn, -.pi / 2, accuracy: 1e-8)
        XCTAssertEqual(try spriteStep(screen, 1).sparks, [first])
        XCTAssertEqual(screen.painter.paced, Particles.frame)
        XCTAssertTrue(try spriteStep(screen, 1.5).sparks.isEmpty)
        XCTAssertNil(screen.painter.wake ?? screen.painter.paced)
    }

    func testSpritePauseDrainsTheLiveSetAndOnlyFiniteBurstsRestart() throws {
        for count in [0, 2] {
            let screen = try open("engine: \"spritekit\", count: \(count), birthRate: 2, lifetime: 2, velocity: 10, direction: 0")
            try spriteStep(screen, 0.25)
            XCTAssertTrue(screen.send("halt", [.bool(true)]))
            XCTAssertEqual(try spriteStep(screen, 0.25).sparks.count, 1)
            XCTAssertEqual(try spriteStep(screen, 0.75).sparks.map(\.x), [57.5])
            XCTAssertTrue(screen.send("halt", [.bool(false)]))
            XCTAssertEqual(try spriteStep(screen, 0.75).sparks.map(\.x), count == 0 ? [57.5] : [50])
            XCTAssertEqual(try spriteStep(screen, 1).sparks.map(\.x), count == 0 ? [60, 50] : [52.5])
            XCTAssertTrue(screen.send("halt", [.bool(true)]))
            try spriteStep(screen, 1)
            XCTAssertTrue(try spriteStep(screen, 4).sparks.isEmpty)
            XCTAssertNil(screen.painter.wake ?? screen.painter.paced)
        }
    }

    func testSpriteFieldsChangeTrajectoriesAndAreIndependentOfFrameCadence() throws {
        func sample(_ field: String, strength: Double, walked: Bool = false) throws -> Spark {
            let screen = try open("engine: \"spritekit\", count: 1, velocity: 20, direction: 0, field: \"\(field)\", strength: \(strength)")
            if walked { for i in 1...75 { try spriteStep(screen, Double(i) / 76) } }
            return try XCTUnwrap(spriteStep(screen, 1).sparks.first)
        }
        let straight = try sample("unknown", strength: 1)
        XCTAssertEqual(try sample("gravity", strength: 2).y, 59.8, accuracy: 1e-8)
        XCTAssertEqual(try sample("drag", strength: 1).x, 50 + 20 * (1 - exp(-1.0)), accuracy: 1e-6)
        XCTAssertLessThan(try sample("radialGravity", strength: 1).x, straight.x)
        XCTAssertGreaterThan(try sample("radialGravity", strength: -1).x, straight.x)
        XCTAssertLessThan(try sample("vortex", strength: 1).y, straight.y)
        XCTAssertGreaterThan(try sample("vortex", strength: -1).y, straight.y)
        XCTAssertNotEqual(try sample("noise", strength: 1), try sample("turbulence", strength: 1))
        for name in ["gravity", "drag", "radialGravity", "vortex", "noise", "turbulence"] {
            let spark = try sample(name, strength: 1)
            XCTAssertNotEqual(spark, straight, name)
            XCTAssertEqual(try sample(name, strength: 0), straight, name)
            XCTAssertEqual(try sample(name, strength: 1, walked: true), spark, name)
        }
    }

    func testSpriteTracksReplaceSpeedAndCombineColorAlphaWithParticleAlpha() throws {
        let screen = try open(##"engine: "spritekit", lifetime: 4, count: 1, size: 27, image: "spark", scales: [1, 3, 2], alphas: [1, 0], times: [0, 0.25, 1], colors: ["#ff0000", "#00ff0080", "#0000ff"], scaleSpeed: -10, alphaSpeed: -5"##)
        let particles = try spriteStep(screen, 1)
        let key = try XCTUnwrap(particles.sparks.first)
        XCTAssertEqual(particles.sides, [27])
        XCTAssertEqual(particles.names, ["spark"])
        XCTAssertEqual(key.scale, 3)
        XCTAssertEqual(key.ink, Ink(0, 1, 0, 0.75 * 128 / 255))
        let between = try XCTUnwrap(spriteStep(screen, 2.5).sparks.first)
        XCTAssertEqual(between.scale, 2.5)
        XCTAssertEqual(between.ink.g, 0.5)
        XCTAssertEqual(between.ink.b, 0.5)
        XCTAssertEqual(between.ink.a, 0.375 * (0.5 + 64 / 255), accuracy: 1e-9)
    }

    func testSpriteRangesVaryAtBirthWithinTheSpecifiedFullWidths() throws {
        let source = #"engine: "spritekit", birthRate: 64, count: 32, lifetime: 2, lifetimeRange: 1, velocity: 0, rangeX: 12, rangeY: 8, spinRange: 90, alphaRange: 0.6, scaleRange: 0.8"#
        let screen = try open(source)
        let first = try spriteStep(screen, 0.5).sparks
        XCTAssertEqual(first.count, 32)
        XCTAssertTrue(first.allSatisfy { (44...56).contains($0.x) && (46...54).contains($0.y) && abs($0.turn) <= .pi / 4 })
        XCTAssertTrue(first.allSatisfy { (0.6...1.4).contains($0.scale) && (0.7...1).contains($0.ink.a) })
        for values in [first.map(\.x), first.map(\.y), first.map(\.scale), first.map(\.turn), first.map(\.ink.a)] {
            XCTAssertGreaterThan(Set(values).count, 4)
        }
        XCTAssertEqual(try spriteStep(try open(source), 1.49).sparks, first)
        let survivors = try spriteStep(screen, 2.25).sparks
        XCTAssertGreaterThan(survivors.count, 0)
        XCTAssertLessThan(survivors.count, first.count)
        XCTAssertTrue(try spriteStep(screen, 3).sparks.isEmpty)
    }

    func testSpriteClockFreezesWhenInactiveHiddenOrCulledAndReleasesOnRemoval() throws {
        let screen = try open(source: """
        state hide = false
        state away = false
        state exists = true
        on toggle() { hide = !hide }
        on move() { away = !away }
        on remove() { exists = false }
        ZStack {
            if exists {
                Particles(engine: "spritekit", count: 1, lifetime: 3, velocity: 20, direction: 0)
                    .frame(width: 100, height: 100).hidden(hide).offset(x: away ? 110 : 0)
            }
        }
        """)
        weak var particles: Particles?
        particles = try spriteStep(screen, 0.5)
        XCTAssertEqual(particles?.sparks.first?.x, 60)
        screen.painter.glass.keyWindow = { false }
        screen.painter.isActive = { false }
        try spriteStep(screen, 4)
        XCTAssertEqual(particles?.sparks.first?.x, 60)
        XCTAssertNil(screen.painter.wake ?? screen.painter.paced)
        screen.painter.isActive = { true }
        try spriteStep(screen, 5)
        for action in ["toggle", "move"] {
            XCTAssertTrue(screen.send(action))
            screen.frame(size, scale: 1, time: screen.painter.time + 3)
            XCTAssertNil(screen.painter.wake ?? screen.painter.paced)
            XCTAssertTrue(screen.send(action))
            try spriteStep(screen, screen.painter.time + 4)
            XCTAssertEqual(particles?.sparks.first?.x, 60)
        }
        try spriteStep(screen, screen.painter.time + 0.5)
        XCTAssertEqual(particles?.sparks.first?.x, 70)
        XCTAssertTrue(screen.send("remove"))
        screen.frame(size, scale: 1, time: screen.painter.time + 1)
        XCTAssertNil(screen.painter.wake ?? screen.painter.paced)
        XCTAssertNil(particles)
    }

    func testSpriteMoveAndResizeOnlyAffectLaterBirthsAndOnlyVisibleColorsRestart() throws {
        let screen = try open(source: """
        meta tokensState = "palette"
        state palette = ["dot": "#0000ff"]
        state moved = false
        on move() {
            moved = true
            palette = ["dot": "#0000ff", "unused": "#abcdef"]
        }
        on recolor() { palette = ["dot": "#ff0000"] }
        ZStack {
            Particles(engine: "spritekit", birthRate: 2, x: moved ? 0.75 : 0.25, y: 0.25,
                color: "dot", velocity: 0).frame(width: moved ? 200 : 100, height: 100)
        }
        """)
        let particles = try spriteStep(screen, 0.25)
        XCTAssertEqual(particles.sparks.map(\.x), [25])
        XCTAssertTrue(screen.send("move"))
        XCTAssertEqual(try spriteStep(screen, 1).sparks.map(\.x), [25, 25, 150])
        XCTAssertEqual(particles.sparks.map(\.ink), Array(repeating: Ink(0, 0, 1), count: 3))
        XCTAssertTrue(screen.send("recolor"))
        XCTAssertEqual(try spriteStep(screen, 1.25).sparks, [Spark(x: 150, y: 25, ink: Ink(1, 0, 0))])
    }

    func testSpriteLimitsDiscardExpiredBirthsAndRejectMalformedInput() throws {
        let palette = try Palette(file: nil, name: "Night")
        let e = try element(open(#"engine: "spritekit", birthRate: 9999999, lifetime: 1, velocity: 0, count: 9999999"#))
        let p = Particles.of(e)
        XCTAssertTrue(p.update(e, palette, 0, in: size, limit: 300))
        XCTAssertTrue(p.update(e, palette, 50, in: size, limit: 300))
        XCTAssertEqual(p.sparks.count, 300)
        XCTAssertFalse(p.update(e, palette, 102, in: size, limit: 300))
        XCTAssertTrue(p.sparks.isEmpty)
        XCTAssertTrue(p.update(e, palette, 0, in: size))
        XCTAssertTrue(p.update(e, palette, 600, in: size))
        XCTAssertEqual(p.sparks.count, Int(Particles.most))
        XCTAssertFalse(p.update(e, palette, .greatestFiniteMagnitude, in: size))
        XCTAssertTrue(p.sparks.isEmpty)
        let malformed = try open(#"engine: "spritekit", size: "inf", birthRate: 1, scales: ["nan", 2], alphas: [1, 1], times: ["nan", "inf"], field: "noise", strength: "nan""#)
        let samples = try spriteStep(malformed, 0.5).sparks
        XCTAssertEqual(samples.count, 1)
        for value in samples {
            XCTAssertTrue([value.x, value.y, value.scale, value.ink.a].allSatisfy(\.isFinite))
        }
        for archive in [#""Fire.sks""#, #"engine: "spritekit", image: "Fire.sks""#] {
            let archived = try open(archive)
            XCTAssertTrue(try spriteStep(archived, 1).sparks.isEmpty)
            XCTAssertNil(archived.painter.wake ?? archived.painter.paced)
        }
    }

    func testSpritePausingBetweenFramesPreservesBirthsBeforeThePause() throws {
        let scene = try open(#"engine: "spritekit", birthRate: 4, velocity: 20, direction: 0"#)
        XCTAssertTrue(scene.send("halt", [.bool(true)]))
        XCTAssertEqual(try spriteStep(scene, 0.625).sparks.map(\.x), [62.5, 57.5, 52.5])
        XCTAssertTrue(scene.send("halt", [.bool(false)]))
        XCTAssertEqual(try spriteStep(scene, 1.625).sparks.map(\.x), [82.5, 77.5, 72.5])
        XCTAssertEqual(try spriteStep(scene, 1.75).sparks.map(\.x), [85, 80, 75, 50])
    }

    func testSpriteKeyRestartsAnInvisibleBirthAndAChangingClockDoesNotReviveIt() throws {
        let scene = try open(source: """
        state generation = 0
        on restart() { generation = generation + 1 }
        ZStack {
            Particles(engine: "spritekit", key: generation, lifetime: 1, count: 1, alphas: [0, 1, 0],
                velocity: 30, direction: 0, velocityRange: 20, emissionRange: 40)
                .foreground("#800080").frame(width: 100, height: 100)
        }
        """)
        XCTAssertTrue(try spriteStep(scene, 0).sparks.isEmpty)
        XCTAssertEqual(scene.painter.paced, Particles.frame)
        let spark = try XCTUnwrap(spriteStep(scene, 0.5).sparks.first)
        XCTAssertEqual(spark.ink, Ink(rgb: 0x800080))
        XCTAssertTrue((10...20).contains(hypot(spark.x - 50, spark.y - 50)))
        XCTAssertLessThanOrEqual(abs(atan2(spark.y - 50, spark.x - 50)), Double.pi / 9)
        XCTAssertTrue(try spriteStep(scene, 2).sparks.isEmpty)
        XCTAssertNil(scene.painter.wake ?? scene.painter.paced)
        XCTAssertTrue(try spriteStep(scene, 12).sparks.isEmpty)
        XCTAssertTrue(scene.send("restart"))
        XCTAssertTrue(try spriteStep(scene, 12).sparks.isEmpty)
        XCTAssertEqual(scene.painter.paced, Particles.frame)
        XCTAssertEqual(try spriteStep(scene, 12.5).sparks, [spark])
        XCTAssertTrue(try spriteStep(scene, 0).sparks.isEmpty)
        XCTAssertEqual(try spriteStep(scene, 0.5).sparks, [spark])
    }

    func testMovingAFieldDoesNotAdvanceItsParticlesTwiceWithinAFrame() throws {
        let scene = try open(source: """
        state px = 0.3
        on move() { px = 0.7 }
        ZStack {
            Particles(engine: "spritekit", x: px, velocity: 20, count: 1, field: "vortex")
                .frame(width: 100, height: 100)
        }
        """)
        XCTAssertTrue(scene.send("move"))
        let first = try XCTUnwrap(spriteStep(scene, 0.125).sparks.first)
        XCTAssertEqual(try spriteStep(scene, 0.125).sparks, [first])
    }

    func testMovingAFieldPreservesTheElapsedFractionOfALongStep() throws {
        let scene = try open(source: """
        state px = 0.5
        on move() { px = 0.8 }
        ZStack {
            Particles(engine: "spritekit", x: px, velocity: 0, count: 1, lifetime: 600, field: "vortex", strength: 8)
                .frame(width: 100, height: 100)
        }
        """)
        XCTAssertTrue(scene.send("move"))
        XCTAssertEqual(try spriteStep(scene, 1).sparks.first?.y, 50)
        let next = try XCTUnwrap(spriteStep(scene, 1.0001).sparks.first)
        XCTAssertEqual(next.y, 50.000000392, accuracy: 1e-10)
        XCTAssertEqual(try XCTUnwrap(spriteStep(scene, 1.1).sparks.first).y, 50.392, accuracy: 1e-9)
        XCTAssertEqual(try XCTUnwrap(spriteStep(scene, 2.5).sparks.first).y, 138.2, accuracy: 1e-9)
    }

    func testFullSpriteEmittersKeepTheSameBirthsWhenWalkingAndJumping() throws {
        let palette = try Palette(file: nil, name: "Day")
        for limit in [300, 1500] {
            let e = try element(open("engine: \"spritekit\", birthRate: \(limit), lifetime: 1, velocity: 20, direction: 0"))
            let walked = Particles()
            for frame in 0...180 {
                let time = Double(frame) / 60
                XCTAssertTrue(walked.update(e, palette, time, in: size, limit: limit))
                guard frame >= 60 else { continue }
                let jumped = Particles()
                XCTAssertTrue(jumped.update(e, palette, 0, in: size, limit: limit))
                XCTAssertTrue(jumped.update(e, palette, time, in: size, limit: limit))
                XCTAssertTrue(walked.sparks == jumped.sparks, "limit \(limit), frame \(frame)")
                if frame == 61 {
                    XCTAssertEqual(walked.sparks.count, limit)
                    XCTAssertEqual(walked.sparks.last?.x, 50)
                }
            }
        }
    }

    func testAdditiveRenderModeShortBurstsAndUntrustedLimits() throws {
        let additive = try open(#"renderMode: "additive", duration: 0.005, birthRate: 100, lifetime: 1, velocity: 0"#)
        let burst = try spriteStep(additive, 0.015)
        XCTAssertTrue(burst.additive)
        XCTAssertEqual(burst.sparks.count, 2)
        let standard = try open("birthRate: 1000, lifetime: 30, duration: 20", trust: .untrusted)
        let limited = try step(standard, 5).sparks.count
        XCTAssertGreaterThan(limited, 0)
        XCTAssertLessThanOrEqual(limited, Int(LoomLimits.untrusted.particles))
        XCTAssertTrue(try step(standard, 21).sparks.isEmpty)
        let sprite = try open(#"engine: "spritekit", count: 1, birthRate: 1, lifetime: 30, velocity: 0"#, trust: .untrusted)
        XCTAssertEqual(try spriteStep(sprite, 5).sparks.count, 1)
        XCTAssertTrue(try spriteStep(sprite, 11).sparks.isEmpty)
    }
}

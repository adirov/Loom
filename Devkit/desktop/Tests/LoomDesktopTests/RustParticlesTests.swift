#if DEBUG && (os(Linux) || os(Windows))
@testable import LoomRenderer
import LoomCore
import XCTest

final class RustParticlesTests: RustPageTestCase {
    private enum Engine { case swift, page, pageWithState }

    private func film(_ source: String, by engine: Engine, _ active: [Bool], drawnByRust: Bool = true, isPicture: Bool = false, _ steps: [Int: (Screen) -> Void] = [:]) throws -> TestPNG.Picture {
        let (draws, isWindowActive, capturing) = (Screen.rustDrawing, Screen.isWindowActive, GlassHost.capturing)
        defer { (Screen.rustDrawing, Screen.isWindowActive, GlassHost.capturing) = (draws, isWindowActive, capturing) }
        var frame = 0
        Screen.rustDrawing = engine == .page
        GlassHost.capturing = isPicture
        Screen.isWindowActive = { active[min(frame, active.count - 1)] }
        let state = engine == .pageWithState || !steps.isEmpty ? "state on = true\nstate x = 0.5\n" : ""
        let data = try play("\(state)ZStack { \(source) }.fillWidth().fillHeight().background(\"#203040\")", inRust: engine == .pageWithState, active.indices.map { index in
            { screen in
                frame = index + 1
                steps[index]?(screen)
            }
        }, step: 0.05, prepare: { ($0.painter.isActive, $0.painter.glass.keyWindow) = (Screen.isWindowActive, { GlassHost.capturing || Screen.isWindowActive() }) }, staysInRust: false) { screen in
            XCTAssertEqual(screen.drawsRustPage, engine != .swift && drawnByRust, "\(engine) \(source)")
        }
        return try XCTUnwrap(TestPNG.decode(data))
    }

    private func compare(_ source: String, _ active: [Bool] = Array(repeating: true, count: 24), steps: [Int: (Screen) -> Void] = [:], isPicture: Bool = false, line: UInt = #line) throws {
        let swift = try film(source, by: .swift, active, isPicture: isPicture, steps)
        XCTAssertGreaterThan(Set(stride(from: 0, to: swift.rgba.count, by: 4).map { Array(swift.rgba[$0..<$0 + 3]) }).count, 1, "nothing is drawn: \(source)", line: line)
        for engine in steps.isEmpty ? [Engine.page, .pageWithState] : [.pageWithState] {
            let rust = try film(source, by: engine, active, isPicture: isPicture, steps)
            let differing = zip(swift.rgba, rust.rgba).filter { $0 != $1 }.map { abs(Int($0) - Int($1)) }
            XCTAssertEqual(differing.count, 0, "\(engine) \(source): up to \(differing.max() ?? 0)", line: line)
        }
    }

    func testRustDrawsTheSameParticlesAsSwift() throws {
        for particles in [
            "birthRate: 30, lifetime: 1.5, velocity: 60, emissionRange: 180, color: \"#ffcc00\"",
            "birthRate: 40, lifetime: 1, lifetimeRange: 0.5, velocity: 30, velocityRange: 20, emissionRange: 360, yAcceleration: 80, size: 5, color: .accent",
            "birthRate: 40, velocity: 0, shape: \"circle\", mode: \"outline\", width: 0.8, height: 0.8, color: \"#ff3355\"",
            "birthRate: 40, velocity: 0, shape: \"circle\", width: 0.8, height: 0.8, scale: 0.5, scaleRange: 0.4, scaleSpeed: -0.2",
            "birthRate: 40, velocity: 0, shape: \"rectangle\", mode: \"outline\", width: 0.9, height: 0.6, colorRange: 0.4, color: \"#808080\"",
            "birthRate: 40, velocity: 20, shape: \"line\", x: 0.5, y: 0.9, width: 1, alphaSpeed: -0.5, alphaRange: 0.3",
            "birthRate: 50, velocity: 40, emissionRange: 180, colors: [\"#ff0000\", \"#00ff00\", \"#0000ff00\"], times: [0, 0.3, 1]",
            "duration: 0.6, birthRate: 60, lifetime: 2, velocity: 50, emissionRange: 360",
            "cells: [[\"birthRate\": 10, \"color\": \"#ff0000\"], [\"birthRate\": 20, \"direction\": 90, \"size\": 12]], velocity: 35, emissionRange: 40",
        ] {
            try compare("Particles(\(particles)).frame(width: 160, height: 140)")
            try compare("Rect().fill(\"#405060\").frame(width: 100, height: 60).particles(\(particles))")
        }
    }

    func testParticlesPauseInAnInactiveWindowAndGoOnWhereTheyStood() throws {
        let active = (0..<24).map { !(8..<16).contains($0) }
        for frames in [active, Array(active.prefix(14))] {
            try compare("Particles(birthRate: 30, lifetime: 1, velocity: 40, emissionRange: 180).frame(width: 160, height: 140)", frames)
        }
    }

    func testParticlesMoveInAPictureThoughNoWindowIsActive() throws {
        try compare("Particles(birthRate: 30, lifetime: 1, velocity: 40, emissionRange: 180).frame(width: 160, height: 140)", Array(repeating: false, count: 24), isPicture: true)
    }

    func testParticlesStopMoveAndGoOnWithTheStateOfTheirPage() throws {
        let source = "Particles(playing: on, birthRate: 30, lifetime: 1, velocity: 40, emissionRange: 180, x: x).frame(width: 160, height: 140).id(\"dots\")"
        try compare(source, steps: [4: { $0.show(["on": .bool(false)]) }, 12: { $0.show(["on": .bool(true)]) }])
        try compare(source, steps: [6: { $0.show(["x": .double(0.8)]) }])
    }

    func testAPageWhoseParticlesRustCannotDrawIsDrawnBySwift() throws {
        for (particles, after) in [("renderMode: \"additive\"", ""), ("engine: \"spritekit\"", ""), ("image: \"star\", spin: 90", ""), ("renderMode: \"additive\"", ".mask(\"shimmer\")")] {
            let source = "Particles(birthRate: 30, velocity: 40, \(particles)).frame(width: 160, height: 140)\(after)"
            for engine in [Engine.page, .pageWithState] {
                _ = try film(source, by: engine, [true, true, true], drawnByRust: false)
            }
            var engines: [Bool] = []
            _ = try play("state on = false\nZStack { if on { \(source) } }.fillWidth().fillHeight()", inRust: true, [{ _ in }, { $0.show(["on": .bool(true)]) }, { _ in }], staysInRust: false) { engines.append($0.drawsRustPage) }
            XCTAssertEqual(engines, [true, true, false, false], source)
        }
    }
}
#endif

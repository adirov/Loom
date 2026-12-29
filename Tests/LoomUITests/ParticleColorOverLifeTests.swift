import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ParticleColorOverLifeTests: XCTestCase {
    private func emitter(_ particles: String, state: String = "", height: Int = 100) throws -> (LoomLayerHost, CAEmitterLayer) {
        let doc = try Document(data: LoomCompiler.compile("""
        \(state)
        ZStack {
            Particles(\(particles)).frame(width: 100, height: \(height)).id("fx")
        }
        """).encoded())
        let host = LoomLayerHost(document: doc, size: CGSize(width: 100, height: CGFloat(height)), trust: .user)
        let layer = try XCTUnwrap(host.element(id: "fx")?.renderObject as? LoomLayer)
        return (host, try XCTUnwrap(layer.surface?.emitter))
    }

    private func channel(_ emitter: CAEmitterLayer, _ keyPath: String) -> (values: [Double], locations: [Double])? {
        guard let behaviors = emitter.value(forKey: LoomParticleColors.behaviorsKey) as? [NSObject],
              let b = behaviors.first(where: { $0.value(forKey: "keyPath") as? String == keyPath }) else { return nil }
        return ((b.value(forKey: "values") as? [Double]) ?? [], (b.value(forKey: "locations") as? [Double]) ?? [])
    }

    func testKeyframedColorsFadeEachParticleOverItsLife() throws {
        let (_, fx) = try emitter("birthRate: 4, lifetime: 2, colors: [\"#FFFFFF00\", \"#FFFFFF94\", \"#FFFFFF00\"], times: [0, 0.3, 1]")
        let alpha = try XCTUnwrap(channel(fx, "color.alpha"))
        XCTAssertEqual(alpha.locations, [0, 0.3, 1])
        XCTAssertEqual(alpha.values.count, 3)
        XCTAssertEqual(alpha.values[0], 0)
        XCTAssertEqual(alpha.values[1], 0x94 / 255.0, accuracy: 0.002)
        XCTAssertEqual(alpha.values[2], 0)
        for keyPath in ["color.red", "color.green", "color.blue"] {
            let rgb = try XCTUnwrap(channel(fx, keyPath))
            XCTAssertEqual(rgb.values.map { ($0 * 100).rounded() / 100 }, [1, 1, 1], "\(keyPath): a clear keyframe keeps its neighbour's colour")
            XCTAssertEqual(rgb.locations, [0, 0.3, 1])
        }
        for cell in fx.emitterCells ?? [] {
            XCTAssertEqual(cell.color?.alpha, 1, "the keyframes multiply the cell's colour")
            XCTAssertEqual(cell.alphaSpeed, 0)
            XCTAssertEqual(cell.alphaRange, 0)
            XCTAssertEqual(cell.redRange, 0)
        }
    }

    func testThemeChangesRecolorTokenColorsInCellsAndKeyframes() throws {
        let (cellHost, cellEmitter) = try emitter("birthRate: 4, lifetime: 2, cells: [[\"color\": \"accent\"]]")
        let (keyframeHost, keyframeEmitter) = try emitter("birthRate: 4, lifetime: 2, colors: [\"accent\"]")
        func blue() throws -> Double { try XCTUnwrap(channel(keyframeEmitter, "color.blue")?.values.first) }
        XCTAssertEqual(cellEmitter.emitterCells?.first?.color, LoomTheme.light.colors["accent"])
        XCTAssertEqual(try blue(), 0xcc / 255.0, accuracy: 0.002)
        cellHost.theme = .dark
        keyframeHost.theme = .dark
        XCTAssertEqual(cellEmitter.emitterCells?.first?.color, LoomTheme.dark.colors["accent"])
        XCTAssertEqual(try blue(), 0xf7 / 255.0, accuracy: 0.002)
    }

    func testColorsWithoutTimesAreEvenlySpacedAndRemovedWithTheOption() throws {
        let (host, fx) = try emitter("birthRate: 4, lifetime: 2, colors: fading ? [\"#FF0000\", \"#0000FF\", \"#00FF00\"] : []", state: "state fading = true")
        let blue = try XCTUnwrap(channel(fx, "color.blue"))
        XCTAssertEqual(blue.locations, [0, 0.5, 1])
        XCTAssertEqual(blue.values.map { ($0 * 100).rounded() / 100 }, [0, 1, 0])
        host.set("fading", .bool(false))
        host.updateNow()
        XCTAssertNil(fx.value(forKey: LoomParticleColors.behaviorsKey))
    }

    func testMovingTheEmitterKeepsItsCellsSoLiveParticlesStayWhereTheyWereBorn() throws {
        let (host, fx) = try emitter("birthRate: 4, lifetime: 2, x: at, y: 0.8, width: 0, height: 0.25, shape: \"rectangle\"", state: "state at = 0.9", height: 20)
        let cells = try XCTUnwrap(fx.emitterCells)
        let began = fx.beginTime
        XCTAssertEqual(fx.emitterPosition, CGPoint(x: 90, y: 16))
        XCTAssertEqual(fx.emitterSize, CGSize(width: 0, height: 5))
        host.set("at", .double(0.4))
        host.updateNow()
        XCTAssertEqual(fx.emitterPosition, CGPoint(x: 40, y: 16))
        XCTAssertTrue(fx.emitterCells?.first === cells.first)
        XCTAssertEqual(fx.beginTime, began)
        XCTAssertEqual(fx.birthRate, 1)
    }

    func testPlayingTogglesOnlyTheBirthRateAndKeepsTheCells() throws {
        let (host, fx) = try emitter("birthRate: 4, lifetime: 2, playing: on", state: "state on = true")
        let cells = try XCTUnwrap(fx.emitterCells)
        let began = fx.beginTime
        XCTAssertEqual(fx.birthRate, 1)
        host.set("on", .bool(false))
        host.updateNow()
        XCTAssertEqual(fx.birthRate, 0)
        XCTAssertTrue(fx.emitterCells?.first === cells.first)
        XCTAssertEqual(fx.beginTime, began)
        host.set("on", .bool(true))
        host.updateNow()
        XCTAssertEqual(fx.birthRate, 1)
        XCTAssertTrue(fx.emitterCells?.first === cells.first)
        XCTAssertEqual(fx.beginTime, began)
    }

    func testAPausedOneShotEmitterBurstsWhenItPlays() throws {
        let (host, fx) = try emitter("birthRate: 4, lifetime: 2, duration: 0.5, playing: on", state: "state on = false")
        XCTAssertNil(fx.animation(forKey: LoomPipelineHost.burstKey))
        XCTAssertEqual(fx.birthRate, 0)
        host.set("on", .bool(true))
        host.updateNow()
        XCTAssertNotNil(fx.animation(forKey: LoomPipelineHost.burstKey))
        host.set("on", .bool(false))
        host.updateNow()
        XCTAssertNil(fx.animation(forKey: LoomPipelineHost.burstKey))
        XCTAssertEqual(fx.birthRate, 0)
    }

    func testParticlesThatStartClearShowTheirColour() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 16, height: 16, bitsPerComponent: 8, bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(.white)
        context.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
        let cell = CAEmitterCell(), emitter = CAEmitterLayer(), root = CALayer()
        (cell.contents, cell.birthRate, cell.lifetime) = (context.makeImage(), 20, 1.5)
        root.frame = CGRect(x: 0, y: 0, width: 32, height: 32)
        emitter.frame = root.bounds
        emitter.emitterPosition = CGPoint(x: 16, y: 16)
        emitter.beginTime = CACurrentMediaTime() - 5
        root.addSublayer(emitter)
        let frames = [0.0, 1, 1, 0].enumerated().map { LoomParticleColorKeyframe(time: Double($0.offset) / 3, red: 1, green: 0.5, blue: 0, alpha: $0.element) }
        LoomParticleColors.start(frames, on: [cell])
        XCTAssertTrue(LoomParticleColors.apply(frames, to: emitter))
        emitter.emitterCells = [cell]
        let shown = try XCTUnwrap(coreAnimationImage(of: root).colorAt(x: 16, y: 16))
        XCTAssertGreaterThan(shown.redComponent, 0.9)
        XCTAssertEqual(shown.greenComponent, 0.5, accuracy: 0.1)
        XCTAssertLessThan(shown.blueComponent, 0.1)
    }

    func testTheFallbackFadesFromTheMostOpaqueKeyframe() {
        let cell = CAEmitterCell()
        cell.lifetime = 2
        let frames = [LoomParticleColorKeyframe(time: 0, red: 1, green: 1, blue: 1, alpha: 0), LoomParticleColorKeyframe(time: 0.5, red: 1, green: 1, blue: 1, alpha: 0.58),
                      LoomParticleColorKeyframe(time: 1, red: 1, green: 1, blue: 1, alpha: 0)]
        LoomParticleColors.approximate(frames, on: [cell])
        XCTAssertEqual(Double(cell.color?.alpha ?? 0), 0.58, accuracy: 0.0001)
        XCTAssertEqual(cell.alphaSpeed, -0.58, accuracy: 0.0001)
    }

    func testTheFallbackRampsLinearlyFromTheFirstToTheLastColour() {
        let cell = CAEmitterCell()
        cell.lifetime = 2
        let frames = [LoomParticleColorKeyframe(time: 0, red: 1, green: 1, blue: 1, alpha: 1), LoomParticleColorKeyframe(time: 1, red: 0, green: 1, blue: 1, alpha: 0)]
        LoomParticleColors.approximate(frames, on: [cell])
        XCTAssertEqual(cell.alphaSpeed, -0.5, accuracy: 0.0001)
        XCTAssertEqual(cell.redSpeed, -0.5, accuracy: 0.0001)
        XCTAssertEqual(cell.greenSpeed, 0)
        XCTAssertEqual(cell.color?.alpha, 1)
    }
}

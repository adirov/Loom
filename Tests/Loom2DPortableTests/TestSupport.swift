import Foundation
import LoomCompiler
import LoomCore
import LoomCoreAnimation
import LoomUI
import XCTest
@testable import Loom2D

class PhysicsHost: LoomRuntimeDelegate, LoomPhysicsHost {
    private final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 10 * CGFloat(element.style.text.count), height: 16) }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    let session: LoomLayoutSession
    let trust: LoomTrust
    let effectBudget: LoomEffectBudget?
    var usesPortableEffects: Bool { false }
    var hasPhysicsWindow: Bool { false }
    var physicsTheme: LoomTheme { .light }
    var isPhysicsFocused = true
    var events: [String] = []
    var pictureChanges = 0
    var now = 0.0
    let frames = LoomFrameClockRegistry()
    private(set) lazy var physicsSimulation: LoomPhysicsSimulation? = LoomPhysicsSimulation(host: self, document: runtime.document, pointerTime: { [unowned self] in now })
    var runtime: LoomRustSession { session.runtime }
    var physics: LoomPhysicsSimulation { physicsSimulation! }

    init(_ source: String, trust: LoomTrust = .app, budget: LoomEffectBudget? = nil) throws {
        Loom2D.registerFunctions()
        self.trust = trust
        effectBudget = budget
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: Measurer(), libraries: .standard, trust: trust)
        runtime.delegate = self
        physics.uptimeNanoseconds = { 0 }
        runtime.activateSources()
        update()
    }

    func update() {
        _ = session.layout(in: CGSize(width: 400, height: 600))
        physics.sync()
    }

    func tick(_ seconds: Double) { physics.worlds.forEach { $0.tick(seconds) } }

    func run(_ seconds: Double, fps: Double = 60) {
        for _ in 0..<Int((seconds * fps).rounded()) {
            now += 1 / fps
            tick(1 / fps)
            update()
        }
    }

    func set(_ name: String, _ value: Value) {
        runtime.set(name, value)
        update()
    }

    func element(withId id: String) -> Element? { runtime.root.style.id == id ? runtime.root : runtime.root.descendant(id: id) }

    func place(_ id: String) throws -> CGPoint {
        guard case let .record(r) = physics.query("p2d.body", [.string(id)]) else { throw XCTSkip("no body \(id)") }
        return CGPoint(x: r["x"]?.asDouble ?? .nan, y: r["y"]?.asDouble ?? .nan)
    }

    func handlePhysics(_ name: String, _ arguments: [Value]) {
        events.append(([name] + arguments.map { $0.asString ?? "\($0.asDouble ?? .nan)" }).joined(separator: " "))
        _ = runtime.handle(name, arguments)
    }

    func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters? { nil }
    func physicsPoint(_ point: CGPoint, in container: Element) -> CGPoint? { CGPoint(x: point.x - container.frame.minX, y: point.y - container.frame.minY) }
    func interactiveElement(at point: CGPoint) -> Element? { nil }
    func updateNow() { update() }
    func physicsPictureChanged() { pictureChanges += 1 }
    func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void {
        let id = frames.add(maxFps: maxFps, fast: false, initialTimestamp: now, tick: tick)
        return { [frames] in frames.remove(id) }
    }
    func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {}
    func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) {}
}

func sequence(_ values: [Float]) -> () -> Float {
    var index = 0
    return {
        let value = values[index % values.count]
        index += 1
        return value
    }
}

func seeded(_ seed: UInt32) -> () -> Float {
    var state = seed
    return {
        state = state &* 1664525 &+ 1013904223
        return Float(state >> 8) / Float(1 << 24)
    }
}

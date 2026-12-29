import CLoomBridge
import Foundation
import LoomCore
import LoomUI

public protocol LoomPhysicsHost: LoomFrameDriver {
    var runtime: LoomRustSession { get }
    var trust: LoomTrust { get }
    var effectBudget: LoomEffectBudget? { get }
    var physicsSimulation: LoomPhysicsSimulation? { get }
    var pixelsPerPoint: CGFloat { get }
    var physicsTheme: LoomTheme { get }
    var usesPortableEffects: Bool { get }
    var isPhysicsFocused: Bool { get }
    var hasPhysicsWindow: Bool { get }
    func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters?
    func physicsPoint(_ point: CGPoint, in container: Element) -> CGPoint?
    func shownPoint(_ point: CGPoint, of container: Element) -> CGPoint
    func interactiveElement(at point: CGPoint) -> Element?
    func element(withId id: String) -> Element?
    func handlePhysics(_ name: String, _ arguments: [Value])
    func physicsPictureChanged()
    func updateNow()
}

extension LoomPhysicsHost {
    public func shownPoint(_ point: CGPoint, of container: Element) -> CGPoint {
        let origin = LoomFocusTraversal.absoluteFrame(container).origin
        return CGPoint(x: origin.x + point.x, y: origin.y + point.y)
    }

    public var pixelsPerPoint: CGFloat { 2 }
    public var physicsTheme: LoomTheme { .light }
    public var usesPortableEffects: Bool { false }
    public var isPhysicsFocused: Bool { true }
    public var hasPhysicsWindow: Bool { false }
    public func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters? { nil }
    public func physicsPictureChanged() {}
}

public enum Loom2D {
    public static let maxBodies: [LoomTrust: Int] = [.untrusted: 200, .user: 1000, .app: 4000]
    public static let maxTicksPerSecond: [LoomTrust: Double] = [.untrusted: 15, .user: 30, .app: 60]
    public static let minReadBackMs: [LoomTrust: Double] = [.untrusted: 100, .user: 16, .app: 0]
    public static let maxJointsPerWorld: [LoomTrust: Int] = [.untrusted: 100, .user: 1000, .app: 4000]
    public static let maxParticles = Dictionary(uniqueKeysWithValues: LoomTrust.allCases.map { ($0, loom_confetti_limit($0.rawValue)) })
    private static var registered = false

    public static func particleLimit(trust: LoomTrust, budget: LoomEffectBudget?) -> Int {
        min(loom_confetti_limit(trust.rawValue), budget?.particles ?? .max)
    }

    public static func registerFunctions() {
        guard !registered else { return }
        registered = true
        for f in LoomStandardLibrary.p2d.functions {
            let name = f.name
            switch f.kind {
            case .action:
                LoomStandardLibrary.pluginActions[name] = { args, call in
                    (call.renderer as? LoomPhysicsHost)?.physicsSimulation?.perform(name, args)
                }
            case .pure:
                LoomStandardLibrary.scopedPluginQueries[name] = { args, origin in
                    (origin as? LoomPhysicsHost)?.physicsSimulation?.query(name, args) ?? .null
                }
            case .source:
                LoomStandardLibrary.pluginSources[name] = { args, call, emit in
                    (call.renderer as? LoomPhysicsHost)?.physicsSimulation?.watch(name, args, emit) ?? {}
                }
            case .async:
                break
            }
        }
    }
}

public struct LoomPhysicsStats {
    public var bodies = 0, awake = 0, frames = 0, steps = 0
    public var lastFrameMs: Double = 0, maxFrameMs: Double = 0, totalFrameMs: Double = 0
    public var running = false, paused = false
    public var particles = 0, metalParticles = false
    public var joints = 0, ticks = 0, readBacks = 0
    public var drawableWaitMs: Double = 0
    public var runs = 0, refusedRuns = 0, runSeconds: Double = 0
    public var frozen = false, continuous = false, pause = ""
    public var cpuMillisecondsLastSecond: Double = 0
    public var movingBodies = 0, refusedBodies = 0, worlds = 1
}

import Foundation
import LoomCore

public struct LoomPointerState: Equatable, Sendable {
    public var x: Double
    public var y: Double
    public var hover: Double
    public var roll: Double
    public var pitch: Double
    public var yaw: Double

    public init(x: Double = 0, y: Double = 0, hover: Double = 0, roll: Double = 0, pitch: Double = 0, yaw: Double = 0) {
        self.x = x
        self.y = y
        self.hover = hover
        self.roll = roll
        self.pitch = pitch
        self.yaw = yaw
    }

    public init(_ state: LoomPointerTransformState, spec: LoomPointerTransformSpec) {
        let pose = state.pose
        self = .weighted(x: pose.x, y: pose.y, hover: pose.z, roll: state.roll, pitch: state.pitchAngle(spec: spec), yaw: state.yawAngle(spec: spec))
    }

    static func weighted(x: Double, y: Double, hover: Double, roll: Double, pitch: Double, yaw: Double) -> LoomPointerState {
        LoomPointerState(x: x * hover, y: y * hover, hover: hover, roll: roll, pitch: pitch, yaw: yaw)
    }
}

extension LoomView {
    public func observePointer(_ handler: @escaping () -> Void) -> () -> Void {
        let key = nextPointerObserver
        nextPointerObserver += 1
        pointerObservers[key] = handler
        return { [weak self] in
            self?.pointerObservers[key] = nil
        }
    }

    func callPointerObservers() {
        for handler in Array(pointerObservers.values) { handler() }
    }
}

enum LoomPointerHostPlan {
    static let untrustedMaxFPS: Double = 30

    static func shouldClearBackground(hadColors: Bool, hasColors: Bool) -> Bool {
        hadColors && !hasColors
    }

    static func shouldUnbindDriver(isEmpty: Bool) -> Bool {
        isEmpty
    }
}

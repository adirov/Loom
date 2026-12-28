import Foundation
import LoomGeometry

public struct LoomDampedSpring: Equatable, Sendable {
    public var dampingRatio: Double
    public var response: Double

    public init(_ dampingRatio: Double, _ response: Double) {
        (self.dampingRatio, self.response) = (dampingRatio, response)
    }

    public func timeScaled(_ factor: Double) -> LoomDampedSpring { LoomDampedSpring(dampingRatio, response * factor) }

    public func advance(_ value: inout Double, velocity: inout Double, toward target: Double, by time: Double) {
        guard time > 0 else { return }
        guard response > 0 else {
            (value, velocity) = (target, 0)
            return
        }
        let omega = 2 * Double.pi / response, damping = min(max(dampingRatio, 0), 1)
        let offset = value - target, decay = exp(-damping * omega * time)
        if damping < 0.9999 {
            let damped = omega * (1 - damping * damping).squareRoot()
            let a = offset, b = (velocity + damping * omega * offset) / damped
            let c = cos(damped * time), s = sin(damped * time)
            value = target + decay * (a * c + b * s)
            velocity = decay * ((b * damped - damping * omega * a) * c - (a * damped + damping * omega * b) * s)
        } else {
            let a = offset, b = velocity + omega * offset
            value = target + decay * (a + b * time)
            velocity = decay * (b - omega * (a + b * time))
        }
    }

    public func unitStep(at time: Double) -> Double {
        var value = 0.0, velocity = 0.0
        advance(&value, velocity: &velocity, toward: 1, by: time)
        return value
    }
}

public struct LoomDampedValue: Equatable, Sendable {
    private struct Change: Equatable, Sendable {
        let time: Double
        let target: Double
        let spring: LoomDampedSpring
    }

    public private(set) var value: Double
    public private(set) var velocity = 0.0
    public private(set) var target: Double
    public private(set) var spring = LoomDampedSpring(1, 0.3)
    private var changes: [Change] = []
    private var time = 0.0

    public init(_ value: Double) {
        (self.value, target) = (value, value)
    }

    public var isAtRest: Bool { changes.isEmpty && abs(value - target) < 1e-3 && abs(velocity) < 1e-2 }

    public mutating func cancelChanges() {
        changes = []
    }

    public mutating func place(at value: Double) {
        (self.value, target, velocity, changes) = (value, value, 0, [])
    }

    public mutating func carry(_ value: Double, velocity: Double, with spring: LoomDampedSpring) {
        (self.value, self.velocity, target, self.spring, changes) = (value, velocity, 0, spring, [])
    }

    public mutating func move(to target: Double, with spring: LoomDampedSpring, after delay: Double = 0) {
        if delay <= 0 {
            (self.target, self.spring) = (target, spring)
        } else {
            changes.append(Change(time: time + delay, target: target, spring: spring))
            changes.sort { $0.time < $1.time }
        }
    }

    public mutating func advance(by delta: Double) {
        let end = time + max(0, delta)
        while let next = changes.first, next.time <= end {
            spring.advance(&value, velocity: &velocity, toward: target, by: next.time - time)
            (time, target, spring) = (next.time, next.target, next.spring)
            changes.removeFirst()
        }
        spring.advance(&value, velocity: &velocity, toward: target, by: end - time)
        time = end
    }
}

public struct LoomMorphKick: Equatable, Sendable {
    public var delay: Double
    public var amplitude: Double
    public var duration: Double
    public var kick: LoomDampedSpring
    public var settle: LoomDampedSpring

    public init(delay: Double, amplitude: Double, duration: Double, kick: LoomDampedSpring, settle: LoomDampedSpring) {
        (self.delay, self.amplitude, self.duration, self.kick, self.settle) = (delay, amplitude, duration, kick, settle)
    }

    public func offset(at time: Double, speed: Double) -> Double {
        let since = time - delay * speed
        return amplitude * (kick.timeScaled(speed).unitStep(at: since) - settle.timeScaled(speed).unitStep(at: since - duration * speed))
    }
}

public struct LoomMorphSettings: Equatable, Sendable {
    public var speed = 0.7
    public var mainEjectSpring = LoomDampedSpring(0.75, 0.50)
    public var mainAbsorbSpring = LoomDampedSpring(0.80, 0.70)

    public var startingShapeRatio = 0.5
    public var growingIntermediateShapeRatio = 0.25

    public var cornerRadiusDelay = 0.125
    public var cornerRadiusSpring = LoomDampedSpring(0.746, 0.497)
    public var cornerRadiusReach = 1.642
    public var cornerRadiusReopenDelay = 0.147
    public var cornerRadiusRestartSpring = LoomDampedSpring(1, 0.286)

    public var gaussianRadius = 20.0
    public var smoothOnSpring = LoomDampedSpring(1, 0.1)
    public var smoothOffSpring = LoomDampedSpring(1, 0.6)
    public var smoothOffDelayEject = 0.30
    public var smoothOffDelayAbsorb = 0.10

    public var contentBlurRadius = 4.0
    public var contentFadeSpring = LoomDampedSpring(1, 0.286)
    public var dismissFadeSpring = LoomDampedSpring(0.85, 0.35)

    public var blurOutMinScale = 1.2
    public var blurOutMaxScale = 1.65
    public var blurOutScaleFromHeight = 215.0
    public var blurOutScaleHeightSpan = 305.0
    public var lensBlurRadius = 4.0
    public var blurOutSpring = LoomDampedSpring(1, 0.30)
    public var blurInSpring = LoomDampedSpring(1, 0.357)
    public var blurInDelayEject = 0.139
    public var blurInDelayAbsorb = 0.115

    public var lensDisplacement = 75.0
    public var lensDisplacementSide = 255.0
    public var lensOnSpringEject = LoomDampedSpring(1, 0.386)
    public var lensOnSpringAbsorb = LoomDampedSpring(1, 0.629)
    public var lensOnDelayEject = 0.009
    public var lensOffSpringEject = LoomDampedSpring(1, 0.6)
    public var lensOffSpringAbsorb = LoomDampedSpring(1, 0.4)
    public var lensOffDelayEject = 0.128
    public var lensOffDelayAbsorb = 0.102

    public var kickEjectee = LoomMorphKick(delay: 0.0134, amplitude: 54.1, duration: 0.108, kick: LoomDampedSpring(0.577, 0.361), settle: LoomDampedSpring(0.745, 0.518))
    public var kickAbsorbee = LoomMorphKick(delay: 0.0046, amplitude: 224.4, duration: 0.0144, kick: LoomDampedSpring(0.867, 0.30), settle: LoomDampedSpring(1, 0.357))
    public var kickSource = LoomMorphKick(delay: 0.022, amplitude: 36.8, duration: 0.15, kick: LoomDampedSpring(0.629, 0.883), settle: LoomDampedSpring(0.654, 0.738))
    public var kickCarrySpring = LoomDampedSpring(1, 0.17)
    public var sourceKickCarrySpring = LoomDampedSpring(1, 0.30)
    public var kickFullHeight = 200.0
    public var kickMinimumHeight = 60.0

    public init() {}

    public func kickShare(height: Double) -> Double {
        min(1, max(0.5, (height - kickMinimumHeight) / (kickFullHeight - kickMinimumHeight)))
    }
}

public struct LoomMorphShape: Equatable, Sendable {
    public var center: CGPoint
    public var size: CGSize
    public var radius: Double
    public var scale: Double

    public var rect: CGRect {
        CGRect(x: center.x - size.width / 2, y: center.y - size.height / 2, width: size.width, height: size.height)
    }
}

public struct LoomMorphFrame: Equatable, Sendable {
    public var progress: Double
    public var shape: LoomMorphShape
    public var source: LoomMorphShape
    public var kick: Double
    public var sourceKick: Double
    public var outlineBlur: Double
    public var lensScale: Double
    public var lensBlur: Double
    public var lensDepth: Double
    public var presence: Double
    public var retention = 1.0
    public var elevation = 1.0

    public var shapeContentOpacity: Double { min(1, max(0, progress)) }
    public var sourceContentOpacity: Double { min(1, max(0, 1 - progress)) }
    public var overlayOpacity: Double { min(1, max(0, presence)) * min(1, max(0, retention)) }
    public var inPlaceOpacity: Double { min(1, max(0, 1 - presence)) }

    public func contentCenter(in shape: LoomMorphShape, height: Double) -> CGPoint {
        CGPoint(x: shape.center.x, y: shape.center.y + (height * shape.scale - Double(shape.size.height)) / 2 * lensScale)
    }
}

public struct LoomMorph: Sendable {
    private struct Impulse: Sendable {
        let start: Double
        let kick: LoomMorphKick
        let weight: Double
        let onSource: Bool
    }

    public var settings: LoomMorphSettings
    public var source: CGRect
    public var destination: CGRect
    public var destinationRadius: Double
    public private(set) var isPresented: Bool
    public private(set) var time = 0.0

    private var progress: LoomDampedValue
    private var rounding: LoomDampedValue
    private var neck = LoomDampedValue(0)
    private var defocus = LoomDampedValue(0)
    private var lens = LoomDampedValue(0)
    private var presence: LoomDampedValue
    private var retention: LoomDampedValue
    private var carried = LoomDampedValue(0)
    private var sourceCarried = LoomDampedValue(0)
    private var zoom = LoomDampedValue(0)
    private var impulses: [Impulse] = []

    public init(source: CGRect, destination: CGRect, destinationRadius: Double, settings: LoomMorphSettings = LoomMorphSettings(), presented: Bool = false) {
        (self.source, self.destination, self.destinationRadius, self.settings, isPresented) = (source, destination, destinationRadius, settings, presented)
        progress = LoomDampedValue(presented ? 1 : 0)
        presence = LoomDampedValue(presented ? 1 : 0)
        retention = LoomDampedValue(presented ? 1 : 0)
        let start = destinationRadius + (Double(destination.width) / 2 - destinationRadius) * settings.cornerRadiusReach
        rounding = LoomDampedValue(presented ? destinationRadius : start)
    }

    public var isAtRest: Bool {
        progress.isAtRest && presence.isAtRest && (!isPresented || retention.isAtRest) && neck.isAtRest && defocus.isAtRest && zoom.isAtRest && lens.isAtRest && (!isPresented || rounding.isAtRest)
            && carried.isAtRest && sourceCarried.isAtRest
            && impulses.allSatisfy { time - $0.start > 1.5 }
    }

    public mutating func setPresented(_ presented: Bool) {
        guard presented != isPresented else { return }
        let reopening = !progress.isAtRest
        let shapeKick = (value: kick(onSource: false), velocity: kickVelocity(onSource: false))
        let buttonKick = (value: kick(onSource: true), velocity: kickVelocity(onSource: true))
        isPresented = presented
        let speed = settings.speed
        progress.cancelChanges()
        progress.move(to: presented ? 1 : 0, with: (presented ? settings.mainEjectSpring : settings.mainAbsorbSpring).timeScaled(speed))
        presence.move(to: presented ? 1 : 0, with: settings.contentFadeSpring.timeScaled(speed))
        if !presented {
            retention.move(to: 0, with: settings.dismissFadeSpring)
        } else if progress.value < 0.01 {
            retention.place(at: 1)
        } else {
            retention.move(to: 1, with: settings.contentFadeSpring.timeScaled(speed))
        }

        if presented {
            let full = destinationRadius + (Double(destination.width) / 2 - destinationRadius) * settings.cornerRadiusReach
            rounding.cancelChanges()
            if reopening {
                rounding.move(to: full, with: settings.cornerRadiusRestartSpring.timeScaled(speed))
            } else {
                rounding.place(at: full)
            }
            rounding.move(to: destinationRadius, with: settings.cornerRadiusSpring.timeScaled(speed),
                          after: (reopening ? settings.cornerRadiusReopenDelay : settings.cornerRadiusDelay) * speed)
        } else {
            rounding.cancelChanges()
            rounding.move(to: Double(destination.width) / 2, with: settings.mainAbsorbSpring.timeScaled(speed))
        }

        neck.cancelChanges()
        neck.move(to: settings.gaussianRadius, with: settings.smoothOnSpring.timeScaled(speed))
        neck.move(to: 0, with: settings.smoothOffSpring.timeScaled(speed),
                  after: (presented ? settings.smoothOffDelayEject : settings.smoothOffDelayAbsorb) * speed)

        let target = presented ? destination : source
        let heightShare = min(1, max(0, (Double(target.height) - settings.blurOutScaleFromHeight) / settings.blurOutScaleHeightSpan))
        let lensScale = settings.blurOutMaxScale + (settings.blurOutMinScale - settings.blurOutMaxScale) * heightShare
        let lensDepth = settings.lensDisplacement * min(1, Double(min(target.width, target.height)) / settings.lensDisplacementSide)

        defocus.cancelChanges()
        defocus.move(to: 1, with: settings.blurOutSpring.timeScaled(speed))
        defocus.move(to: 0, with: settings.blurInSpring.timeScaled(speed),
                     after: (presented ? settings.blurInDelayEject : settings.blurInDelayAbsorb) * speed)

        zoom.cancelChanges()
        zoom.move(to: lensScale - 1, with: settings.blurOutSpring.timeScaled(speed))
        zoom.move(to: 0, with: settings.blurInSpring.timeScaled(speed),
                  after: (presented ? settings.blurInDelayEject : settings.blurInDelayAbsorb) * speed)

        lens.cancelChanges()
        lens.move(to: lensDepth, with: (presented ? settings.lensOnSpringEject : settings.lensOnSpringAbsorb).timeScaled(speed),
                  after: presented ? settings.lensOnDelayEject * speed : 0)
        lens.move(to: 0, with: (presented ? settings.lensOffSpringEject : settings.lensOffSpringAbsorb).timeScaled(speed),
                  after: (presented ? settings.lensOffDelayEject : settings.lensOffDelayAbsorb) * speed)

        impulses = presented ? impulses.filter { !$0.onSource } : []
        if !presented { carried.carry(shapeKick.value, velocity: shapeKick.velocity, with: settings.kickCarrySpring.timeScaled(speed)) }
        sourceCarried.carry(buttonKick.value, velocity: buttonKick.velocity, with: settings.sourceKickCarrySpring.timeScaled(speed))
        let down: Double = destination.midY >= source.midY ? 1 : -1
        let weight = down * settings.kickShare(height: Double(destination.height))
        if presented {
            impulses.append(Impulse(start: time, kick: settings.kickEjectee, weight: weight, onSource: false))
        } else {
            impulses.append(Impulse(start: time, kick: settings.kickAbsorbee, weight: weight, onSource: false))
            impulses.append(Impulse(start: time, kick: settings.kickSource,
                                    weight: -down * settings.kickShare(height: Double(source.height)) / 0.5, onSource: true))
        }
    }

    public mutating func advance(by delta: Double) {
        let delta = max(0, delta)
        time += delta
        progress.advance(by: delta)
        presence.advance(by: delta)
        retention.advance(by: delta)
        rounding.advance(by: delta)
        neck.advance(by: delta)
        defocus.advance(by: delta)
        lens.advance(by: delta)
        zoom.advance(by: delta)
        carried.advance(by: delta)
        sourceCarried.advance(by: delta)
    }

    private var layoutSize: CGSize {
        let width = Double(destination.width)
        return CGSize(width: width, height: width + (Double(destination.height) - width) * progress.value)
    }

    private var layoutRadius: Double {
        let size = layoutSize
        let half = Double(min(size.width, size.height)) / 2
        return min(half, max(0, rounding.value))
    }

    private func kick(onSource: Bool) -> Double {
        impulses.reduce((onSource ? sourceCarried : carried).value) { sum, impulse in
            impulse.onSource == onSource ? sum + impulse.weight * impulse.kick.offset(at: time - impulse.start, speed: settings.speed) : sum
        }
    }

    private func kickVelocity(onSource: Bool) -> Double {
        let step = 1e-4
        return impulses.reduce((onSource ? sourceCarried : carried).velocity) { sum, impulse in
            guard impulse.onSource == onSource else { return sum }
            let since = time - impulse.start
            let change = impulse.kick.offset(at: since + step, speed: settings.speed) - impulse.kick.offset(at: since - step, speed: settings.speed)
            return sum + impulse.weight * change / (2 * step)
        }
    }

    public var frame: LoomMorphFrame {
        let p = progress.value
        let from = CGPoint(x: source.midX, y: source.midY), to = CGPoint(x: destination.midX, y: destination.midY)
        func between(_ share: Double, offset: Double) -> CGPoint {
            CGPoint(x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share + offset)
        }
        let start = Double(source.height) * settings.startingShapeRatio / Double(destination.width)
        let scale = max(0, start + (1 - start) * p)
        let layout = layoutSize
        let shapeKick = kick(onSource: false), sourceKick = kick(onSource: true)
        let shape = LoomMorphShape(center: between(p, offset: shapeKick),
                                   size: CGSize(width: layout.width * scale, height: layout.height * scale),
                                   radius: layoutRadius * scale, scale: scale)
        let ratio = settings.growingIntermediateShapeRatio
        let small = max(0, 1 - (1 - ratio) * p)
        let droplet = LoomMorphShape(center: between(ratio * p, offset: sourceKick),
                                     size: CGSize(width: source.width * small, height: source.height * small),
                                     radius: Double(min(source.width, source.height)) * small / 2, scale: small)
        let blur = max(0, defocus.value)
        return LoomMorphFrame(progress: p, shape: shape, source: droplet, kick: shapeKick, sourceKick: sourceKick,
                              outlineBlur: max(0, neck.value),
                              lensScale: 1 + zoom.value,
                              lensBlur: settings.lensBlurRadius * blur,
                              lensDepth: max(0, lens.value), presence: presence.value, retention: retention.value,
                              elevation: isPresented ? 1 : min(1, max(0, retention.value)))
    }
}

import Foundation
import LoomGeometry

public struct LoomSurfaceMenuSettings: Sendable {
    public var pressDelay = 0.025
    public var holdDelay = 0.150
    public var triggerDelay = 0.040
    public var reducedTriggerDelay = 0.050
    public var pressGrowth = 16.0
    public var pressSpring = LoomDampedSpring(0.625, 0.265)
    public var releaseSpring = LoomDampedSpring(0.375, 0.40)
    public var glowInSpring = LoomDampedSpring(1, 0.10)
    public var glowOutSpring = LoomDampedSpring(1, 0.50)
    public var haloScale = 1.5
    public var haloReleaseScale = 6.0

    public var rowHeight = 42.0
    public var rowInset = CGSize(width: 10, height: 10)
    public var highlightRadius = 21.0
    public var highlightDelay = 0.180
    public var highlightFadeSpring = LoomDampedSpring(1, 0.30)
    public var highlightSlideSpring = LoomDampedSpring(1, 0.12)
    public var dragSlop = 10.0
    public var outsideTapLimit = 1.5

    public var stretchMargin = 20.0
    public var stretchRange = 6000.0
    public var stretchTravel = 148.0
    public var stretchLead = 0.67
    public var stretchVelocitySmoothing = 0.025
    public var stretchDragSpring = LoomDampedSpring(0.56, 0.53)
    public var stretchTrackSpring = LoomDampedSpring(0.45, 0.13)
    public var stretchReleaseSpring = LoomDampedSpring(0.50, 0.59)
    public var sourceStretchSlack = 20.0
    public var sourceStretchRange = 2000.0
    public var sourceStretchSpring = LoomDampedSpring(0.59, 0.28)
    public var sourceStretchReleaseSpring = LoomDampedSpring(0.49, 0.42)

    public var touchGlowSize = 160.0
    public var touchGlowLateSize = 320.0
    public var touchGlowOpacity = 0.5
    public var touchGlowLateOpacity = 0.25
    public var touchGlowLateDelay = 0.38
    public var touchGlowLateSpring = LoomDampedSpring(1, 0.50)

    public var captionOpeningFade = (from: 0.88, to: 0.94)
    public var captionClosingFade = (from: 0.78, to: 0.97)
    public var captionRate = 12.0

    public var reducedMenuInSpring = LoomDampedSpring(1, 0.50)
    public var reducedSourceOutSpring = LoomDampedSpring(1, 0.40)
    public var reducedMenuOutSpring = LoomDampedSpring(1, 0.40)
    public var reducedSourceInSpring = LoomDampedSpring(1, 0.50)

    public init() {}
}

public enum LoomSurfaceMenuEvent: Equatable, Sendable {
    case opened
    case dismissed
    case selected(Int)
}

public struct LoomSurfaceMenuFrame: Equatable, Sendable {
    public var morph: LoomMorphFrame
    public var stretch: CGSize
    public var highlight: CGRect
    public var highlightOpacity: Double
    public var touchGlowCenter: CGPoint
    public var touchGlowSize: Double
    public var touchGlowOpacity: Double
    public var pressGlow: Double
    public var haloScale: Double
    public var menuOpacity: Double
    public var sourceOpacity: Double
    public var menuContentOpacity: Double
    public var sourceContentOpacity: Double
    public var menuContentBlur: Double
    public var sourceContentBlur: Double
    public var captionOpacity: Double
    public var showsMenu: Bool
    public var showsSource: Bool
}

private struct LoomSurfaceGive: Sendable {
    private var dragX = LoomDampedValue(0)
    private var dragY = LoomDampedValue(0)
    private var bandX = LoomDampedValue(0)
    private var bandY = LoomDampedValue(0)

    var offset: CGPoint { CGPoint(x: dragX.value + bandX.value, y: dragY.value + bandY.value) }

    var isAtRest: Bool { [dragX, dragY, bandX, bandY].allSatisfy(\.isAtRest) }

    mutating func move(drag: CGPoint, band: CGPoint, dragSpring: LoomDampedSpring, bandSpring: LoomDampedSpring) {
        dragX.move(to: Double(drag.x), with: dragSpring)
        dragY.move(to: Double(drag.y), with: dragSpring)
        bandX.move(to: Double(band.x), with: bandSpring)
        bandY.move(to: Double(band.y), with: bandSpring)
    }

    mutating func release(with spring: LoomDampedSpring) {
        move(drag: .zero, band: .zero, dragSpring: spring, bandSpring: spring)
    }

    mutating func advance(by delta: Double) {
        dragX.advance(by: delta)
        dragY.advance(by: delta)
        bandX.advance(by: delta)
        bandY.advance(by: delta)
    }

    func scale(around base: Double, size: CGSize) -> CGSize {
        let x = abs(Double(offset.x) / Double(size.width)), y = abs(Double(offset.y) / Double(size.height))
        return CGSize(width: base + x - y, height: base + y - x)
    }
}

public struct LoomSurfaceMenu: Sendable {
    private enum Touch: Equatable, Sendable {
        case idle
        case source
        case tracking(fromSource: Bool, armed: Bool)
        case outside
    }

    private enum Deadline: CaseIterable, Sendable {
        case press
        case hold
        case start
        case highlight
        case lateGlow
        case outsideTap
    }

    private static let velocityStep = 1.0 / 240

    public var settings: LoomSurfaceMenuSettings
    public private(set) var morph: LoomMorph
    public private(set) var reducesMotion: Bool
    public private(set) var isPresented: Bool
    public private(set) var highlightedRow: Int?
    public private(set) var time = 0.0
    public let destination: CGRect
    public let rowCount: Int

    private var touch = Touch.idle
    private var finger = CGPoint.zero
    private var touchOrigin = CGPoint.zero
    private var dragOrigin = CGPoint.zero
    private var velocity = CGPoint.zero
    private var deadlines: [Deadline: Double] = [:]
    private var openedByHold = false
    private var events: [LoomSurfaceMenuEvent] = []

    private var press = LoomDampedValue(1)
    private var anchor: LoomDampedValue
    private var pressGlow = LoomDampedValue(0)
    private var halo: LoomDampedValue
    private var highlightTop = LoomDampedValue(0)
    private var highlightOpacity = LoomDampedValue(0)
    private var glowSize: LoomDampedValue
    private var glowOpacity = LoomDampedValue(0)
    private var menuGive = LoomSurfaceGive()
    private var sourceGive = LoomSurfaceGive()
    private var menuAlpha: LoomDampedValue
    private var sourceAlpha: LoomDampedValue
    private var caption: Double
    private var captionLimited = false

    public init(source: CGRect, destination: CGRect, destinationRadius: Double, rowCount: Int, reducesMotion: Bool = false,
                settings: LoomSurfaceMenuSettings = LoomSurfaceMenuSettings(), morphSettings: LoomMorphSettings = LoomMorphSettings(), presented: Bool = false) {
        morph = LoomMorph(source: source, destination: destination, destinationRadius: destinationRadius, settings: morphSettings, presented: presented)
        (self.destination, self.rowCount, self.reducesMotion, self.settings, isPresented) = (destination, rowCount, reducesMotion, settings, presented)
        anchor = LoomDampedValue(0)
        halo = LoomDampedValue(settings.haloScale)
        glowSize = LoomDampedValue(settings.touchGlowSize)
        menuAlpha = LoomDampedValue(presented ? 1 : 0)
        sourceAlpha = LoomDampedValue(presented ? 0 : 1)
        caption = presented ? 0 : 1
    }

    public var isTouching: Bool { touch != .idle }

    public var isAtRest: Bool {
        guard deadlines.isEmpty, velocity == .zero, menuGive.isAtRest, sourceGive.isAtRest, reducesMotion || morph.isAtRest else { return false }
        return [press, anchor, pressGlow, halo, highlightTop, highlightOpacity, glowSize, glowOpacity, menuAlpha, sourceAlpha].allSatisfy(\.isAtRest)
    }

    public var menuRect: CGRect {
        let shift = openedByHold && !reducesMotion ? settings.pressGrowth / 2 : 0
        return destination.offsetBy(dx: anchorDirection.x * shift, dy: anchorDirection.y * shift)
    }

    private var anchorDirection: CGPoint {
        CGPoint(x: morph.source.midX >= destination.midX ? 1 : -1, y: morph.source.midY >= destination.midY ? 1 : -1)
    }

    public mutating func takeEvents() -> [LoomSurfaceMenuEvent] {
        defer { events = [] }
        return events
    }

    public func row(at point: CGPoint) -> Int? {
        let rect = menuRect
        guard rowCount > 0, rect.contains(point) else { return nil }
        let index = Int(((Double(point.y - rect.minY) - Double(settings.rowInset.height)) / settings.rowHeight).rounded(.down))
        return min(rowCount - 1, max(0, index))
    }

    public mutating func setReducesMotion(_ reduces: Bool) {
        guard reduces != reducesMotion else { return }
        reducesMotion = reduces
        morph = LoomMorph(source: morph.source, destination: destination, destinationRadius: morph.destinationRadius, settings: morph.settings, presented: isPresented)
        menuAlpha.place(at: isPresented ? 1 : 0)
        sourceAlpha.place(at: isPresented ? 0 : 1)
        press.place(at: 1)
        anchor.place(at: 0)
        openedByHold = false
        deadlines[.start] = nil
        releaseStretch()
        (caption, captionLimited) = (captionTarget, false)
    }

    public mutating func open() {
        present(byHold: false)
    }

    public mutating func dismiss() {
        guard isPresented else { return }
        isPresented = false
        captionLimited = !morph.isAtRest
        events.append(.dismissed)
        deadlines[.hold] = nil
        deadlines[.highlight] = nil
        deadlines[.lateGlow] = nil
        deadlines[.outsideTap] = nil
        if touch != .idle { touch = .idle }
        setRow(nil)
        releaseStretch()
        glowOpacity.move(to: 0, with: settings.highlightFadeSpring)
        schedule(.start, after: startDelay)
    }

    public mutating func toggle() {
        if isPresented { dismiss() } else { open() }
    }

    public mutating func select(_ row: Int) {
        guard isPresented, row >= 0, row < rowCount else { return }
        events.append(.selected(row))
        highlightedRow = nil
        highlightOpacity.place(at: 0)
        dismiss()
    }

    public mutating func pointerDown(at point: CGPoint) {
        if touch != .idle { pointerCancelled() }
        (finger, touchOrigin, dragOrigin, velocity) = (point, point, point, .zero)
        if isPresented {
            if menuRect.contains(point) {
                touch = .tracking(fromSource: false, armed: true)
                schedule(.highlight, after: settings.highlightDelay)
                beginTouchGlow()
                followStretch()
            } else {
                touch = .outside
                schedule(.outsideTap, after: settings.outsideTapLimit)
            }
            return
        }
        guard sourceContains(point) else { return }
        touch = .source
        halo.place(at: settings.haloScale)
        schedule(.press, after: settings.pressDelay)
        schedule(.hold, after: settings.holdDelay)
    }

    public mutating func pointerMoved(to point: CGPoint) {
        let moved = CGPoint(x: point.x - finger.x, y: point.y - finger.y)
        finger = point
        switch touch {
        case .idle:
            return
        case .outside:
            if hypot(Double(point.x - touchOrigin.x), Double(point.y - touchOrigin.y)) > settings.dragSlop { dismiss() }
        case .source:
            if !isWithinSlop(point) { deadlines[.hold] = nil }
            followStretch()
        case let .tracking(fromSource, armed):
            if fromSource, !armed {
                guard !isWithinSlop(point) else { return }
                touch = .tracking(fromSource: true, armed: true)
                dragOrigin = point
                beginTouchGlow()
            } else {
                if settings.stretchVelocitySmoothing > 0 {
                    velocity.x += moved.x / settings.stretchVelocitySmoothing
                    velocity.y += moved.y / settings.stretchVelocitySmoothing
                }
                if isWithinSlop(point), deadlines[.highlight] != nil {
                    followStretch()
                    return
                }
            }
            deadlines[.highlight] = nil
            setRow(row(at: point))
            followStretch()
        }
    }

    public mutating func pointerUp(at point: CGPoint) {
        finger = point
        let ended = touch
        touch = .idle
        switch ended {
        case .idle:
            return
        case .source:
            deadlines[.hold] = nil
            endPressGlow()
            releaseStretch()
            if isWithinSlop(point) {
                present(byHold: false)
            } else {
                deadlines[.press] = nil
                press.move(to: 1, with: settings.releaseSpring)
            }
        case let .tracking(_, armed):
            endPressGlow()
            deadlines[.highlight] = nil
            deadlines[.lateGlow] = nil
            releaseStretch()
            glowOpacity.move(to: 0, with: settings.highlightFadeSpring)
            if armed, let row = row(at: point) {
                select(row)
            } else {
                setRow(nil)
            }
        case .outside:
            deadlines[.outsideTap] = nil
            dismiss()
        }
    }

    public mutating func pointerCancelled() {
        guard touch != .idle else { return }
        touch = .idle
        deadlines[.hold] = nil
        deadlines[.highlight] = nil
        deadlines[.lateGlow] = nil
        deadlines[.outsideTap] = nil
        if !isPresented {
            deadlines[.press] = nil
            press.move(to: 1, with: settings.releaseSpring)
        }
        endPressGlow()
        setRow(nil)
        releaseStretch()
        glowOpacity.move(to: 0, with: settings.highlightFadeSpring)
    }

    public mutating func advance(by delta: Double) {
        let end = time + max(0, delta)
        while let next = Deadline.allCases.compactMap({ kind in deadlines[kind].map { (kind, $0) } }).min(by: { $0.1 < $1.1 }), next.1 <= end + 1e-9 {
            integrate(max(0, next.1 - time))
            deadlines[next.0] = nil
            fire(next.0)
        }
        integrate(max(0, end - time))
    }

    private var startDelay: Double { reducesMotion ? settings.reducedTriggerDelay : settings.triggerDelay }

    private func sourceContains(_ point: CGPoint) -> Bool {
        hypot(Double(point.x - morph.source.midX), Double(point.y - morph.source.midY)) <= Double(morph.source.width) / 2
    }

    private func isWithinSlop(_ point: CGPoint) -> Bool {
        abs(Double(point.x - touchOrigin.x)) <= settings.dragSlop && abs(Double(point.y - touchOrigin.y)) <= settings.dragSlop
    }

    private mutating func schedule(_ deadline: Deadline, after delay: Double) {
        deadlines[deadline] = time + max(0, delay)
    }

    private mutating func present(byHold: Bool) {
        guard !isPresented else { return }
        isPresented = true
        captionLimited = !morph.isAtRest
        openedByHold = byHold
        events.append(.opened)
        deadlines[.press] = nil
        press.place(at: press.value)
        sourceGive.release(with: settings.sourceStretchReleaseSpring)
        schedule(.start, after: startDelay)
    }

    private mutating func integrate(_ delta: Double) {
        var left = delta
        repeat {
            let isMoving = velocity != .zero
            let step = isMoving ? min(left, Self.velocityStep) : left
            if isMoving, step > 0 {
                let smoothing = settings.stretchVelocitySmoothing
                followStretch(velocityShare: smoothing * (1 - exp(-step / smoothing)) / step)
            }
            time += step
            morph.advance(by: step)
            press.advance(by: step)
            anchor.advance(by: step)
            pressGlow.advance(by: step)
            halo.advance(by: step)
            highlightTop.advance(by: step)
            highlightOpacity.advance(by: step)
            glowSize.advance(by: step)
            glowOpacity.advance(by: step)
            menuGive.advance(by: step)
            sourceGive.advance(by: step)
            menuAlpha.advance(by: step)
            sourceAlpha.advance(by: step)
            let change = captionLimited ? settings.captionRate * step : 1
            caption += min(change, max(-change, captionTarget - caption))
            if isMoving { slowDown(by: step) }
            left -= step
        } while left > 0
    }

    private mutating func slowDown(by delta: Double) {
        let kept = exp(-delta / settings.stretchVelocitySmoothing)
        velocity = CGPoint(x: velocity.x * kept, y: velocity.y * kept)
        guard hypot(Double(velocity.x), Double(velocity.y)) < 1 else { return }
        velocity = .zero
        followStretch()
    }

    private var captionTarget: Double {
        let fade = morph.isPresented ? settings.captionOpeningFade : settings.captionClosingFade
        return min(1, max(0, (fade.to - morph.frame.progress) / (fade.to - fade.from)))
    }

    private mutating func fire(_ deadline: Deadline) {
        switch deadline {
        case .press:
            if !reducesMotion {
                press.move(to: (Double(morph.source.width) + settings.pressGrowth) / Double(morph.source.width), with: settings.pressSpring)
            }
            if touch != .idle { pressGlow.move(to: 1, with: settings.glowInSpring) }
        case .outsideTap:
            if touch == .outside { touch = .idle }
        case .hold:
            guard touch == .source else { return }
            touch = .tracking(fromSource: true, armed: false)
            present(byHold: true)
        case .start:
            start()
        case .highlight:
            guard case .tracking(_, true) = touch else { return }
            setRow(row(at: finger))
        case .lateGlow:
            guard !isWithinSlop(finger) else { return }
            glowSize.move(to: settings.touchGlowLateSize, with: settings.touchGlowLateSpring)
            glowOpacity.move(to: settings.touchGlowLateOpacity, with: settings.touchGlowLateSpring)
        }
    }

    private mutating func start() {
        let presented = isPresented
        guard presented != morph.isPresented else {
            if !presented { press.move(to: 1, with: settings.releaseSpring) }
            return
        }
        let settled = morph.isAtRest
        if presented {
            let target = openedByHold ? settings.pressGrowth / 2 : 0
            if settled { anchor.place(at: target) } else { anchor.move(to: target, with: morph.settings.mainEjectSpring.timeScaled(morph.settings.speed)) }
            endPressGlow()
        } else {
            press.move(to: 1, with: morph.settings.mainAbsorbSpring.timeScaled(morph.settings.speed))
        }
        applyAnchor()
        if !morph.isAtRest { captionLimited = true }
        morph.setPresented(presented)
        menuAlpha.move(to: presented ? 1 : 0, with: presented ? settings.reducedMenuInSpring : settings.reducedMenuOutSpring)
        sourceAlpha.move(to: presented ? 0 : 1, with: presented ? settings.reducedSourceOutSpring : settings.reducedSourceInSpring)
    }

    private mutating func applyAnchor() {
        let shift = reducesMotion ? 0 : anchor.value
        morph.destination = destination.offsetBy(dx: anchorDirection.x * shift, dy: anchorDirection.y * shift)
    }

    private mutating func endPressGlow() {
        guard pressGlow.value > 0 || pressGlow.target > 0 else { return }
        pressGlow.move(to: 0, with: settings.glowOutSpring)
        halo.move(to: settings.haloReleaseScale, with: settings.glowOutSpring)
    }

    private mutating func beginTouchGlow() {
        glowSize.place(at: settings.touchGlowSize)
        glowOpacity.move(to: settings.touchGlowOpacity, with: settings.glowInSpring)
        schedule(.lateGlow, after: settings.touchGlowLateDelay)
    }

    private mutating func setRow(_ row: Int?) {
        guard row != highlightedRow else { return }
        defer { highlightedRow = row }
        guard let row else {
            highlightOpacity.move(to: 0, with: settings.highlightFadeSpring)
            return
        }
        let top = Double(settings.rowInset.height) + Double(row) * settings.rowHeight
        if highlightedRow == nil {
            highlightTop.place(at: top)
        } else {
            highlightTop.move(to: top, with: settings.highlightSlideSpring)
        }
        highlightOpacity.move(to: 1, with: settings.highlightFadeSpring)
    }

    private mutating func followStretch(velocityShare: Double = 1) {
        guard !reducesMotion else { return }
        switch touch {
        case .tracking(_, true) where isPresented:
            let rect = menuRect, margin = settings.stretchMargin, lead = settings.stretchLead * velocityShare
            let x = give(finger.x, from: dragOrigin.x, lead: Double(velocity.x) * lead, center: rect.midX, size: rect.width,
                         reach: Double(rect.width) / 2 - margin, range: settings.stretchRange)
            let y = give(finger.y, from: dragOrigin.y, lead: Double(velocity.y) * lead, center: rect.midY, size: rect.height,
                         reach: Double(rect.height) / 2 - margin, range: settings.stretchRange)
            menuGive.move(drag: CGPoint(x: x.drag, y: y.drag), band: CGPoint(x: x.band, y: y.band),
                          dragSpring: settings.stretchDragSpring, bandSpring: settings.stretchTrackSpring)
        case .source where !isPresented:
            let rect = morph.source, reach = settings.sourceStretchSlack, range = settings.sourceStretchRange
            let x = give(finger.x, from: touchOrigin.x, lead: 0, center: rect.midX, size: rect.width, reach: reach, range: range)
            let y = give(finger.y, from: touchOrigin.y, lead: 0, center: rect.midY, size: rect.height, reach: reach, range: range)
            sourceGive.move(drag: CGPoint(x: x.drag, y: y.drag), band: CGPoint(x: x.band, y: y.band),
                            dragSpring: settings.sourceStretchSpring, bandSpring: settings.sourceStretchSpring)
        default:
            return
        }
    }

    private func give(_ finger: CGFloat, from origin: CGFloat, lead: Double, center: CGFloat, size: CGFloat,
                      reach: Double, range: Double) -> (drag: Double, band: Double) {
        let travel = settings.stretchTravel, distance = Double(finger - center)
        let edge = max(0, abs(distance) - reach) / range
        let band = max(0, edge * Double(size) - abs(distance) / travel)
        return ((Double(finger - origin) + lead) / travel, distance < 0 ? -band : band)
    }

    private mutating func releaseStretch() {
        velocity = .zero
        menuGive.release(with: settings.stretchReleaseSpring)
        sourceGive.release(with: settings.sourceStretchReleaseSpring)
    }

    public var frame: LoomSurfaceMenuFrame {
        var shown = morph
        let shift = reducesMotion ? 0 : anchor.value
        shown.destination = destination.offsetBy(dx: anchorDirection.x * shift, dy: anchorDirection.y * shift)
        var morphed = shown.frame
        let base = press.value, ratio = shown.settings.growingIntermediateShapeRatio
        let dropletScale = max(0, base - (base - ratio) * morphed.progress)
        let side = Double(min(shown.source.width, shown.source.height))
        morphed.source.size = CGSize(width: shown.source.width * dropletScale, height: shown.source.height * dropletScale)
        morphed.source.radius = side * dropletScale / 2
        morphed.source.scale = dropletScale
        var showsMenu = morph.isPresented || !morph.isAtRest
        var showsSource = !morph.isPresented || !morph.isAtRest
        var menuOpacity = 1.0, sourceOpacity = 1.0
        var content = (menu: morphed.shapeContentOpacity, source: morphed.sourceContentOpacity)
        var blur = (menu: 1 - morphed.progress, source: morphed.progress)
        if reducesMotion {
            let rect = destination, button = shown.source
            morphed = LoomMorphFrame(progress: morph.isPresented ? 1 : 0,
                                     shape: LoomMorphShape(center: CGPoint(x: rect.midX, y: rect.midY), size: rect.size, radius: shown.destinationRadius, scale: 1),
                                     source: LoomMorphShape(center: CGPoint(x: button.midX, y: button.midY), size: button.size, radius: side / 2, scale: 1),
                                     kick: 0, sourceKick: 0, outlineBlur: 0, lensScale: 1, lensBlur: 0, lensDepth: 0, presence: 1)
            (menuOpacity, sourceOpacity) = (min(1, max(0, menuAlpha.value)), min(1, max(0, sourceAlpha.value)))
            (showsMenu, showsSource) = (menuOpacity > 0.002, sourceOpacity > 0.002)
            (content, blur) = ((1, 1), (0, 0))
        }
        let scale = menuGive.scale(around: 1, size: destination.size), pull = menuGive.offset
        let middle = CGPoint(x: menuRect.midX, y: menuRect.midY)
        func stretched(_ point: CGPoint) -> CGPoint {
            CGPoint(x: middle.x + (point.x - middle.x + pull.x) * scale.width, y: middle.y + (point.y - middle.y + pull.y) * scale.height)
        }
        morphed.shape.center = stretched(morphed.shape.center)
        morphed.shape.size = CGSize(width: morphed.shape.size.width * scale.width, height: morphed.shape.size.height * scale.height)
        if isPresented { morphed.source.center = stretched(morphed.source.center) }
        if !reducesMotion {
            let size = shown.source.size
            let given = sourceGive.scale(around: morphed.source.scale, size: size), offset = sourceGive.offset
            morphed.source.center.x += offset.x * given.width
            morphed.source.center.y += offset.y * given.height
            morphed.source.size = CGSize(width: size.width * given.width, height: size.height * given.height)
            morphed.source.radius = side * Double(min(given.width, given.height)) / 2
        }
        let rect = menuRect
        return LoomSurfaceMenuFrame(
            morph: morphed, stretch: scale,
            highlight: CGRect(x: Double(settings.rowInset.width), y: highlightTop.value,
                              width: Double(rect.width) - 2 * Double(settings.rowInset.width), height: settings.rowHeight),
            highlightOpacity: min(1, max(0, highlightOpacity.value)),
            touchGlowCenter: CGPoint(x: min(max(finger.x, rect.minX), rect.maxX) - rect.minX, y: min(max(finger.y, rect.minY), rect.maxY) - rect.minY),
            touchGlowSize: glowSize.value, touchGlowOpacity: min(1, max(0, glowOpacity.value)),
            pressGlow: min(1, max(0, pressGlow.value)), haloScale: halo.value,
            menuOpacity: menuOpacity, sourceOpacity: sourceOpacity,
            menuContentOpacity: content.menu, sourceContentOpacity: content.source, menuContentBlur: blur.menu, sourceContentBlur: blur.source,
            captionOpacity: reducesMotion ? 1 - menuOpacity : showsMenu ? caption : 1,
            showsMenu: showsMenu, showsSource: showsSource)
    }
}

import CLoomBridge
import Foundation
import LoomBridge

public struct LoomSurfaceMenuSettings: Sendable {
    var raw: LoomMenuMotionMenuSettings

    public init() { raw = loom_surface_menu_settings() }
    init(_ value: LoomMenuMotionMenuSettings) { raw = value }
    public var pressDelay: Double { get { raw.pressDelay } set { raw.pressDelay = newValue } }
    public var holdDelay: Double { get { raw.holdDelay } set { raw.holdDelay = newValue } }
    public var triggerDelay: Double { get { raw.triggerDelay } set { raw.triggerDelay = newValue } }
    public var reducedTriggerDelay: Double { get { raw.reducedTriggerDelay } set { raw.reducedTriggerDelay = newValue } }
    public var pressGrowth: Double { get { raw.pressGrowth } set { raw.pressGrowth = newValue } }
    public var pressSpring: LoomDampedSpring { get { LoomDampedSpring(raw.pressSpring) } set { raw.pressSpring = newValue.raw } }
    public var releaseSpring: LoomDampedSpring { get { LoomDampedSpring(raw.releaseSpring) } set { raw.releaseSpring = newValue.raw } }
    public var glowInSpring: LoomDampedSpring { get { LoomDampedSpring(raw.glowInSpring) } set { raw.glowInSpring = newValue.raw } }
    public var glowOutSpring: LoomDampedSpring { get { LoomDampedSpring(raw.glowOutSpring) } set { raw.glowOutSpring = newValue.raw } }
    public var haloScale: Double { get { raw.haloScale } set { raw.haloScale = newValue } }
    public var haloReleaseScale: Double { get { raw.haloReleaseScale } set { raw.haloReleaseScale = newValue } }
    public var rowHeight: Double { get { raw.rowHeight } set { raw.rowHeight = newValue } }
    public var rowInset: CGSize { get { raw.rowInset.size } set { raw.rowInset = newValue.surfaceSize } }
    public var highlightRadius: Double { get { raw.highlightRadius } set { raw.highlightRadius = newValue } }
    public var highlightDelay: Double { get { raw.highlightDelay } set { raw.highlightDelay = newValue } }
    public var highlightFadeSpring: LoomDampedSpring { get { LoomDampedSpring(raw.highlightFadeSpring) } set { raw.highlightFadeSpring = newValue.raw } }
    public var highlightSlideSpring: LoomDampedSpring { get { LoomDampedSpring(raw.highlightSlideSpring) } set { raw.highlightSlideSpring = newValue.raw } }
    public var dragSlop: Double { get { raw.dragSlop } set { raw.dragSlop = newValue } }
    public var outsideTapLimit: Double { get { raw.outsideTapLimit } set { raw.outsideTapLimit = newValue } }
    public var stretchMargin: Double { get { raw.stretchMargin } set { raw.stretchMargin = newValue } }
    public var stretchRange: Double { get { raw.stretchRange } set { raw.stretchRange = newValue } }
    public var stretchTravel: Double { get { raw.stretchTravel } set { raw.stretchTravel = newValue } }
    public var stretchLead: Double { get { raw.stretchLead } set { raw.stretchLead = newValue } }
    public var stretchVelocitySmoothing: Double { get { raw.stretchVelocitySmoothing } set { raw.stretchVelocitySmoothing = newValue } }
    public var stretchDragSpring: LoomDampedSpring { get { LoomDampedSpring(raw.stretchDragSpring) } set { raw.stretchDragSpring = newValue.raw } }
    public var stretchTrackSpring: LoomDampedSpring { get { LoomDampedSpring(raw.stretchTrackSpring) } set { raw.stretchTrackSpring = newValue.raw } }
    public var stretchReleaseSpring: LoomDampedSpring { get { LoomDampedSpring(raw.stretchReleaseSpring) } set { raw.stretchReleaseSpring = newValue.raw } }
    public var sourceStretchSlack: Double { get { raw.sourceStretchSlack } set { raw.sourceStretchSlack = newValue } }
    public var sourceStretchRange: Double { get { raw.sourceStretchRange } set { raw.sourceStretchRange = newValue } }
    public var sourceStretchSpring: LoomDampedSpring { get { LoomDampedSpring(raw.sourceStretchSpring) } set { raw.sourceStretchSpring = newValue.raw } }
    public var sourceStretchReleaseSpring: LoomDampedSpring { get { LoomDampedSpring(raw.sourceStretchReleaseSpring) } set { raw.sourceStretchReleaseSpring = newValue.raw } }
    public var touchGlowSize: Double { get { raw.touchGlowSize } set { raw.touchGlowSize = newValue } }
    public var touchGlowLateSize: Double { get { raw.touchGlowLateSize } set { raw.touchGlowLateSize = newValue } }
    public var touchGlowOpacity: Double { get { raw.touchGlowOpacity } set { raw.touchGlowOpacity = newValue } }
    public var touchGlowLateOpacity: Double { get { raw.touchGlowLateOpacity } set { raw.touchGlowLateOpacity = newValue } }
    public var touchGlowLateDelay: Double { get { raw.touchGlowLateDelay } set { raw.touchGlowLateDelay = newValue } }
    public var touchGlowLateSpring: LoomDampedSpring { get { LoomDampedSpring(raw.touchGlowLateSpring) } set { raw.touchGlowLateSpring = newValue.raw } }
    public var captionOpeningFade: (from: Double, to: Double) { get { (raw.captionOpeningFade.x, raw.captionOpeningFade.y) } set { raw.captionOpeningFade = LoomMenuMotionPoint(x: newValue.from, y: newValue.to) } }
    public var captionClosingFade: (from: Double, to: Double) { get { (raw.captionClosingFade.x, raw.captionClosingFade.y) } set { raw.captionClosingFade = LoomMenuMotionPoint(x: newValue.from, y: newValue.to) } }
    public var captionRate: Double { get { raw.captionRate } set { raw.captionRate = newValue } }
    public var reducedMenuInSpring: LoomDampedSpring { get { LoomDampedSpring(raw.reducedMenuInSpring) } set { raw.reducedMenuInSpring = newValue.raw } }
    public var reducedSourceOutSpring: LoomDampedSpring { get { LoomDampedSpring(raw.reducedSourceOutSpring) } set { raw.reducedSourceOutSpring = newValue.raw } }
    public var reducedMenuOutSpring: LoomDampedSpring { get { LoomDampedSpring(raw.reducedMenuOutSpring) } set { raw.reducedMenuOutSpring = newValue.raw } }
    public var reducedSourceInSpring: LoomDampedSpring { get { LoomDampedSpring(raw.reducedSourceInSpring) } set { raw.reducedSourceInSpring = newValue.raw } }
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

public struct LoomSurfaceMenu: Sendable {
    private var object: LoomBridgeObject?
    private var raw = LoomMenuMotionStatus()
    private var events: [LoomSurfaceMenuEvent] = []
    public var settings: LoomSurfaceMenuSettings {
        didSet { detach(); read { loom_surface_menu_config($0, settings.raw) } }
    }
    public var morph: LoomMorph { LoomMorph(read(loom_surface_menu_morph)) }
    public let reducesMotion: Bool
    public var isPresented: Bool { raw.presented }
    public var highlightedRow: Int? { raw.highlightedRow < 0 ? nil : raw.highlightedRow }
    public var time: Double { raw.time }
    public let destination: CGRect
    public let rowCount: Int
    public var isTouching: Bool { raw.touching }
    public var isAtRest: Bool { read(loom_surface_menu_rest) }
    public var menuRect: CGRect { read(loom_surface_menu_rect).rect }

    public init(source: CGRect, destination: CGRect, destinationRadius: Double, rowCount: Int, reducesMotion: Bool = false,
                settings: LoomSurfaceMenuSettings = LoomSurfaceMenuSettings(), morphSettings: LoomMorphSettings = LoomMorphSettings(), presented: Bool = false) {
        let shape = loom_surface_morph(source.surfaceRect, destination.surfaceRect, destinationRadius, morphSettings.raw, presented)
        (self.settings, self.rowCount, self.destination, self.reducesMotion) = (settings, rowCount, destination, reducesMotion)
        object = try? LoomBridgeObject(loom_surface_menu(shape, rowCount, reducesMotion, settings.raw))
        raw.presented = presented
        raw.highlightedRow = -1
    }

    private func read<T>(_ action: (UInt64) -> T) -> T {
        withExtendedLifetime(object) { action(object?.id ?? 0) }
    }

    private mutating func detach() {
        if !isKnownUniquelyReferenced(&object) {
            object = try? LoomBridgeObject(read(loom_surface_menu_copy))
        }
    }

    public mutating func takeEvents() -> [LoomSurfaceMenuEvent] {
        defer { events = [] }
        return events
    }

    public func row(at point: CGPoint) -> Int? {
        let index = read { loom_surface_menu_row($0, point.surfacePoint) }
        return index < 0 ? nil : index
    }

    private mutating func act(_ action: UInt8, at point: CGPoint = .zero, row: Int = -1, delta: Double = 0) {
        detach()
        raw = read { loom_surface_menu_step($0, action, point.surfacePoint, row, delta) }
        if raw.opened { events.append(.opened) }
        if raw.selection >= 0 { events.append(.selected(raw.selection)) }
        if raw.dismissed { events.append(.dismissed) }
    }

    public mutating func open() { act(0) }
    public mutating func dismiss() { act(1) }
    public mutating func toggle() { act(2) }
    public mutating func select(_ row: Int) { act(3, row: row) }
    public mutating func pointerDown(at point: CGPoint) { act(4, at: point) }
    public mutating func pointerMoved(to point: CGPoint) { act(5, at: point) }
    public mutating func pointerUp(at point: CGPoint) { act(6, at: point) }
    public mutating func pointerCancelled() { act(7) }
    public mutating func advance(by delta: Double) { act(8, delta: delta) }

    public var frame: LoomSurfaceMenuFrame {
        let v = read(loom_surface_menu_frame)
        return LoomSurfaceMenuFrame(morph: LoomMorphFrame(v.morph), stretch: v.stretch.size, highlight: v.highlight.rect,
            highlightOpacity: v.highlightOpacity, touchGlowCenter: v.touchGlowCenter.point, touchGlowSize: v.touchGlowSize,
            touchGlowOpacity: v.touchGlowOpacity, pressGlow: v.pressGlow, haloScale: v.haloScale, menuOpacity: v.menuOpacity,
            sourceOpacity: v.sourceOpacity, menuContentOpacity: v.menuContentOpacity, sourceContentOpacity: v.sourceContentOpacity,
            menuContentBlur: v.menuContentBlur, sourceContentBlur: v.sourceContentBlur, captionOpacity: v.captionOpacity,
            showsMenu: v.showsMenu, showsSource: v.showsSource)
    }
}

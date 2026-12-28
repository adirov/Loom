import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

extension ElementStyle {
    var desktopBackdrop: Value {
        let value = backdrop
        if case let .record(fields) = value, fields["material"]?.asString == "variableBlur" || displacesBackdrop { return .null }
        return value
    }
}

public final class Look {
    enum Surface {
        case none
        case plain(Ink?, border: Double, Ink)
        case custom(BoxLook?)

        var isSeen: Bool {
            if case .none = self { return false }
            return true
        }
    }

    final class Text {
        let width: CGFloat
        let ink: Ink?
        let content: Typesetter.Content
        let block: TextBlock

        init(_ e: Element, _ type: Typesetter, width: CGFloat, ink: Ink?) {
            self.width = width
            self.ink = ink
            let text = type.text(e, drawing: true, ink: ink)
            content = text.content
            block = type.block(e, text, width: width)
        }
    }

    let stamp: UInt32
    let palette: Int
    public let hidden: Bool
    let skipped: Bool
    let cuts: Bool
    let groups: Bool
    let draws: Bool
    let isGame: Bool
    let clips: Bool
    let guarded: Bool
    let holdsBody: Bool
    let bounded: Bool
    let hasMask: Bool
    let bendsBottom: Bool
    let blend: Blend?
    let oneSided: Bool
    let opacity: Double
    let padding: Insets
    let blurLimit: Double
    let blur: Double
    let shadow: BoxShadow?
    let surface: Surface
    let isPlain: Bool
    let isFractional: Bool
    let isFrameOnly: Bool
    let hasStateColor: Bool
    let hasMatrix: Bool
    let repeats: Bool
    let turnsExactly: Bool
    private let posed: Bool
    private let rounded: Bool
    private var corners: (size: CGSize, radii: Radii)?
    private var text: Text?, session = 0
    private var textChanges = false
    var changes: ShownContent?
    var children: SwappedChildren?
    var first: FirstPicture?
    var fieldContent: AnyObject?
    var digits: CodeDigits? { fieldContent as? CodeDigits }
    var roll: TextRoll?
    var asked: CGSize?
    let hasParticleOverlay: Bool
    let effect: ShaderEffect?
    let isShaded: Bool
    var checkmark: Checkmark?
    var slide: SwitchSlide?
    var linear: LinearBar?
    var reach: Area?
    var traced: TracedPath?
    let path: LoomTextPathSpec?
    let scrollPath: LoomScrollPath?
    var pathText: TextAlongPath?
    var tiles: (generation: UInt64, draw: HostedText.Tiles)?
    var outline: PathShape?
    var pause = LoomPausedLoop()

    func isShown(cutting: Bool) -> Bool { !skipped || cutting && cuts }

    init(_ e: Element, _ palette: Palette, _ generation: Int, blurLimit: Double = Double(LoomTrust.app.blurLimit)) {
        let s = e.style, scrolls = e.kind.isScroll
        self.blurLimit = blurLimit
        hasParticleOverlay = e.kind != .particles && !s.particles.isNull
        stamp = e.styleStamp
        self.palette = generation
        effect = s.shader.isNull ? nil : ShaderEffect(e)
        isShaded = effect != nil || !s.alphaMorphology.isNull && ShaderEffect.covers(e)
        hidden = s.hidden
        let blending = s.blend
        blend = blending.isEmpty ? nil : Blend(blending)
        cuts = Blend.cuts(blending) && !s.hidden && !s.maskContent
        skipped = s.hidden || s.maskContent || cuts || e.layoutParent?.style.displacesBackdrop == true
        groups = s.glassGroup >= 0
        isGame = !s.game.isNull
        draws = isGame || Self.draws(e.kind)
        let backdrop = s.backdrop, clipsChildren = (s.clip || e.kind == .infiniteProgress) && !GlassLook.isGlass(backdrop) && !GlassLook.isBaked(backdrop)
        clips = (clipsChildren || scrolls) && s.shadow == 0 && s.pathData.isEmpty
        bounded = s.clip || scrolls
        hasMask = !ElementMask.isAbsent(e)
        bendsBottom = s.bendsBottom
        guarded = s.preventsCapture
        holdsBody = !s.body.isNull
        oneSided = s.hidesBackface
        opacity = Self.opacity(e)
        padding = e.contentPadding
        blur = Self.blur(e, limit: blurLimit)
        shadow = BoxShadow(LoomShadowPlan(s), palette)
        surface = Self.surface(e, shadow, palette)
        hasMatrix = LoomTransform3D(e) != nil
        scrollPath = LoomScrollPath(e)
        posed = holdsBody || hasMatrix || scrollPath != nil || !s.panel3d.isNull || s.scale != 1 || s.scaleX != 1 || s.scaleY != 1 || s.rotation != 0 || s.offsetX != 0 || s.offsetY != 0 || !s.rotation3D.isNull
        path = e.kind == .text ? LoomTextPathSpec(s.alongPath) : nil
        isFractional = s.fractionalFrame && e.needsLayer
        isPlain = !isFractional && path == nil && opacity == 1 && blur == 0 && blend == nil && !posed && !oneSided && !guarded && !hasParticleOverlay && !hasMask && shadow?.plan.usesPath != false && !isShaded
        hasStateColor = s.pressColor != nil || s.hoverColor != nil
        isFrameOnly = !surface.isSeen && !hasStateColor && !draws && !groups && !clips && !scrolls
        rounded = s.cornerRadius != 0 || !s.corners.isNull
        let isSimple = path == nil && s.gradient.fields?["space"] == nil && blur == 0 && blend == nil && !guarded && !hasParticleOverlay && !isShaded && !groups && !cuts && !scrolls && s.rotation3D.isNull && !hasMatrix
            && s.ripple == nil && s.checkmark.isEmpty && s.scrub == nil && !s.contentMode.hasPrefix("viewport") && s.secretText.isEmpty
        repeats = isSimple && scrollPath == nil && s.replicate.isNull && s.mask.asString != "content" && (backdrop.isNull || GlassLook.isBaked(backdrop))
        turnsExactly = isSimple && !hasMask && backdrop.isNull && shadow == nil && !holdsBody && (s.pathData.isEmpty ? isFrameOnly : !draws && !e.hasChildren && !clips)
    }

    static func opacity(_ e: Element) -> Double { Double(e.style.opacity) * (e.kind == .segments && e.style.disabled ? Double(LoomSegmentsInks.disabledOpacity) : 1) }

    static func blur(_ e: Element, limit: Double = Double(LoomTrust.app.blurLimit)) -> Double { blur(Double(e.style.blur), limit: limit) }

    static func blur(_ radius: Double, limit: Double = Double(LoomTrust.app.blurLimit)) -> Double { min(limit, max(0, radius)) }

    private static func draws(_ kind: NodeKind) -> Bool {
        switch kind {
        case .vstack, .hstack, .zstack, .spacer, .button, .scroll, .hscroll, .list, .hlist, .grid, .wrap, .fits, .rect, .circle, .conditional, .forEach, .group, .bind: return false
        default: return true
        }
    }

    private static func surface(_ e: Element, _ shadow: BoxShadow?, _ palette: Palette) -> Surface {
        let s = e.style, isPlain = shadow == nil && s.gradient.isNull && s.borderSides.isNull && s.dash.isNull
        guard s.ripple == nil, ![.textField, .searchField, .segments].contains(e.kind),
              s.pathData.isEmpty, s.backdrop.isNull, ElementMask.isAbsent(e), s.shader.isNull, s.alphaMorphology.isNull else { return .custom(nil) }
        let ink: Ink?
        switch e.kind {
        case .circle, .rect: ink = palette.ink(s.background ?? s.foreground)
        case .divider, .slider, .progress, .toggle, .stepSlider, .radialProgress: ink = nil
        default: ink = palette.ink(s.background)
        }
        guard isPlain else { return .custom(BoxLook(e, ink, shadow, palette)) }
        let border = Double(s.borderWidth)
        if ink == nil, border <= 0 { return .none }
        return .plain(ink, border: border, border > 0 ? palette.ink(s.borderColor, "separator") : .clear)
    }

    func moves(_ e: Element) -> Bool { posed || e.rightToLeft }

    func radii(_ e: Element, _ size: CGSize) -> Radii {
        if e.kind == .circle { return Radii(Double(min(size.width, size.height) / 2)) }
        guard rounded else { return Radii() }
        if let corners, corners.size == size { return corners.radii }
        let radii = Radii(e.style, size)
        corners = (size, radii)
        return radii
    }

    func text(_ e: Element, _ type: Typesetter, width: CGFloat, ink: Ink? = nil, isGone: Bool = false) -> Text {
        if let text, isGone || !textChanges && text.width == width && text.ink == ink {
            type.keep(text.block)
            return text
        }
        let made = Text(e, type, width: width, ink: ink)
        (text, textChanges) = (made, made.content.marks.contains { $0.image != nil || $0.spoiler })
        return made
    }

    func forgetText() { text = nil }

    func follow(session: Int) {
        if self.session != session { (self.session, text) = (session, nil) }
    }

    func forgetUndrawnText(generation: Int, turn: Int) -> Bool {
        let isOld = palette != generation || text == nil
        if isOld { (text, roll, pathText) = (nil, nil, nil) }
        return changes?.forgetUndrawnText(turn: isOld ? .max : turn) == true
    }
}

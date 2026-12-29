import CLoomHost
import Foundation
import LoomCore
import LoomUI

final class TokenList {
    struct Token {
        let id: Int
        let part: UInt32
        let title: String
        let label: TextBlock
        let frame: CGRect
        let text: CGPoint
        let clear: CGRect
    }

    struct Motion {
        var position: Track<CGPoint>
        var opacity = Track(1.0)
        var scale = Track(1.0)

        func moves(at time: Double) -> Bool {
            opacity.moves(at: time) || opacity.target != 0 && (position.moves(at: time) || scale.moves(at: time))
        }

        func canvas(_ c: Canvas, for frame: CGRect, at point: CGPoint, time: Double) -> Canvas {
            let pose = LoomContentPose(offset: Double(point.y - frame.minY), scale: scale.value(at: time), opacity: opacity.value(at: time))
            return c.moved(Double(point.x - frame.minX), 0).posed(pose, around: CGPoint(x: frame.midX, y: frame.midY))
        }
    }

    let link: ElementLink
    var moving: [UInt32: Motion] = [:]
    var leaving: [Token] = []
    var failed: Set<Int> = []
    var markers: Value?
    var isSent = false

    func follow(_ old: TokenList, at time: Double, reduced: Bool) {
        var previous = Dictionary(uniqueKeysWithValues: old.tokens.map { ($0.part, $0.frame.origin) })
        moving = old.moving
        leaving = old.leaving
        for token in tokens {
            let prior = previous.removeValue(forKey: token.part)
            guard prior != token.frame.origin else { continue }
            let plan = LoomTokenMotion(isNew: prior == nil, animated: true, reducesMotion: reduced)
            var motion = moving[token.part] ?? Motion(position: Track(prior ?? token.frame.origin))
            if plan.fadesIn {
                motion.opacity = Track(0)
                _ = motion.opacity.aim(1, LoomTokenMotion.ease, at: time)
            }
            if plan.pops {
                motion.scale = Track(LoomTokenMotion.small)
                _ = motion.scale.aim(1, LoomTokenMotion.bounce, at: time)
            }
            _ = motion.position.aim(token.frame.origin, width == old.width ? plan.travel : nil, at: time)
            moving[token.part] = motion
        }
        for token in old.tokens where previous[token.part] != nil {
            var motion = moving[token.part] ?? Motion(position: Track(token.frame.origin))
            _ = motion.opacity.aim(0, LoomTokenMotion.ease, at: time)
            if !reduced { _ = motion.scale.aim(LoomTokenMotion.small, LoomTokenMotion.shrink, at: time) }
            moving[token.part] = motion
            leaving.append(token)
        }
    }

    typealias Hit = LoomTokenHit<Token>

    let tokens: [Token]
    let input: CGRect
    let height: CGFloat
    var query = ""
    var typed: String?
    var removed: Set<UInt32> = []
    func presented() { (typed, removed) = (nil, []) }
    private let source: Value
    private let lastPart: UInt32
    let width: CGFloat
    private let mirrored: Bool
    #if (os(Linux) || os(Windows)) && !LOOM_ANDROID_DEMO
    var drawing: OpaquePointer?
    var image = LoomPageImage()
    deinit {
        if let drawing { loom_tokens_close(drawing) }
        if image.ticket != 0 { loom_image_close_derived(LoomDerivedImage(id: image.id, ticket: image.ticket)) }
    }
    #endif

    init(_ e: Element, _ type: Typesetter, width: CGFloat, after old: TokenList?) {
        link = e.link
        source = e.style.steps
        #if (os(Linux) || os(Windows)) && !LOOM_ANDROID_DEMO
        drawing = old?.drawing ?? loom_tokens_open()
        old?.drawing = nil
        #endif
        self.width = width
        let mirrored = e.rightToLeft
        self.mirrored = mirrored
        let items = LoomTokenFlow.read(source).map { (id: $0.id, title: $0.title.split(whereSeparator: \.isNewline).joined(separator: " ")) }
        let face = Face(family: Palette.system, size: 14, weight: Palette.weight("regular"))
        let room = Double(max(0, width - LoomTokenFlow.spacing.x * 2 - LoomTokenFlow.tokenChrome))
        let labels = items.map { item in
            let whole = type.line(item.title, face, Ink(0, 0, 0))
            return Double(whole.size.width) <= room ? whole : type.line(item.title, face, Ink(0, 0, 0), width: room)
        }
        var known = Dictionary(grouping: (old?.tokens ?? []).reversed(), by: \.id), last = old?.lastPart ?? 0
        func placed(_ rect: CGRect) -> CGRect { mirrored ? CGRect(x: width - rect.maxX, y: rect.minY, width: rect.width, height: rect.height) : rect }
        let widths = labels.map { $0.size.width + LoomTokenFlow.tokenChrome }, places = LoomTokenFlow.layout(widths: widths, width: width)
        tokens = items.indices.map { i in
            let at = places.origins[i], text = labels[i].size
            let chip = LoomTokenFlow.token(title: text, clear: CGSize(width: 13, height: 13), rasterized: false)
            let part = known[items[i].id]?.popLast()?.part
            if part == nil { last = last == .max ? 1 : last + 1 }
            return Token(id: items[i].id, part: part ?? last, title: items[i].title, label: labels[i], frame: placed(CGRect(origin: at, size: chip.size)),
                         text: placed(chip.title.offsetBy(dx: at.x, dy: at.y)).origin,
                         clear: placed(chip.clear.offsetBy(dx: at.x, dy: at.y)))
        }
        lastPart = last
        let end = places.end
        input = placed(CGRect(x: end.x + LoomTokenFlow.spacing.x, y: end.y, width: max(0, width - end.x - LoomTokenFlow.spacing.x * 2), height: LoomTokenFlow.tokenHeight))
        height = places.contentHeight
    }

    static func hint(_ e: Element) -> String { e.kind == .tokenField && e.style.steps.asList?.isEmpty == false ? "" : e.style.placeholder }

    static func face(_ e: Element, _ palette: Palette) -> Face {
        e.kind == .tokenField ? Face(family: Palette.system, size: 13, weight: Palette.weight("regular")) : palette.face(e.effectiveFont)
    }

    func suits(_ e: Element, width: CGFloat) -> Bool { width == self.width && e.rightToLeft == mirrored && e.style.steps == source }

    func removedIndices(in e: Element) -> [Int] {
        guard !removed.isEmpty, source == e.style.steps else { return [] }
        return tokens.indices.filter { removed.contains(tokens[$0].part) }
    }

    func overflow(_ e: Element) -> CGFloat { max(0, height + e.style.padding.vertical - e.frame.height) }

    func origin(_ e: Element) -> CGPoint {
        let padding = e.style.padding
        return CGPoint(x: padding.leading, y: padding.top - min(max(0, e.scrollOffset.y), overflow(e)))
    }

    func area(_ e: Element) -> CGRect {
        let origin = origin(e)
        return input.offsetBy(dx: origin.x, dy: origin.y)
    }

    func hit(_ p: CGPoint, in e: Element) -> Hit? {
        let origin = origin(e), at = CGPoint(x: p.x - origin.x, y: p.y - origin.y)
        return LoomTokenHit(at: at, in: tokens, frame: \.frame, clear: \.clear, clearIsLocal: false, active: { !removed.contains($0.part) })
    }

    func reveal(_ part: UInt32?, in e: Element) {
        let over = overflow(e), offset = min(max(0, e.scrollOffset.y), over)
        guard over > 0 else { return }
        let frame = tokens.first { $0.part == part }?.frame ?? input, top = e.style.padding.top + frame.minY - LoomTokenFlow.spacing.y
        e.scrollOffset.y = min(over, max(0, min(top, max(offset, top + LoomTokenFlow.tokenHeight + LoomTokenFlow.spacing.y * 2 - e.frame.height))))
    }

    var kept: [Token] { removed.isEmpty ? tokens : tokens.filter { !removed.contains($0.part) } }

    func key(_ name: String, selected: Bool, text: String) -> LoomTokenStep.Key? {
        if name == (mirrored ? "right" : "left") {
            return selected || text.isEmpty || (!mirrored && !LoomTextDirection.startsRightToLeft(text)) ? .left : nil
        }
        if name == (mirrored ? "left" : "right") { return .right }
        return ["backspace": .deleteBackward, "enter": .insertNewline][name]
    }
}

extension Typesetter {
    func tokens(_ e: Element, width: CGFloat) -> TokenList {
        let old = e.textLayout as? TokenList, text = e.style.text
        if let old, old.suits(e, width: width) { old.query = text; return old }
        let shown = (e.renderObject as? Look)?.fieldContent as? TokenList
        let made = TokenList(e, self, width: width, after: old ?? (shown?.link === e.link ? shown : nil))
        made.query = text
        e.textLayout = made
        if !LoomSwiftTrial.rustOnly, let old, !Set(made.tokens.map(\.id)).isSubset(of: old.tokens.map(\.id)) { grown.append((e, (old.typed ?? old.query) == text, old.overflow(e))) }
        return made
    }

    func tokens(_ e: Element) -> TokenList { tokens(e, width: max(0, e.frame.width - e.style.padding.horizontal)) }
}

extension Painter {
    func tokens(_ e: Element, _ look: Look, _ c: Canvas, _ bounds: CGRect, input: (Canvas) -> Void) {
        let list = type.tokens(e), s = e.style
        list.presented()
        e.contentSize = CGSize(width: bounds.width, height: list.height + s.padding.vertical)
        if e.scrollOffset.y > e.maxScrollOffset { e.scrollOffset.y = e.maxScrollOffset }
        if !s.stripWheel { c.fill(bounds, Radii(10).clamped(bounds.size), palette.ink(.token("surface"), "surface")) }
        let origin = list.origin(e), visible = CGRect(x: -origin.x, y: -origin.y, width: bounds.width, height: bounds.height)
        let old = look.fieldContent as? TokenList
        if old !== list {
            if let old, old.link === list.link { list.follow(old, at: time, reduced: reducesMotion) }
            look.fieldContent = list
        }
        if list.markers != s.markers {
            let failed = Set((s.markers.asList ?? []).compactMap(\.asInt))
            if !reducesMotion, !failed.isEmpty {
                for token in list.tokens where failed.contains(token.id) && old?.failed.contains(token.id) != true {
                    shakes.begin(e, cell: Int(token.part), at: time)
                }
            }
            (list.markers, list.failed, list.isSent) = (s.markers, failed, false)
        }
        if !list.moving.isEmpty {
            for (part, motion) in list.moving where !motion.moves(at: time) { list.moving[part] = nil }
            list.leaving.removeAll { list.moving[$0.part] == nil }
            if !list.moving.isEmpty { again(1.0 / 60) }
        }
        let selected = field?.element === e ? field?.token : nil
        let failed = list.failed, accent = palette.ink(.token("accent"), "accent"), red = palette.ink(.token("red"), "red"), text = palette.ink(.token("accentText"), "accentText")
        let chosen = palette.colors["accentSelect"] ?? accent.shaded(0.85), chosenRed = Ink(red.r + 0.1, red.g + 0.1, red.b + 0.1, red.a)
        let clear = LoomSearchFieldIcons<SearchIcon>.clearImage(themeImage: searchImage, glyph: .glyph(.clear, text)).tinted(text.faded(0.7))
        c.clipping(bounds, Radii()) { clipped in
            #if (os(Linux) || os(Windows)) && !LOOM_ANDROID_DEMO
            if let drawing = list.drawing, let zoom = clipped.t.zoom, clipped.blend == nil, !clipped.isExact, !clipped.isBetween, clipped.clips.count <= 16 {
                if !list.isSent {
                    let chips = list.tokens.map { token in
                        let label = token.label, lead = label.lead(0, width: label.size.width, align: .start)
                        return LoomChip(id: Int64(token.id), part: token.part, block: label.id, x: token.frame.minX, y: token.frame.minY, width: token.frame.width,
                                        label: token.text.x - token.frame.minX + lead, baseline: token.text.y - token.frame.minY + (label.baselines.first ?? 0),
                                        clear: token.clear.minX - token.frame.minX, failed: failed.contains(token.id))
                    }
                    loom_tokens_set(drawing, chips, chips.count, list.width, time, reducesMotion)
                    list.isSent = true
                }
                if case let .image(name, _) = clear, list.image.id == 0 {
                    list.image = images.pageImage(name, mode: "fit", size: CGSize(width: 13, height: 13), scale: scale, current: text, painter: self)
                }
                for clip in clipped.clips {
                    let r = clip.rect, k = clip.radii
                    loom_tokens_clip(drawing, r.minX, r.minY, r.maxX, r.maxY, k.tl, k.tr, k.br, k.bl, k.isSmooth)
                }
                let colors = LoomChipColors(accent: accent.packed, selected: chosen.packed, red: red.packed, selected_red: chosenRed.packed, text: text.packed, clear: text.faded(0.7).packed)
                if loom_tokens_paint(drawing, clipped.t.tx, clipped.t.ty, bounds.width, bounds.height, origin.x, origin.y,
                                     zoom, clipped.alpha, time, reducesMotion, selected ?? 0, colors, list.image.id) { again(1.0 / 60) }
                return input(clipped)
            }
            #endif
            let content = clipped.moved(Double(origin.x), Double(origin.y))
            func draw(_ token: TokenList.Token, _ inner: Canvas) {
                let isFailed = failed.contains(token.id), isSelected = token.part == selected
                inner.fill(token.frame, Radii(Double(token.frame.height) / 2), isSelected ? isFailed ? chosenRed : chosen : isFailed ? red : accent)
                inner.text(token.label, x: Double(token.text.x), y: Double(token.text.y), width: Double(token.label.size.width), align: .start, tint: text)
                icon(clear, inner, token.clear)
            }
            if list.moving.isEmpty && shakes.isEmpty {
                for token in list.tokens where token.frame.maxY >= visible.minY {
                    if token.frame.minY > visible.maxY { break }
                    draw(token, content)
                }
            } else {
                func present(_ token: TokenList.Token) {
                    let motion = list.moving[token.part], point = motion?.position.value(at: time) ?? token.frame.origin
                    guard CGRect(origin: point, size: token.frame.size).intersects(visible) else { return }
                    let base = failed.contains(token.id) && !reducesMotion ? shaken(e, cell: Int(token.part), content) : content
                    draw(token, motion?.canvas(base, for: token.frame, at: point, time: time) ?? base)
                }
                list.leaving.forEach(present)
                list.tokens.forEach(present)
            }
            input(clipped)
        }
    }
}

extension Access {
    func tokens(_ e: Element) -> [Node] {
        let selected = field?.element === e ? field?.token : nil
        return type.tokens(e).tokens.map { token in
            Node(element: e, screen: screen, part: token.part, role: .button, frame: shown(token.frame, in: e), label: token.title,
                 enabled: !e.style.disabled, selected: token.part == selected, allowed: e.style.disabled ? [.reveal] : [.press, .reveal])
        }
    }

    func shown(_ rect: CGRect, in e: Element) -> CGRect {
        let origin = type.tokens(e).origin(e), shown = rect.offsetBy(dx: origin.x, dy: origin.y).intersection(CGRect(origin: .zero, size: e.frame.size))
        return shown.isEmpty ? .zero : place(e).bounds(shown)
    }
}

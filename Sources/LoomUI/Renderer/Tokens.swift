import CLoomBridge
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

    let link: ElementLink
    var markers: Value?
    var drawing: OpaquePointer?
    var image = LoomPageImage()

    deinit {
        if let drawing { loom_tokens_close(drawing) }
        if image.ticket != 0 { loom_image_close_derived(LoomDerivedImage(id: image.id, ticket: image.ticket)) }
    }

    typealias Hit = LoomTokenHit<Token>

    let tokens: [Token]
    fileprivate let strip: LoomChipStrip
    var input: CGRect { strip.input.tokenRect }
    var height: CGFloat { strip.height }
    var query = ""
    var typed: String?
    var removed: Set<UInt32> = []
    func presented() { (typed, removed) = (nil, []) }
    private let source: Value
    let width: CGFloat
    private let mirrored: Bool

    init(_ e: Element, _ type: Typesetter, width: CGFloat, after old: TokenList?) {
        link = e.link
        source = e.style.steps
        drawing = old?.drawing
        old?.drawing = nil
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
        let prior = old?.tokens.map { LoomChipPrior(id: Int64($0.id), part: $0.part) } ?? []
        let sizes = zip(items, labels).map { LoomChipMeasure(id: Int64($0.id), width: $1.size.width, height: $1.size.height) }
        var slots = [LoomChipSlot](repeating: .init(), count: items.count)
        strip = loom_chip_strip(prior, prior.count, sizes, sizes.count, old?.strip.last ?? 0, width, mirrored, &slots, items.count)
        tokens = items.indices.map { i in
            let slot = slots[i]
            return Token(id: items[i].id, part: slot.part, title: items[i].title, label: labels[i],
                         frame: slot.frame.tokenRect, text: slot.title.tokenRect.origin, clear: slot.clear.tokenRect)
        }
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

    private func scroll(_ e: Element, to y: CGFloat = 0) -> LoomChipScroll {
        loom_chip_scroll(height, e.style.padding.vertical, e.style.padding.top, e.frame.height, e.scrollOffset.y, y)
    }

    func overflow(_ e: Element) -> CGFloat { scroll(e).overflow }
    func origin(_ e: Element) -> CGPoint { CGPoint(x: e.style.padding.leading, y: scroll(e).origin) }

    func area(_ e: Element) -> CGRect {
        let origin = origin(e)
        return input.offsetBy(dx: origin.x, dy: origin.y)
    }

    func hit(_ p: CGPoint, in e: Element) -> Hit? {
        let origin = origin(e), at = CGPoint(x: p.x - origin.x, y: p.y - origin.y)
        return LoomTokenHit(at: at, in: tokens, frame: \.frame, clear: \.clear, clearIsLocal: false, active: { !removed.contains($0.part) })
    }

    func reveal(_ part: UInt32?, in e: Element) {
        guard overflow(e) > 0 else { return }
        e.scrollOffset.y = scroll(e, to: (tokens.first { $0.part == part }?.frame ?? input).minY).reveal
    }

    var kept: [Token] { removed.isEmpty ? tokens : tokens.filter { !removed.contains($0.part) } }

    func key(_ name: String, selected: Bool, text: String) -> LoomTokenStep.Key? {
        let rtl = name == "left" && !mirrored && !selected && !text.isEmpty && LoomTextDirection.startsRightToLeft(text)
        return LoomTokenStep.Key(rawValue: name.withCString { loom_chip_key($0, name.utf8.count, mirrored, selected, text.isEmpty, rtl) })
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
        if !LoomSwiftTrial.rustOnly, let old, made.strip.added { grown.append((e, (old.typed ?? old.query) == text, old.overflow(e))) }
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
        let origin = list.origin(e)
        look.fieldContent = list
        if list.drawing == nil { list.drawing = loom_tokens_open() }
        let selected = field?.element === e ? field?.token : nil
        let accent = palette.ink(.token("accent"), "accent"), red = palette.ink(.token("red"), "red"), text = palette.ink(.token("accentText"), "accentText")
        let chosen = palette.colors["accentSelect"] ?? accent.shaded(0.85), chosenRed = Ink(red.r + 0.1, red.g + 0.1, red.b + 0.1, red.a)
        let clear = LoomSearchFieldIcons<SearchIcon>.clearImage(themeImage: searchImage, glyph: .glyph(.clear, text)).tinted(text.faded(0.7))
        c.clipping(bounds, Radii()) { clipped in
            guard let drawing = list.drawing else { return input(clipped) }
            if list.markers != s.markers {
                let failed = Set((s.markers.asList ?? []).compactMap(\.asInt))
                let chips = list.tokens.map { token in
                    let label = token.label, lead = label.lead(0, width: label.size.width, align: .start)
                    return LoomChip(id: Int64(token.id), part: token.part, block: label.id, x: token.frame.minX, y: token.frame.minY, width: token.frame.width,
                                    label: token.text.x - token.frame.minX + lead, baseline: token.text.y - token.frame.minY + (label.baselines.first ?? 0),
                                    clear: token.clear.minX - token.frame.minX, failed: failed.contains(token.id))
                }
                loom_tokens_set(drawing, chips, chips.count, list.width, time, reducesMotion)
                list.markers = s.markers
            }
            if case let .image(name, _) = clear, list.image.id == 0 {
                list.image = images.pageImage(name, mode: "fit", size: CGSize(width: 13, height: 13), scale: scale, current: text, painter: self)
            }
            for clip in clipped.clips {
                let r = clip.rect, k = clip.radii
                loom_tokens_clip(drawing, r.minX, r.minY, r.maxX, r.maxY, k.tl, k.tr, k.br, k.bl, k.isSmooth)
            }
            let colors = LoomChipColors(accent: accent.packed, selected: chosen.packed, red: red.packed, selected_red: chosenRed.packed, text: text.packed, clear: text.faded(0.7).packed)
            let t = clipped.t
            if t.zoom == nil { loom_tokens_basis(drawing, t.a, t.b, t.c, t.d) }
            if loom_tokens_paint(drawing, t.tx, t.ty, bounds.width, bounds.height, origin.x, origin.y,
                                 t.zoom ?? 1, clipped.alpha, time, reducesMotion, selected ?? 0, colors, list.image.id) { again(1.0 / 60) }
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

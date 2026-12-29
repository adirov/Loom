import CLoomBridge
import CLoomHost
import Foundation
import LoomCore
import LoomCoreAnimation

public struct SearchLayout {
    static let textPadding: CGFloat = 5
    static let promptPadding: CGFloat = 2

    let model: LoomSearchFieldModel
    private let frames: LoomSearchFieldLayout
    private let promptSize: CGSize
    private let mirrored: Bool

    init(_ e: Element, block: TextBlock, images: Images, focused: Bool, hasText: Bool) {
        let s = e.style, padding = s.logicalPadding
        promptSize = CGSize(width: block.size.width.rounded(.up), height: block.size.height.rounded(.up))
        mirrored = e.rightToLeft
        model = LoomSearchFieldModel(state: focused ? .focus : .none, hasText: hasText, isLoading: s.loading, isBare: s.stripWheel)
        frames = LoomSearchFieldLayout(size: e.frame.size, placeholderSize: CGSize(width: promptSize.width + Self.promptPadding * 2, height: promptSize.height),
                                       searchImageSize: images.size("icon.searchField", or: .magnifier), clearSize: images.size("icon.searchClear", or: .clear), alignsLeft: model.showsText,
                                       bareInsets: s.stripWheel ? .init(left: padding.leading, right: padding.trailing) : nil)
    }

    var area: CGRect {
        let input = frames.inputFrame
        return placed(CGRect(x: input.minX + Self.textPadding, y: 0, width: max(0, input.width - Self.textPadding * 2), height: frames.size.height))
    }

    var icon: CGRect? {
        guard !model.isBare else { return nil }
        return placed(frames.iconFrame.offsetBy(dx: frames.holderFrame.minX, dy: frames.holderFrame.minY))
    }

    var prompt: CGRect? {
        guard !model.isBare, !model.hasText else { return nil }
        return placed(CGRect(x: frames.holderFrame.minX + frames.placeholderFrame.minX + Self.promptPadding, y: 0, width: promptSize.width, height: frames.size.height))
    }

    var spinner: CGRect? { model.showsSpinner ? placed(frames.spinnerFrame) : nil }

    func clear(scale: CGFloat) -> CGRect? { model.showsClear && !model.isBare ? placed(frames.clearFrame(scale: scale)) : nil }

    func cancels(at point: CGPoint, scale: CGFloat) -> Bool {
        let p = mirrored ? CGPoint(x: frames.size.width - point.x, y: point.y) : point
        return model.release(at: p, pressedClear: model.pressesClear(at: p, in: frames, scale: scale), isResponder: true, in: frames, scale: scale) == .cancel
    }

    private func placed(_ rect: CGRect) -> CGRect {
        mirrored ? CGRect(x: frames.size.width - rect.maxX, y: rect.minY, width: rect.width, height: rect.height) : rect
    }
}

final class SearchSlide {
    private var slide = LoomSearchSlide()
    var pause = LoomPausedLoop()

    static func of(_ e: Element) -> SearchSlide { e.drawn(by: SearchSlide()) }

    func offset(to x: Double, focused: Bool, still: Bool, at time: Double) -> Double {
        slide = loom_search_slide(slide, x, focused, still, time)
        return slide.offset
    }
}

enum SearchIcon {
    case image(String, Ink?)
    case glyph(LoomSearchFieldIcon, Ink)

    func tinted(_ color: Ink) -> SearchIcon {
        switch self {
        case let .image(name, _): return .image(name, color)
        case let .glyph(icon, _): return .glyph(icon, color)
        }
    }
}

extension Images {
    func size(_ name: String, or glyph: LoomSearchFieldIcon) -> CGSize { (holds(name) ? size(name) : nil) ?? glyph.size }
}

extension Painter {
    func searchImage(_ name: String) -> SearchIcon? {
        images.holds(name) && images.size(name) != nil ? .image(name, nil) : nil
    }

    public func search(_ e: Element, _ search: SearchLayout, _ block: TextBlock, _ c: Canvas) -> Double {
        if let spinner = search.spinner { spinnerFins(e, &SearchSlide.of(e).pause, c, spinner, palette.ink(e.effectiveForeground, "text")) }
        guard let frame = search.icon else { return 0 }
        let icons = LoomSearchFieldIcons(tint: palette.ink(e.style.tint), gray: palette.colors["grayIcon"], placeholder: palette.ink(nil, "secondary"),
                                         themeImage: searchImage, recolor: { $0.tinted($1) }, glyph: SearchIcon.glyph)
        if let clear = search.clear(scale: scale) { icon(icons.clear, c, clear) }
        let shift = SearchSlide.of(e).offset(to: Double(frame.minX), focused: search.model.state == .focus, still: reducesMotion, at: time)
        if shift != 0 { again(1.0 / 60) }
        c.clipping(CGRect(origin: .zero, size: e.frame.size), Radii()) { inner in
            icon(icons.search, inner, frame.offsetBy(dx: CGFloat(shift), dy: 0))
            guard let prompt = search.prompt else { return }
            inner.text(block, x: Double(prompt.minX) + shift, y: Double(prompt.height - block.size.height) / 2, width: Double(prompt.width), align: .start)
        }
        return shift
    }

    func icon(_ icon: SearchIcon, _ c: Canvas, _ frame: CGRect) {
        switch icon {
        case let .image(name, tint):
            draw(name, c, frame, Radii(), mode: "fit", current: palette.ink(.token("grayIcon"), "secondary"), tint: tint)
        case let .glyph(glyph, ink):
            searchGlyph(glyph, c, frame, ink)
        }
    }

    private func searchGlyph(_ icon: LoomSearchFieldIcon, _ c: Canvas, _ frame: CGRect, _ ink: Ink) {
        var c = c
        let fit = Double(frame.width / icon.side)
        c.t = Affine.scale(fit, fit).then(.translation(Double(frame.minX), Double(frame.minY))).then(c.t)
        let color = ink.faded(c.alpha).packed
        loom_path_begin()
        for index in 0... {
            let step = loom_search_outline(icon.isSolid, index)
            switch step.verb {
            case 0: c.move(step.x, step.y)
            case 1: c.line(step.x, step.y)
            case 3: c.cubic(step.ax, step.ay, step.bx, step.by, step.x, step.y)
            case 4: loom_path_close()
            case 5:
                if icon.isSolid { loom_path_fill(color, true) } else { loom_path_stroke(color, Float(Double(LoomSearchFieldIcon.lineWidth) * c.t.magnitude), 1, 1) }
                loom_path_begin()
            default: return
            }
        }
    }
}

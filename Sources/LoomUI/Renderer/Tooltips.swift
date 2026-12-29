import Foundation
import LoomCore
#if LOOM_PORTABLE
import LoomUI
#endif

final class Tooltips {
    static let delay = 1.0
    static let duration = 10.0

    private let clock: Clock
    private var pageTip: (id: UInt64, text: String)?
    private weak var target: AnyObject?
    private(set) var pointer: CGPoint?
    private var point: CGPoint?
    private var cancel: (() -> Void)?
    private(set) var shown = false
    private var isOver = true
    var isAimed: Bool { target != nil }

    init(_ clock: Clock) { self.clock = clock }

    func aim(at target: AnyObject?, _ p: CGPoint?, tip: (UInt64, String)? = nil) {
        let same = target === self.target && pageTip?.id == tip?.0, rests = p == pointer
        (pointer, pageTip) = (p, tip)
        if target != nil, same, rests || shown || cancel == nil { return }
        point = p
        let ready = shown
        dismiss()
        self.target = target
        guard target != nil else { return }
        if ready { return show() }
        cancel = clock.schedule(Self.delay) { [weak self] in self?.show() }
    }

    func follow(_ local: (CGPoint, Element) -> CGPoint?) {
        guard shown, let pointer, let element = target as? Element else { return }
        isOver = local(pointer, element).map(CGRect(origin: .zero, size: element.frame.size).contains) == true
    }

    func dismiss() {
        cancel?()
        cancel = nil
        shown = false
    }

    private func show() {
        (shown, isOver) = (true, true)
        cancel = clock.schedule(Self.duration) { [weak self] in self?.dismiss() }
    }

    func current(in root: Element) -> (text: String, at: CGPoint)? {
        guard shown, isOver, let point else { return nil }
        #if LOOM_PORTABLE
        if let pageTip, target != nil { return (pageTip.text, point) }
        if let tooltip = target as? LoomHostTooltips { return Optional(tooltip.text()).flatMap { $0.isEmpty ? nil : ($0, point) } }
        #endif
        guard let element = target as? Element, sequence(first: element, next: \.parent).allSatisfy({ !$0.style.hidden }), element.parent != nil || element === root, !element.style.tooltip.isEmpty else { return nil }
        return (element.style.tooltip, point)
    }
}

extension Painter {
    static func tooltipFrame(_ text: CGSize, at p: CGPoint, in size: CGSize) -> CGRect {
        let box = CGSize(width: text.width.rounded(.up) + 16, height: text.height.rounded(.up) + 8)
        let below = p.y + 20
        let y = below + box.height <= size.height - 4 ? below : max(4, p.y - box.height - 6)
        return CGRect(origin: CGPoint(x: max(4, min(p.x, size.width - box.width - 4)), y: y), size: box)
    }

    func paint(tooltip text: String, at p: CGPoint, in size: CGSize, _ colors: Palette, on canvas: Canvas) {
        var face = palette.face(.init())
        face.size = 11
        let block = type.block(Typesetter.Key(spans: [Span(text: text, face: face, ink: colors.ink(.token("tooltipText"), "text"))], width: max(40, min(300, Double(size.width) - 24)), limit: 20))
        let frame = Self.tooltipFrame(block.size, at: p, in: size), radii = Radii(5)
        canvas.shadow(frame, radius: 5, dx: 0, dy: 2, blur: 8, Ink(0, 0, 0, 0.2))
        canvas.fill(frame, radii, colors.ink(.token("tooltip"), "background").opaque(1), border: 0.5, borderInk: colors.ink(.token("tooltipBorder"), "separator"))
        canvas.text(block, x: Double(frame.minX) + 8, y: Double(frame.minY) + 4, width: Double(block.size.width), align: LoomTextDirection.startsRightToLeft(text) ? .end : .start)
    }
}

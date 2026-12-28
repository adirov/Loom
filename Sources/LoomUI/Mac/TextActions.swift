import Foundation
import LoomCore

extension TextBox {
    func actionRects(_ index: Int) -> [CGRect] {
        actions.indices.contains(index) ? actions[index].frames { rects(for: [$0]) } : []
    }

    func actionHit(at point: CGPoint) -> (index: Int, rect: CGRect)? {
        LoomTextActionRules.firstHit(in: actions, isArea: { $0.range == nil }) { index, _ in
            actionRects(index).first { $0.contains(point) }
        }.map { ($0.index, $0.frame) }
    }
}

extension LoomView {
    func textActionHit(at p: CGPoint) -> LoomTextActionHit? {
        if rustOnly, rustDeferredLayout {
            guard let page = rustPage, var r = page.hits("inlineAction", at: p), let i = r.count(), let rect = r.rect(),
                  let e = page.textTarget(&r), let box = textBox(e), box.actions.indices.contains(i) else { return nil }
            return box.actions[i].hit(at: i, in: e, frame: rect)
        }
        guard pointerCensus.contains(.textActions),
              let (e, _) = hitTextInteraction(at: p, matching: { $0.kind == .text && !$0.style.disabled && ($0.textLayout as? TextBox)?.actions.isEmpty == false }),
              let box = textBox(e), LoomTextActionRules.handler(of: e) != nil else { return nil }
        guard let (index, rect) = box.actionHit(at: textPoint(e, box, root: p)) else { return nil }
        return box.actions[index].hit(at: index, in: e, frame: elementRect(rect, box: box, in: e))
    }

    func textActionRect(_ e: Element, index: Int) -> CGRect? {
        guard let box = textBox(e) else { return nil }
        let rects = box.actionRects(index)
        guard !rects.isEmpty else { return nil }
        return elementRect(rects.reduce(CGRect.null) { $0.union($1) }, box: box, in: e)
    }

    private func elementRect(_ rect: CGRect, box: TextBox, in e: Element) -> CGRect {
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: e.frame.size), inset: e.style.padding, align: e.style.textAlign)
        return rect.offsetBy(dx: origin.x, dy: origin.y)
    }

    func updateTextActionHover(_ p: CGPoint?) {
        guard let change = LoomTextActionRules.hoverTransition(from: hoveredTextAction, to: p.flatMap { textActionHit(at: $0) }, isSame: { $0.isSame(as: $1) }) else { return }
        hoveredTextAction = change.enter
        if let old = change.exit { old.perform("exit", in: runtime) }
        if let now = change.enter { now.perform("enter", in: runtime) }
    }

    func textActionAccessibilityChildren(of e: Element, parent: LoomAccessibilityElement) -> [Any] {
        guard let box = textBox(e), !box.actions.isEmpty, LoomTextActionRules.handler(of: e) != nil else { return [] }
        return box.actions.indices.compactMap { index in
            let action = box.actions[index]
            let label = action.spokenLabel(in: box.string)
            guard !label.isEmpty else { return nil }
            let ax = LoomAccessibilityElement().adopted(by: self, e, parent: parent)
            ax.textAction = (index, action.id, label)
            ax.hostLink = box.key.host
            return ax
        }
    }

    func performAccessibilityTextAction(_ phase: String, element e: Element, index: Int, id: String) -> Bool {
        guard !e.style.disabled, !isBusy(e), let box = textBox(e), box.actions.indices.contains(index), box.actions[index].id == id,
              let rect = textActionRect(e, index: index) else { return false }
        return box.actions[index].hit(at: index, in: e, frame: rect).perform(phase, in: runtime)
    }
}

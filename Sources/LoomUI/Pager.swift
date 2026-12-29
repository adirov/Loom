import Foundation
import LoomCore

extension LoomView {
    func endGlide(of pager: Element) -> CGFloat? {
        if rustScrollSurface {
            guard window?.isVisible == true, var slide = rustPage?.slidePosition(pager) else { return nil }
            return slide.double().map { CGFloat($0) }
        }
        guard let s = pager.renderObject as? ScrollLayer else { return nil }
        defer { s.cancelReveal() }
        return s.content.animation(forKey: LoomRevealMotion.key) == nil ? nil : s.content.presentation().map { -$0.position.x }
    }
    func layOutHeldChanges() {
        revealsHeldLayouts = true; updateNow()
        guard revealsHeldLayouts else { return }
        revealsHeldLayouts = false; _ = layoutPage(in: bounds.size)
    }
}

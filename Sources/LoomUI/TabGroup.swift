import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomTabGroup {
    public static func install() {}
}

extension LoomRustPage {
    var holdsTab: Bool {
        guard var reply = observe([.string("tabState")]) else { return false }
        return (reply.byte() ?? 0) & 1 != 0
    }
}

extension LoomView {
    var holdsTab: Bool {
        rustPress && runtime.document.meta["tabGroup"] != nil && rustPage?.holdsTab == true
    }

    func glowTabs() {
        guard let page = rustPage, let id = runtime.document.meta["tabGroup"]?.asString, var reply = page.observe([.string("tabGlow")]),
              let pressed = reply.byte(), let x = reply.double(), let y = reply.double(),
              let bar = page.pane(id), pressed != 0 || bar.surface?.metalGlass?.glowsOnly == true else { return }
        renderer.metalPress(bar, local: CGPoint(x: x, y: y), tracking: pressed != 0, glow: LoomGlassTouchPlan.barGlow(height: Double(bar.bounds.height)))
    }

    func tabGroupChildren(of group: Element, parent: LoomAccessibilityElement) -> [Any] {
        var out: [Any] = []
        var live: [ObjectIdentifier: LoomAccessibilityElement] = [:]
        let exposed = LoomTabGroupElements.exposed(in: group, hasPagers: runtime.hasPagers) { accessibilityRole(for: $0) != nil }
        for e in exposed {
            let id = ObjectIdentifier(e)
            let ax: LoomAccessibilityElement
            if let cached = parent.tabChildren[id], cached.element === e {
                ax = cached
            } else {
                ax = LoomAccessibilityElement().adopted(by: self, e, parent: parent)
            }
            live[id] = ax
            out.append(ax)
        }
        parent.tabChildren = live
        return out
    }
}

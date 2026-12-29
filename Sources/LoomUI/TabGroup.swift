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

    func tabGroupChildren(of group: Element, parent: LoomAccessibilityElement) -> [Any] {
        var out: [Any] = []
        var live: [ObjectIdentifier: LoomAccessibilityElement] = [:]
        let exposed = LoomTabGroupElements.exposed(in: group, hasPagers: runtime.hasPagers) { ($0.kind == .segments && $0.renderObject is SegmentsLayer) || accessibilityRole(for: $0) != nil }
        for e in exposed {
            if e.kind == .segments, let layer = e.renderObject as? SegmentsLayer {
                out.append(contentsOf: layer.accessibilityItems(view: self, element: e, parent: parent))
                continue
            }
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

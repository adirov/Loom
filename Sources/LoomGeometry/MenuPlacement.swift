import CLoomBridge
import Foundation

#if LOOM_NO_SWIFT_ENGINE
package let loomRustOnly = true
#else
package let loomRustOnly = ProcessInfo.processInfo.environment["TG_RUST_ONLY"] == "1"
#endif
package let loomRustGeometry = loomRustOnly || ProcessInfo.processInfo.environment["TG_RUST_UI"] != "0"

private extension LoomControlRect {
    init(_ p: CGPoint) { self.init(x: p.x, y: p.y, width: 0, height: 0) }
    init(_ s: CGSize) { self.init(x: 0, y: 0, width: s.width, height: s.height) }
    init(_ r: CGRect?) { self.init(x: Double(r?.minX ?? 0), y: Double(r?.minY ?? 0), width: Double(r?.width ?? .nan), height: Double(r?.height ?? 0)) }
    var frame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public enum LoomMenuPlacement {
    package static let inset: CGFloat = 20, margin: CGFloat = 4
    package static let topPanelOverlap: CGFloat = 40, topPanelDrop: CGFloat = 25

    public static func fit(_ at: CGFloat, length: CGFloat, limit: CGFloat, margin: CGFloat = 0) -> CGFloat {
        loom_menu_fit(at, length, limit, margin)
    }

    package static func rootFrame(trigger: CGPoint, button: CGRect?, size: CGSize, bottomAnchor: Bool, rtl: Bool) -> CGRect {
        loom_menu_root(.init(trigger), .init(button), .init(size), bottomAnchor, rtl).frame
    }

    package static func submenuFrame(item: CGRect, itemSize: CGSize, size: CGSize, rtl: Bool) -> CGRect {
        loom_menu_submenu(.init(item), .init(itemSize), .init(size), rtl).frame
    }

    package static func adjusted(_ rect: CGRect, visible: CGRect, fullScreen: Bool, parent: CGRect?, rtl: Bool) -> CGRect {
        loom_menu_adjust(.init(rect), .init(visible), fullScreen, .init(parent), rtl).frame
    }

    package static func anchor(rect: CGRect, cursor: CGPoint, button: CGRect?) -> CGPoint {
        loom_menu_anchor(.init(rect), .init(cursor), .init(button)).frame.origin
    }

    package static func submenuAnchor(rect: CGRect, item: CGRect, panel: CGRect) -> CGPoint {
        loom_menu_child_anchor(.init(rect), .init(item), .init(panel)).frame.origin
    }

    package static func topPanelFrame(menu: CGRect, size: CGSize, extra: CGFloat, alignsToOuterFrame: Bool) -> CGRect {
        loom_menu_panel(.init(menu), .init(size), extra, alignsToOuterFrame).frame
    }

    package static func topPanelAnchor(menu: CGRect, frame: CGRect, cursor: CGPoint) -> CGPoint {
        loom_menu_panel_anchor(.init(menu), .init(frame), .init(cursor)).frame.origin
    }

    package static func appearanceOrigin(anchor: CGPoint, bounds: CGRect, anchorPoint: CGPoint, flipped: Bool) -> CGPoint {
        loom_menu_origin(.init(anchor), .init(bounds), .init(anchorPoint), flipped).frame.origin
    }

    package static func resizedFrame(_ frame: CGRect, content: CGSize) -> CGRect {
        loom_menu_resize(.init(frame), .init(content)).frame
    }

    package static func constrained(_ rect: CGRect, to visible: CGRect, topPanel: Bool) -> CGRect {
        loom_menu_constrain(.init(rect), .init(visible), topPanel).frame
    }
}

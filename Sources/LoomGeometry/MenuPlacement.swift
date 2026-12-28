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
        if loomRustGeometry { return loom_menu_fit(at, length, limit, margin) }
        return max(margin, at + length <= limit - margin ? at : at - length >= margin ? at - length : limit - length - margin)
    }

    package static func rootFrame(trigger: CGPoint, button: CGRect?, size: CGSize, bottomAnchor: Bool, rtl: Bool) -> CGRect {
        if loomRustGeometry { return loom_menu_root(.init(trigger), .init(button), .init(size), bottomAnchor, rtl).frame }
        let origin = button.map { CGPoint(x: $0.minX, y: $0.minY - 5) } ?? trigger
        let x = rtl ? (button?.maxX ?? trigger.x) + 18 - size.width : origin.x - 18
        var y = origin.y - size.height + inset
        if bottomAnchor { y += size.height - 2 * inset }
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    package static func submenuFrame(item: CGRect, itemSize: CGSize, size: CGSize, rtl: Bool) -> CGRect {
        if loomRustGeometry { return loom_menu_submenu(.init(item), .init(itemSize), .init(size), rtl).frame }
        let x = rtl ? item.minX + 25 - size.width : item.minX + itemSize.width - 5 - inset
        let y = item.maxY + itemSize.height - size.height
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    package static func adjusted(_ rect: CGRect, visible: CGRect, fullScreen: Bool, parent: CGRect?, rtl: Bool) -> CGRect {
        if loomRustGeometry { return loom_menu_adjust(.init(rect), .init(visible), fullScreen, .init(parent), rtl).frame }
        var rect = rect
        if rect.minY < visible.minY {
            rect.origin.y = visible.minY
        } else if rect.maxY > visible.maxY, !fullScreen {
            rect.origin.y = visible.maxY - rect.height
        }
        if rect.minX < visible.minX {
            if let parent { rect.origin.x = parent.maxX - 2 * inset }
            else if rtl { rect.origin.x = rect.minX + rect.width - 2 * inset }
            else { rect.origin.x = visible.minX + 2 * inset }
        } else if rect.maxX > visible.maxX {
            if let parent { rect.origin.x = parent.minX - rect.width + 2 * inset + 5 }
            else { rect.origin.x = rect.minX - rect.width + 2 * inset }
        }
        return rect
    }

    package static func anchor(rect: CGRect, cursor: CGPoint, button: CGRect?) -> CGPoint {
        if loomRustGeometry { return loom_menu_anchor(.init(rect), .init(cursor), .init(button)).frame.origin }
        let panel = rect.insetBy(dx: inset, dy: inset)
        let source = button.map { CGPoint(x: $0.midX, y: panel.midY <= $0.midY ? $0.minY : $0.maxY) } ?? cursor
        return CGPoint(x: min(max(source.x - panel.minX, 0), panel.width), y: min(max(source.y - panel.minY, 0), panel.height))
    }

    package static func submenuAnchor(rect: CGRect, item: CGRect, panel: CGRect) -> CGPoint {
        if loomRustGeometry { return loom_menu_child_anchor(.init(rect), .init(item), .init(panel)).frame.origin }
        let x: CGFloat = rect.midX >= item.midX ? 0 : panel.width
        let y = min(max(item.midY - rect.minY - panel.minY, 0), panel.height)
        return CGPoint(x: x, y: y)
    }

    package static func topPanelFrame(menu: CGRect, size: CGSize, extra: CGFloat, alignsToOuterFrame: Bool) -> CGRect {
        if loomRustGeometry { return loom_menu_panel(.init(menu), .init(size), extra, alignsToOuterFrame).frame }
        return CGRect(x: menu.maxX - size.width + topPanelOverlap - (alignsToOuterFrame ? 0 : inset),
               y: menu.maxY - topPanelDrop - extra, width: size.width, height: size.height + extra)
    }

    package static func topPanelAnchor(menu: CGRect, frame: CGRect, cursor: CGPoint) -> CGPoint {
        if loomRustGeometry { return loom_menu_panel_anchor(.init(menu), .init(frame), .init(cursor)).frame.origin }
        return CGPoint(x: min(max(cursor.x - frame.minX, 0), frame.width), y: frame.minY >= menu.maxY - topPanelOverlap ? 0 : frame.height)
    }

    package static func appearanceOrigin(anchor: CGPoint, bounds: CGRect, anchorPoint: CGPoint, flipped: Bool) -> CGPoint {
        if loomRustGeometry { return loom_menu_origin(.init(anchor), .init(bounds), .init(anchorPoint), flipped).frame.origin }
        let x = min(max(anchor.x, 0), bounds.width)
        let y = min(max(flipped ? bounds.height - anchor.y : anchor.y, 0), bounds.height)
        return CGPoint(x: x - bounds.width * anchorPoint.x, y: y - bounds.height * anchorPoint.y)
    }

    package static func resizedFrame(_ frame: CGRect, content: CGSize) -> CGRect {
        if loomRustGeometry { return loom_menu_resize(.init(frame), .init(content)).frame }
        return CGRect(x: frame.minX, y: frame.maxY - content.height - inset * 2,
               width: content.width + inset * 2, height: content.height + inset * 2)
    }

    package static func constrained(_ rect: CGRect, to visible: CGRect, topPanel: Bool) -> CGRect {
        if loomRustGeometry { return loom_menu_constrain(.init(rect), .init(visible), topPanel).frame }
        var rect = rect
        if rect.width > visible.width { rect.size.width = visible.width }
        if rect.maxX > visible.maxX { rect.origin.x = visible.maxX - rect.width }
        if rect.minX < visible.minX { rect.origin.x = visible.minX }
        if !topPanel, rect.minY < visible.minY { rect.origin.y = visible.minY }
        if rect.maxY > visible.maxY { rect.origin.y = visible.maxY - rect.height }
        return rect
    }
}

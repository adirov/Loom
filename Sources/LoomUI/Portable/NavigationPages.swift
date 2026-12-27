import CLoomBridge
import Foundation
import LoomCore

enum NavigationPageMode: String { case load, update, resize, show, swipe, tied }

struct NavigationStageMetrics: Equatable {
    var size: CGSize, hostWidth: CGFloat, headerInset: CGFloat, headerOverflow: CGFloat
}

struct NavigationPageTraits: Equatable {
    var left: CGFloat = 0, top: CGFloat = 0, right: CGFloat = 0, bottom: CGFloat = 0, keepLeft: CGFloat = 0, barHeight: CGFloat = 0
    var barIsReal = false, extendsBehindHeaders = false, absorbsHeaderOverflow = false
}

struct NavigationPageFrame: Equatable {
    let rect: CGRect, offset: CGFloat, keep: CGFloat

    init(_ mode: NavigationPageMode, stage: NavigationStageMetrics, page: NavigationPageTraits, top: CGFloat = 0, fullSlide: Bool = false) {
        if loomRustControls {
            let frame = loom_nav_frame(.init(width: stage.size.width, height: stage.size.height, host: stage.hostWidth, inset: stage.headerInset, overflow: stage.headerOverflow,
                left: page.left, top: page.top, right: page.right, bottom: page.bottom, requested: page.keepLeft, reserve: top, bar: page.barHeight,
                behind: page.extendsBehindHeaders, absorbs: page.absorbsHeaderOverflow, full: fullSlide, resize: mode == .resize, show: mode == .show, swipe: mode == .swipe, update: mode == .update, tied: mode == .tied))
            rect = CGRect(x: frame.rect.x, y: frame.rect.y, width: frame.rect.width, height: frame.rect.height)
            (offset, keep) = (CGFloat(frame.offset), CGFloat(frame.keep))
            return
        }
        let plan = ContainerLayout.evaluate("pageFrame", [.string(mode.rawValue), .double(stage.size.width), .double(stage.size.height), .double(stage.hostWidth),
            .double(stage.headerInset), .double(stage.headerOverflow), .bool(page.extendsBehindHeaders), .bool(page.absorbsHeaderOverflow),
            .double(page.left), .double(page.top), .double(page.right), .double(page.bottom), .double(page.keepLeft), .double(top),
            .bool(fullSlide), .double(page.barHeight)])
        rect = plan.frame("rect")
        offset = plan.dimension("offset")
        keep = plan.dimension("keep")
    }

    func placed(over current: CGRect?, mirrored: (CGRect) -> CGFloat) -> CGRect {
        var placed = rect
        if let current {
            placed.origin.x = current.minX
            placed.size.width = current.width
        } else {
            placed.origin.x = mirrored(placed)
        }
        return placed
    }

    static func initial(in bounds: CGRect, left: CGFloat, top: CGFloat) -> CGRect {
        if loomRustControls {
            let r = loom_nav_initial(.init(bounds), left, top)
            return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
        }
        return ContainerLayout.evaluate("initial", [.double(bounds.minX), .double(bounds.minY), .double(bounds.width), .double(bounds.height),
            .double(left), .double(top)]).frame("rect")
    }
}

struct NavigationColumns {
    let leading: Value, trailing: Value, headerX: CGFloat, headerWidth: CGFloat

    init(width: CGFloat, leading: CGFloat, trailing: CGFloat, keepLeft: CGFloat, rightToLeft: Bool, reserved: CGFloat?, hosted: CGFloat?) {
        if loomRustControls {
            let c = loom_nav_columns(width, leading, trailing, keepLeft, rightToLeft, Double(reserved ?? 0), Double(hosted ?? 0), reserved != nil, hosted != nil)
            (self.leading, self.trailing, headerX, headerWidth) = (.double(c.leading), .double(c.trailing), CGFloat(c.headerX), CGFloat(c.width))
            return
        }
        let plan = ContainerLayout.evaluate("columns", [.double(width), .double(leading), .double(trailing), .double(keepLeft), .bool(rightToLeft),
            reserved.map { .double($0) } ?? .null, hosted.map { .double($0) } ?? .null])
        self.leading = plan["leading"] ?? .double(0)
        self.trailing = plan["trailing"] ?? .double(0)
        headerX = plan.dimension("headerX")
        headerWidth = plan.dimension("headerWidth")
    }

    func enteringHeader(height: CGFloat) -> CGRect {
        CGRect(x: headerX, y: -height, width: headerWidth, height: height)
    }
}

struct NavigationPageLayout {
    let owner: CGRect, backdrop: CGRect, trailing: CGRect, surface: CGRect, showsBar: Bool, chrome: [String: Value]

    init(page rect: CGRect, offset: CGFloat, traits: NavigationPageTraits, columns: NavigationColumns) {
        let plan = ContainerLayout.evaluate("contents", [.double(rect.width), .double(rect.height), .double(traits.barHeight), .bool(traits.barIsReal),
            columns.leading, columns.trailing, .double(rect.minY), .double(offset), .double(ContainerLayout.metric("top"))])
        owner = plan.frame("owner")
        backdrop = plan.frame("backdrop")
        trailing = plan.frame("trailing")
        surface = plan.frame("surface")
        showsBar = plan["visible"]?.isTruthy == true
        if case let .record(values)? = plan["chrome"] { chrome = values.dictionary } else { chrome = [:] }
    }
}

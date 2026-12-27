import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomMenuBackdrop: Equatable { case glass, blur, veil }

public struct LoomMenuShadow: Equatable {
    public var radius: CGFloat, opacity: Float, drop: CGFloat = 0

    public static let menu = LoomMenuShadow(radius: 8, opacity: 0.2)
    public static let glassMenu = LoomMenuShadow(radius: 8, opacity: 0.32, drop: 3)

    package static func under(_ backdrop: LoomMenuBackdrop, supportsGlass: Bool) -> LoomMenuShadow {
        (loomRustControls ? loom_menu_shadow(backdrop == .glass, supportsGlass) : (backdrop == .glass && supportsGlass)) ? .glassMenu : .menu
    }
}

public struct LoomMenuPanelLook: Equatable {
    public struct Edge: Equatable { public let width: CGFloat, gray: CGFloat, alpha: CGFloat, outset: CGFloat }

    public static func glassEdges(dark: Bool) -> (rim: Edge, hairline: Edge) {
        let panel = loomRustControls ? loom_panel_look(true, false, true, dark, false, false) : nil
        return (Edge(width: 1, gray: 1, alpha: CGFloat(panel?.rim ?? (dark ? 0.1 : 0.5)), outset: 0),
                Edge(width: 0.5, gray: 0, alpha: CGFloat(panel?.hairline ?? (dark ? 0.85 : 0.2)), outset: 0.5))
    }

    package let backdrop: LoomMenuBackdrop, hostsContentInGlass: Bool, rasterizes: Bool, rasterizationScale: CGFloat?
    package let rim: Edge, hairline: Edge, ground: CGFloat

    package init(_ wanted: LoomMenuBackdrop, hasGlass: Bool, dark: Bool, scale: CGFloat, glassHostsContent: Bool, rasterizesVeil: Bool) {
        let panel = loomRustControls ? loom_panel_look(wanted == .glass, wanted == .veil, hasGlass, dark, glassHostsContent, rasterizesVeil) : nil
        backdrop = panel.map { $0.glass ? .glass : ($0.veiled ? .veil : .blur) } ?? (wanted == .glass && !hasGlass ? .blur : wanted)
        hostsContentInGlass = panel?.hosts ?? (backdrop == .glass && glassHostsContent)
        rasterizes = panel?.raster ?? (backdrop == .veil && rasterizesVeil)
        rasterizationScale = backdrop == .glass ? nil : scale
        (rim, hairline) = Self.glassEdges(dark: dark)
        ground = CGFloat(panel?.ground ?? (dark ? 0.16 : 1))
    }

    package var clipsParts: Bool { !hostsContentInGlass }
    package var morphsCorner: Bool { backdrop != .glass }
}

package struct LoomMenuGrowth {
    package let fractions: [Double], transforms: [LoomTransform3D], opacities: [Double], radii: [CGFloat]?

    package init(_ bubble: LoomMenuBubble, about pivot: CGPoint, look: LoomMenuPanelLook) {
        fractions = bubble.frames.map(\.fraction); transforms = bubble.frames.map { .scale($0.scale, about: pivot) }
        opacities = bubble.frames.map { Double($0.opacity) }; radii = bubble.morphsCorner && look.morphsCorner ? bubble.frames.map(\.radius) : nil
    }
    package func radii(of edge: LoomMenuPanelLook.Edge? = nil) -> [Double]? { radii?.map { Double($0) + Double(edge?.outset ?? 0) } }
}

package struct LoomTopPanelGrowth: Equatable {
    package static let seconds = 0.28, spring = (mass: 5.0, stiffness: 900.0, damping: 88.0)
    private static let curve = LoomSpringCurve(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping, settlingIn: seconds)
    package let from: LoomTransform3D, to: LoomTransform3D
    package init(menu: CGRect, frame: CGRect, cursor: CGPoint, bounds: CGRect, anchorPoint: CGPoint, flipped: Bool) {
        let anchor = LoomMenuPlacement.topPanelAnchor(menu: menu, frame: frame, cursor: cursor)
        let pivot = LoomMenuPlacement.appearanceOrigin(anchor: anchor, bounds: bounds, anchorPoint: anchorPoint, flipped: flipped)
        (from, to) = (.scale(0.2, about: pivot), .scale(1, about: pivot))
    }
    package func transform(at time: Double) -> LoomTransform3D { to.interpolated(to: from, by: CGFloat(Self.curve.remaining(at: time))) }
}

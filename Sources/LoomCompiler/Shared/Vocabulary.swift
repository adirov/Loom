import Foundation
import LoomCore

public struct LoomToken: Equatable {
    public enum Kind: UInt32 {
        case keyword, view, identifier, number, string, symbol, comment, enumCase, binding, interpolation
    }
    public let kind: Kind
    public let range: NSRange
}

package struct LoomTokenPage {
    package let start: Int
    package let tokens: [LoomToken]

    package func joined(with next: LoomTokenPage) -> LoomTokenPage {
        LoomTokenPage(start: start, tokens: tokens + next.tokens.map { LoomToken(kind: $0.kind, range: NSRange(location: $0.range.location + next.start - start, length: $0.range.length)) })
    }
}

public struct LoomDiagnostic: Equatable {
    public let message: String
    public let line, column: Int
    public let range: NSRange
}

public struct LoomComponentInfo: Equatable {
    public let name: String
    public let parameters: [String]
}

public enum LoomSyntax {
    public static let keywords: Set<String> = ["import", "state", "let", "var", "func", "return", "component", "shader", "if", "else", "for", "in", "key", "id", "title", "content", "true", "false", "nil", "emit", "withAnimation", "animate", "voxels", "pixels", "tilemap", "spritesheet", "type", "enum", "slot", "from", "after", "every", "debounce", "throttle", "async", "await", "try", "catch", "exclusive", "meta", "requires"]

    public static let views: [String] = ["VStack", "HStack", "ZStack", "Text", "Image", "Spacer", "Divider", "Button", "Toggle", "TextField", "SearchField", "TokenField", "Slider", "Progress", "ScrollView", "Pager", "List", "LazyGrid", "Grid", "Rect", "Circle", "Path", "MetalView", "Group", "Wrap", "Spinner", "StepSlider", "Media", "Scene3D", "Particles", "Segments", "ViewThatFits", "RadialProgress", "InfiniteProgress", "VoiceBlob", "PieChart", "Chart", "ChartPreview", "ChartLegend", "Svg", "Span", "Physics", "Mesh", "Light", "Voxels", "Terrain", "Model", "GlyphGrass", "Particles3D", "Emitter3D", "Sprites3D", "NavGrid", "Panel3D", "FireTimer", "TimePicker", "ColorPicker", "CodeField", "KeyEntry", "GlassWave"]

    public static let modifiers: [String] = {
        var names = Set(PropKey.allCases.map { String(describing: $0) })
        names.formUnion(["padding", "frame", "font", "bold", "color", "fill", "border", "offset", "onTap", "onChange", "fillWidth", "fillHeight", "grow", "shadow", "cornerRadius", "opacity", "animation", "transition", "lineLimit", "lineBreak", "textAlign", "monospaced", "strikethrough", "underline", "hidden", "clip", "scale", "rotation", "accessibility", "priority", "disabled", "pressColor", "justify", "background", "foreground", "tint", "aspect", "glass", "letters", "body3d", "joint3d", "position", "size", "material", "castShadow", "receiveShadow", "visible", "move", "spin", "tag", "play", "stop", "speed", "time", "attach", "events", "mix", "ascii", "footIK", "lookAt", "springBones", "locomotion", "part", "hoverable", "sway", "meshes", "materialColors"])
        names.subtract(["binding", "condition", "items", "key", "onTap", "physics", "scene3d", "node3d", "panel3d", "maskContent"])
        names.insert("onTap")
        return names.sorted()
    }()

    public static let builtins: [String] = Builtin.allCases.filter { !$0.isInternal }.map { String(describing: $0) } + ["len", "tr", "where", "cubicBezier"] + lambdaFunctions.filter { Builtin.named($0) == nil }

    public static let lambdaFunctions: [String] = EachOp.allCases.map { $0 == .find ? "first" : String(describing: $0) } + ["find"]
}

extension LoomSyntax {
    static let camera2DLabels: Set<String> = ["smoothing", "deadZone", "lookAhead", "lookAheadSmoothing", "bounds", "zoom", "shake", "shakeDecay", "at"]
    static let tilemapViewLabels: Set<String> = ["draw", "collide", "layer", "collidesWith", "friction", "scale"]
    static let spriteViewLabels: Set<String> = ["clip", "flip", "speed", "playing", "scale"]
    static let fieldKinds: Set<String> = ["gravity", "wind", "magnet", "drag", "buoyancy", "vortex"]
    static let fieldLabels: Set<String> = ["center", "size", "radius", "vector", "strength", "mask"]
    static let scene3DLabels: Set<String> = ["camera", "background", "fog", "fogColor", "shadows", "paused", "idleFps", "exposure", "gravity", "seed", "fields", "timeScale", "tickHz", "layers", "tickBudget", "ascii", "vignette", "tiltShift", "shadowStrength", "shadowAmbient", "contactShadows", "hoverPaused", "frost", "gust", "wetness", "mist", "cloudShadows", "linear", "ticks", "tickFps"]
    static let body3DLabels = Set(["type", "shape", "density", "friction", "restitution", "bullet", "sensor", "events", "linearDamping", "angularDamping", "gravityScale", "fixedRotation", "velocity", "spin", "collide", "minVolume", "step", "slope", "jump", "vehicle", "drive", "engine", "brake", "steer", "hertz", "damping", "travel", "grip", "layer", "collidesWith", "mass", "inertia"]).union(deformableLabels)
    static let body3DTypes = bodyTypes.subtracting(["fluid", "particles", "platformer"]).union(["character", "vehicle", "wheel", "custom"])
    static let body3DShapes: Set<String> = ["box", "sphere", "capsule", "hull"]
    static let joint3DLabels: Set<String> = ["to", "kind", "at", "anchor", "axis", "lower", "upper", "motor", "force", "hertz", "damping", "min", "max", "length", "collide", "breakImpulse", "ratio", "pulleyAnchor"]
    static let joint3DKinds: Set<String> = ["ball", "hinge", "fixed", "slider", "distance", "spring", "weld", "prismatic", "revolute", "wheel", "rope", "motor", "mouse", "gear", "pulley"]
    static let physicsLabels: Set<String> = ["gravity", "bounds", "scale", "paused", "pauseAnimations", "substeps", "hz", "seed", "maxBodies", "inertia", "fields", "eventPairs", "camera", "world", "timeScale", "tickHz", "layers", "continuous"]
    static let deformableLabels: Set<String> = ["pressure", "compressibility", "stiffness", "particles", "tear", "pinned", "material", "category", "mask", "breakImpulse", "drag"]
    static let bodyTypes: Set<String> = ["dynamic", "static", "kinematic", "sensor", "breakable", "soft", "rope", "chain", "cloth", "fluid", "particles", "platformer", "custom"]
    static let physicsMaterials: Set<String> = ["rubber", "ice", "wood", "metal", "jelly"]
    static let bodyLabels = Set(["type", "shape", "density", "friction", "restitution", "bullet", "sensor", "fixedRotation", "linearDamping", "angularDamping", "gravityScale", "velocity", "spin", "drag", "radius", "events", "rolling", "collide", "oneWay", "minArea", "layer", "collidesWith"])
        .union(platformerLabels)
        .union(deformableLabels)
    static let platformerLabels: Set<String> = ["speed", "acceleration", "airControl", "jumpHeight", "coyote", "buffer", "slope", "airJumps", "keys", "snap", "fallGravity", "lowJumpGravity", "maxFall"]
    static let jointLabels: Set<String> = ["to", "kind", "at", "anchor", "length", "min", "max", "hertz", "damping", "lower", "upper", "motor", "torque", "axis", "collide", "links", "width", "color", "force", "ratio", "pulleyAnchor", "breakImpulse"]
    static let jointKinds: Set<String> = ["spring", "distance", "revolute", "weld", "rope", "prismatic", "wheel", "motor", "mouse", "pulley", "gear"]
    static let actionModifierNames = ["onTap", "onChange", "onMenu", "onLongPress", "onDoubleTap", "onMagnify", "onRotate", "onPress", "onScroll", "onLook", "onHover", "onDrag", "onSwipe", "onSwipeDrag", "onFocus", "onLink", "onTextAction", "onRemove", "onScrub", "onPage", "onDrop", "onDropHover", "onZoom", "onZoomOut", "reveal", "onReveal", "accessibilityAction", "onAccessibilityAction", "onAccessibilityPress", "onAppear", "onDisappear", "onFlight"]
}

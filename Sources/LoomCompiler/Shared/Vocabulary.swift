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
    static let body3DLabels = Set(["type", "shape", "density", "friction", "restitution", "bullet", "sensor", "events", "linearDamping", "angularDamping", "gravityScale", "fixedRotation", "velocity", "spin", "collide", "minVolume", "step", "slope", "jump", "vehicle", "drive", "engine", "brake", "steer", "hertz", "damping", "travel", "grip", "layer", "collidesWith", "mass", "inertia"]).union(deformableLabels)
    static let deformableLabels: Set<String> = ["pressure", "compressibility", "stiffness", "particles", "tear", "pinned", "material", "category", "mask", "breakImpulse", "drag"]
    static let actionModifierNames = ["onTap", "onChange", "onMenu", "onLongPress", "onDoubleTap", "onMagnify", "onRotate", "onPress", "onScroll", "onLook", "onHover", "onDrag", "onSwipe", "onSwipeDrag", "onFocus", "onLink", "onTextAction", "onRemove", "onScrub", "onPage", "onDrop", "onDropHover", "onZoom", "onZoomOut", "reveal", "onReveal", "accessibilityAction", "onAccessibilityAction", "onAccessibilityPress", "onAppear", "onDisappear", "onFlight"]
}

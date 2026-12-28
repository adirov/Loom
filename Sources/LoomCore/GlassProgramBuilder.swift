import Foundation

public struct GlassProgramFrame: Equatable, Sendable {
    public var originPixels: [Int]
    public var size: [Int]

    public init(originPixels: [Int], size: [Int]) {
        self.originPixels = originPixels
        self.size = size
    }

    public static func crop(_ plan: MetalGlassPlan) -> GlassProgramFrame {
        GlassProgramFrame(originPixels: plan.originPixels, size: [plan.width, plan.height])
    }

    public static func window(_ pixels: [Int]) -> GlassProgramFrame { GlassProgramFrame(originPixels: [0, 0], size: pixels) }
}

public struct GlassProgramMask {
    public var coverage: [UInt8]
    public var width: Int
    public var height: Int
    public var rect: CGRect

    public init(coverage: [UInt8], width: Int, height: Int, rect: CGRect) {
        self.coverage = coverage
        self.width = width
        self.height = height
        self.rect = rect
    }
}

public struct GlassProgramContent {
    public var rgba: [UInt8]
    public var width: Int
    public var height: Int
    public var rect: [Double]

    public init(rgba: [UInt8], width: Int, height: Int, rect: [Double]) {
        self.rgba = rgba
        self.width = width
        self.height = height
        self.rect = rect
    }
}

public struct GlassProgramOutline {
    public var steps: [MetalGlassPathSDF.Step]
    public var box: [Double]
    public var rect: [Double]
    public var coverage: ((Int, Int) -> [UInt8]?)?

    public init(steps: [MetalGlassPathSDF.Step], box: [Double], rect: [Double], coverage: ((Int, Int) -> [UInt8]?)? = nil) {
        self.steps = steps
        self.box = box
        self.rect = rect
        self.coverage = coverage
    }

    var localSteps: [MetalGlassPathSDF.Step] {
        func p(_ v: [Double]) -> [Double] { [v[0] - rect[0], rect[1] + rect[3] - v[1]] }
        return steps.map { step in
            switch step {
            case let .move(a): .move(p(a))
            case let .line(a): .line(p(a))
            case let .quad(a, b): .quad(p(a), p(b))
            case let .cubic(a, b, c): .cubic(p(a), p(b), p(c))
            case .close: .close
            }
        }
    }
}

public enum GlassProgramMember {
    case rounded(MetalGlassElement, rect: [Double])
    case path(GlassProgramOutline)

    public var rect: [Double] {
        switch self {
        case let .rounded(_, rect): rect
        case let .path(o): o.rect
        }
    }

    var box: [Double] {
        switch self {
        case let .rounded(e, _): e.frame
        case let .path(o): o.box
        }
    }
}

public enum GlassProgramShape {
    case analytic
    case path(GlassProgramOutline, dark: Bool)
    case group([GlassProgramMember], rect: [Double], smoothness: Double, clamp: Double)
}

public struct GlassProgramPress {
    public var state: MetalGlassPress.State
    public var frame: CGRect
    public var radius: Double
    public var dark: Bool
    public var highlight: MetalGlassVibrant?
    public var origin: CGPoint?
    public var stretch: CGSize?

    public init(state: MetalGlassPress.State, frame: CGRect, radius: Double, dark: Bool, highlight: MetalGlassVibrant? = nil) {
        self.state = state
        self.frame = frame
        self.radius = radius
        self.dark = dark
        self.highlight = highlight
    }
}

public struct GlassProgramParts: OptionSet, Sendable {
    public let rawValue: Int
    public static let body = GlassProgramParts(rawValue: 1)
    public static let fringe = GlassProgramParts(rawValue: 2)
    public static let rim = GlassProgramParts(rawValue: 4)
    public static let whole: GlassProgramParts = [.body, .fringe, .rim]

    public init(rawValue: Int) { self.rawValue = rawValue }
}

public struct GlassProgramGlass {
    public var plan: MetalGlassPlan
    public var shape: GlassProgramShape
    public var content: GlassProgramContent?
    public var foregroundAspect: Double?
    public var opacity: Double?
    public var press: [GlassProgramPress]
    public var parts: GlassProgramParts
    public var lit: [Int]?
    public var outlineBlur = 0.0

    public init(plan: MetalGlassPlan, shape: GlassProgramShape = .analytic, content: GlassProgramContent? = nil, foregroundAspect: Double? = nil,
                opacity: Double? = nil, press: [GlassProgramPress] = [], parts: GlassProgramParts = .whole) {
        self.plan = plan
        self.shape = shape
        self.content = content
        self.foregroundAspect = foregroundAspect
        self.opacity = opacity
        self.press = press
        self.parts = parts
    }
}

public final class GlassProgramBuilder {
    public let frame: GlassProgramFrame
    private let answers: Bool
    private var words: GlassProgramWords
    private var depth = 0
    private var failed = false

    public convenience init(frame: GlassProgramFrame) {
        self.init(frame: frame, answers: true)
    }

    init(frame: GlassProgramFrame, answers: Bool) {
        self.frame = frame
        self.answers = answers
        words = GlassProgramWords(frame: frame)
    }

    public var textures: [GlassProgramTexture] { finish()?.textures ?? [] }
    public var images: [GlassProgramImage] { finish()?.images ?? [] }
    public var steps: [GlassProgramStep] { finish()?.steps ?? [] }

    public func finish() -> GlassProgram? {
        guard case let .encoded(bytes) = result() else { return nil }
        return GlassProgram(decoding: bytes)
    }

    func result() -> GlassProgramDrawing.EncodeResult {
        if failed { return .invalid }
        if words.isEmpty { return .empty }
        guard let answer = words.build(), let state = answer.first else { return .invalid }
        switch state {
        case 0: return .empty
        case 1: return .encoded(Array(answer.dropFirst()))
        case 2: return .noProgram
        default: return .invalid
        }
    }

    private func settle() -> Bool {
        if !words.isSound { failed = true }
        guard !failed, answers, depth == 0 else { return !failed }
        switch result() {
        case .empty, .encoded: return true
        case .noProgram, .invalid:
            failed = true
            return false
        }
    }

    private func command(_ tag: UInt64, _ body: (inout GlassProgramWords) -> Void) -> Bool {
        words.command(tag)
        body(&words)
        return settle()
    }

    static func padded(_ v: [Float], _ count: Int) -> [Float] {
        var out = [Float](repeating: 0, count: count)
        for k in 0..<min(v.count, count) { out[k] = v[k].isNaN ? v[k] : min(max(v[k], -1e30), 1e30) }
        return out
    }

    @discardableResult
    public func glass(_ g: GlassProgramGlass, beforeRim: ((GlassProgramBuilder) -> Bool)? = nil) -> Bool {
        words.command(0)
        words.glass(g)
        let outer = words.openList()
        depth += 1
        if let beforeRim, !beforeRim(self) { failed = true }
        depth -= 1
        words.closeList(outer)
        return settle()
    }

    @discardableResult
    public func vibrant(_ v: MetalGlassVibrant, mask: GlassProgramMask? = nil, canvas: CGSize, scale: Double, gamma: Double) -> Bool {
        command(1) {
            $0.vibrant(v)
            $0.mask(mask)
            $0.canvas(canvas, scale: scale, gamma: gamma)
        }
    }

    @discardableResult
    public func lens(rect: CGRect, canvas: [Double], scale: Double, progress: Double, dark: Bool, drawsPill: Bool = true, followsTabs: Bool = false,
                     parts: GlassProgramParts = .whole, plan: MetalGlassPlan) -> Bool {
        command(3) {
            $0.rect(rect)
            $0.numbers(canvas)
            $0.number(scale)
            $0.number(progress)
            $0.flag(dark)
            $0.flag(drawsPill)
            $0.flag(followsTabs)
            $0.integer(parts.rawValue)
            $0.flag(true)
            $0.plan(plan)
        }
    }

    @discardableResult
    public func segmented(_ f: GlassProgramSegmented, plan: MetalGlassPlan, labels: [GlassProgramMask?]) -> Bool {
        command(6) {
            $0.integer(f.layout.advances.count)
            $0.numbers(f.layout.advances)
            switch f.layout.size {
            case .extraLarge: $0.integer(0)
            case .large: $0.integer(1)
            case .regular: $0.integer(2)
            }
            $0.lensState(f.state)
            $0.flag(f.dark)
            $0.flag(f.key)
            $0.point(f.origin)
            $0.flag(true)
            $0.plan(plan)
            $0.integer(labels.count)
            for label in labels { $0.mask(label) }
        }
    }

    public func tabHighlight(_ f: GlassProgramTabs, opacity: Double, gamma: Double) -> Bool {
        tabs(f, gamma: gamma, plan: nil) { $0.word(0); $0.number(opacity) }
    }

    public func tabBackdrop(_ f: GlassProgramTabs, plan: MetalGlassPlan) -> Bool { tabs(f, plan: plan) { $0.word(1) } }

    public func tabGlass(_ f: GlassProgramTabs, plan: MetalGlassPlan) -> Bool { tabs(f, plan: plan) { $0.word(2) } }

    public func tabContent(_ f: GlassProgramTabs, bend: Int, plan: MetalGlassPlan) -> Bool { tabs(f, plan: plan) { $0.word(3); $0.integer(bend) } }

    public func tabEdge(_ f: GlassProgramTabs, plan: MetalGlassPlan) -> Bool { tabs(f, plan: plan) { $0.word(4) } }

    private func tabs(_ f: GlassProgramTabs, gamma: Double = 2.2, plan: MetalGlassPlan?, layer: (inout GlassProgramWords) -> Void) -> Bool {
        command(4) {
            $0.rect(f.tabs.rect)
            $0.size(f.tabs.size)
            $0.number(f.tabs.optics)
            $0.number(f.tabs.progress)
            $0.flag(f.dark)
            $0.numbers(f.canvas)
            $0.number(f.scale)
            $0.number(gamma)
            layer(&$0)
            $0.flag(plan != nil)
            if let plan { $0.plan(plan) }
        }
    }

    public func tabInk(_ matrix: [Double], over area: CGRect, press: GlassProgramPress?, canvas: CGSize, scale: Double, gamma: Double) -> Bool {
        command(5) {
            $0.numbers(matrix)
            $0.rect(area)
            $0.flag(press != nil)
            if let press { $0.press(press) }
            $0.canvas(canvas, scale: scale, gamma: gamma)
        }
    }

    func warmUp() {
        _ = command(7) { _ in }
    }

    public static func lensPlan(rect: CGRect, canvas: [Double], scale: Double) -> MetalGlassPlan? {
        guard var lens = MetalGlassControlScenes.lens(frame: rect, canvas: canvas, scale: scale) else { return nil }
        lens.renderOptions.targetGamma = 2.2
        return MetalGlassPlan(scene: lens, pad: GlassProgramSegmented.lensPad)
    }
}

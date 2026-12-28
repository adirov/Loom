import CLoomBridge
import LoomGeometry

public struct LoomScrollRequest: Equatable, Sendable {
    public enum Target: Equatable, Sendable {
        case anchor(String, offset: CGFloat), reveal(gap: CGFloat), offset(CGFloat), by(CGFloat)
    }

    public let id: String, target: Target, animated: Bool

    public init(id: String, target: Target, animated: Bool) {
        (self.id, self.target, self.animated) = (id, target, animated)
    }

    package func enqueue(_ jump: (String, UInt8, String, CGFloat, Bool) -> Bool) -> Bool {
        switch target {
        case let .anchor(name, offset): jump(id, 0, name, offset, animated)
        case let .reveal(gap): jump(id, 1, "", gap, animated)
        case let .offset(y): jump(id, 2, "", y, animated)
        case let .by(dy): jump(id, 3, "", dy, animated)
        }
    }

    public static let actions: [String: ([Value]) -> LoomScrollRequest?] = [
        "scroll.to": parseScrollTo, "scroll.by": parseScrollBy,
        "scroll.toOffset": parseScrollToOffset, "scroll.reveal": parseScrollReveal
    ]

    private static func parse(_ args: [Value], target: (Value?) -> Target?) -> LoomScrollRequest? {
        guard let id = args.first?.asString, let aim = target(args.dropFirst().first) else { return nil }
        return .init(id: id, target: aim, animated: args.dropFirst(2).first?.isTruthy ?? true)
    }
    public static func parseScrollTo(_ args: [Value]) -> LoomScrollRequest? {
        let offset = args.dropFirst(3).first?.asDouble ?? 0
        return parse(args) { .anchor($0?.asString ?? "", offset: offset.isFinite ? CGFloat(offset) : 0) }
    }
    public static func parseScrollBy(_ args: [Value]) -> LoomScrollRequest? { parse(args) { $0?.asDouble.flatMap { $0.isFinite ? .by(CGFloat($0)) : nil } } }
    public static func parseScrollToOffset(_ args: [Value]) -> LoomScrollRequest? { parse(args) { $0?.asDouble.flatMap { $0.isFinite ? .offset(CGFloat($0)) : nil } } }
    public static func parseScrollReveal(_ args: [Value]) -> LoomScrollRequest? {
        parse(args) { let gap = $0?.asDouble ?? 0; return .reveal(gap: gap.isFinite ? CGFloat(gap) : 0) }
    }
}

extension LoomControlRect {
    package init(_ rect: CGRect) { self.init(x: rect.minX, y: rect.minY, width: rect.width, height: rect.height) }
}

public enum LoomScrollTargeting {
    private static func code(_ anchor: String) -> UInt32 { loom_scroll_anchor(Array(anchor.utf8.prefix(9)), anchor.utf8.prefix(9).count) }

    public static func clampedOffset(_ offset: CGFloat, contentLength: CGFloat, viewportLength: CGFloat) -> CGFloat {
        loom_scroll_offset(offset, contentLength, viewportLength)
    }

    public static func isEndAnchor(_ anchor: String) -> Bool { code(anchor) == 3 }

    public static func revealRowOffset(rowFrame: CGRect, viewportFrame: CGRect, scrollOffsetY: CGFloat, insetTop: CGFloat, insetBottom: CGFloat, gap: CGFloat) -> CGFloat? {
        let y = loom_scroll_reveal(.init(rowFrame), .init(viewportFrame), scrollOffsetY, insetTop, insetBottom, gap)
        return y.isNaN ? nil : y
    }

    public static func elementTargetOffset(elementFrame: CGRect, viewportFrame: CGRect, scrollOffset: CGPoint, viewportSize: CGSize,
                                           insetTop: CGFloat, insetBottom: CGFloat, horizontal: Bool, rightToLeft: Bool, isPager: Bool,
                                           anchor: String, offset: CGFloat) -> CGFloat? {
        let content = LoomControlRect(x: scrollOffset.x, y: scrollOffset.y, width: viewportSize.width, height: viewportSize.height)
        let value = loom_scroll_target(.init(elementFrame), .init(viewportFrame), content, insetTop, insetBottom, horizontal, rightToLeft, isPager, code(anchor), offset)
        return value.isNaN ? nil : value
    }
}

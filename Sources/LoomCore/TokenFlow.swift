import CLoomBridge
import Foundation

public enum LoomTokenFlow {
    public static let spacing = CGPoint(x: 5, y: 4)
    public static let tokenHeight: CGFloat = 22
    public static let tokenChrome: CGFloat = 34
    public static let titleInset: CGFloat = 9
    public static let clearInset: CGFloat = 8
    public static let minimumInputWidth: CGFloat = 80
    public static let minimumHeight: CGFloat = 30
    public static let maximumHeight: CGFloat = 108

    public static func layout<Widths: Collection>(widths: Widths, width: CGFloat, heightOnly: Bool = false)
        -> (origins: [CGPoint], end: CGPoint, contentHeight: CGFloat) where Widths.Element == CGFloat {
        var point = spacing, height = minimumHeight
        var origins: [CGPoint] = []
        if !heightOnly { origins.reserveCapacity(widths.count) }
        var iterator = widths.makeIterator()
        var next = iterator.next()
        while let w = next {
            if !heightOnly { origins.append(point) }
            next = iterator.next()
            let step = loom_token_advance(point.x, point.y, w, Double(next ?? 0), next != nil, width)
            point = CGPoint(x: step.x, y: step.y)
            height = CGFloat(step.height)
            if heightOnly && height >= maximumHeight { break }
        }
        return (origins, point, height)
    }

    public static func read(_ value: Value) -> [(id: Int, title: String)] {
        (value.asList ?? []).enumerated().map { index, item in
            guard case let .record(record) = item else { return (index, item.text) }
            return (record["id"]?.asInt ?? index, record["title"]?.text ?? record["name"]?.text ?? "")
        }
    }

    public static func token(title: CGSize, clear: CGSize, rasterized: Bool = true) -> (size: CGSize, title: CGRect, clear: CGRect) {
        let size = CGSize(width: title.width + tokenChrome, height: tokenHeight)
        let clearY = (tokenHeight - clear.height) / 2
        return (size,
                CGRect(x: titleInset, y: ((tokenHeight - title.height) / 2).rounded() - (rasterized ? 1 : 0), width: title.width, height: title.height),
                CGRect(x: size.width - clearInset - clear.width, y: rasterized ? clearY.rounded() : clearY, width: clear.width, height: clear.height))
    }

    public static func input(at end: CGPoint, width: CGFloat) -> (editor: CGRect, placeholder: CGPoint) {
        (CGRect(x: end.x, y: end.y + 3, width: width - end.x - spacing.x, height: 16), CGPoint(x: end.x + 6, y: end.y + 3))
    }

    public static func clip(of editor: CGRect, in size: CGSize) -> CGRect? {
        let visible = CGRect(origin: .zero, size: size)
        guard !visible.contains(editor), !editor.isEmpty else { return nil }
        return visible.offsetBy(dx: -editor.minX, dy: -editor.minY).intersection(CGRect(origin: .zero, size: editor.size))
    }

    public static func knob(content: CGFloat, visible: CGSize, offset: CGFloat) -> CGRect? {
        let knob = loom_token_knob(.init(offset: offset, content: content, width: visible.width, height: visible.height))
        return knob.width == 0 ? nil : knob.tokenRect
    }
}

extension LoomControlRect {
    package var tokenRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public struct LoomTokenHit<Token> {
    public let token: Token
    public let onClear: Bool

    public init?(at point: CGPoint, in tokens: [Token], frame: (Token) -> CGRect, clear: (Token) -> CGRect,
                 clearIsLocal: Bool = true, active: (Token) -> Bool = { _ in true }) {
        guard let token = tokens.last(where: { frame($0).contains(point) && active($0) }) else { return nil }
        let origin = frame(token).origin
        self.token = token
        onClear = clear(token).contains(clearIsLocal ? CGPoint(x: point.x - origin.x, y: point.y - origin.y) : point)
    }
}

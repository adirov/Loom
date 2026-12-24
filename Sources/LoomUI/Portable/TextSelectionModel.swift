import Foundation
import LoomCore

enum LoomTextSelectionRules {
    static let none = NSRange(location: NSNotFound, length: 0)

    static func holds(_ range: NSRange, length: Int) -> Bool {
        range.location >= 0 && range.location <= length && range.length >= 0 && range.length <= length - range.location
    }

    static func extended(_ range: NSRange, to index: Int) -> NSRange {
        if index >= 0, index < range.location { return NSRange(location: index, length: NSMaxRange(range) - index) }
        return index > NSMaxRange(range) ? NSRange(location: range.location, length: index - range.location) : range
    }

    static func isStillPressed(from down: CGPoint, to point: CGPoint) -> Bool {
        abs(ceil(down.x) - ceil(point.x)) <= 1 && abs(ceil(down.y) - point.y.rounded()) <= 1
    }

    static func origin(of text: CGSize, in e: Element) -> CGPoint {
        let inset = e.style.padding
        let content = CGRect(x: inset.leading, y: inset.top, width: e.frame.width - inset.horizontal, height: e.frame.height - inset.vertical)
        return origin(of: text, in: content, align: e.style.textAlign)
    }

    static func origin(of text: CGSize, in content: CGRect, align: Align) -> CGPoint {
        let free = content.width - text.width
        let x = align == .center ? (free / 2).rounded() : align == .end ? free : 0
        return CGPoint(x: content.minX + max(0, x), y: content.minY + max(0, ((content.height - text.height) / 2).rounded()))
    }
}

public struct LoomHostedTextSelection {
    public let hasSelection: () -> Bool
    public let copy: () -> Void
    public let clear: () -> Void

    public init(hasSelection: @escaping () -> Bool, copy: @escaping () -> Void, clear: @escaping () -> Void) {
        self.hasSelection = hasSelection
        self.copy = copy
        self.clear = clear
    }
}

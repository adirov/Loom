import CLoomBridge
import Foundation
import LoomCore

enum LoomTextSelectionRules {
    static let none = NSRange(location: NSNotFound, length: 0)

    static func holds(_ range: NSRange, length: Int) -> Bool {
        LoomShownTextSelection.holds(range, length: length)
    }

    static func isStillPressed(from down: CGPoint, to point: CGPoint) -> Bool {
        if loomRustControls { return loom_shown_pressed(down.x, down.y, point.x, point.y) }
        return abs(ceil(down.x) - ceil(point.x)) <= 1 && abs(ceil(down.y) - point.y.rounded()) <= 1
    }

    static func origin(of text: CGSize, in content: CGRect, align: Align) -> CGPoint {
        if loomRustControls {
            let origin = loom_shown_origin(.init(content), text.width, text.height, align == .center, align == .end)
            return CGPoint(x: origin.x, y: origin.y)
        }
        let free = content.width - text.width
        let x = align == .center ? (free / 2).rounded() : align == .end ? free : 0
        return CGPoint(x: content.minX + max(0, x), y: content.minY + max(0, ((content.height - text.height) / 2).rounded()))
    }
}

public struct LoomHostedTextSelection {
    public let hasSelection: () -> Bool
    public let copy: () -> Void, clear: () -> Void

    public init(hasSelection: @escaping () -> Bool, copy: @escaping () -> Void, clear: @escaping () -> Void) {
        (self.hasSelection, self.copy, self.clear) = (hasSelection, copy, clear)
    }
}

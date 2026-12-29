import CLoomBridge
import Foundation
import LoomCore

enum LoomTextSelectionRules {
    static let none = NSRange(location: NSNotFound, length: 0)

    static func holds(_ range: NSRange, length: Int) -> Bool {
        LoomShownTextSelection.holds(range, length: length)
    }

    static func isStillPressed(from down: CGPoint, to point: CGPoint) -> Bool {
        loom_shown_pressed(down.x, down.y, point.x, point.y)
    }

    static func origin(of text: CGSize, in content: CGRect, align: Align) -> CGPoint {
        let origin = loom_shown_origin(.init(content), text.width, text.height, align == .center, align == .end)
        return CGPoint(x: origin.x, y: origin.y)
    }
}

public struct LoomHostedTextSelection {
    public let hasSelection: () -> Bool
    public let copy: () -> Void, clear: () -> Void

    public init(hasSelection: @escaping () -> Bool, copy: @escaping () -> Void, clear: @escaping () -> Void) {
        (self.hasSelection, self.copy, self.clear) = (hasSelection, copy, clear)
    }
}

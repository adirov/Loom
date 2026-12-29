import CLoomBridge
import Foundation
import LoomCore

struct LoomTokenCaret: Equatable {
    private var selectsForward = false

    mutating func moved(from previous: NSRange?, to selection: NSRange) {
        selectsForward = loom_token_forward(previous?.location ?? -1, selection.location)
    }

    func character(in selection: NSRange, focused: Bool, length: Int) -> NSRange {
        let range = loom_token_character(selectsForward, selection.location, selection.length, focused, length)
        return NSRange(location: range.location, length: range.length)
    }

    static func lineWidth(text: CGFloat, visible width: CGFloat, padding: CGFloat) -> CGFloat {
        loom_token_line(text, width, padding)
    }

    static func offset(showing character: CGRect, padding: CGFloat, from offset: CGFloat, visible width: CGFloat, line: CGFloat) -> CGFloat {
        loom_token_offset(.init(character), padding, offset, width, line)
    }
}

enum LoomTokenInk: UInt8 {
    case accent, accentSelected, failed, failedSelected

    init(selected: Bool, failed: Bool) {
        self = Self(rawValue: loom_token_ink(selected, failed)) ?? .accent
    }

    static func lighter(_ component: CGFloat) -> CGFloat { loom_token_lighter(component) }
}

import CLoomHost
import Foundation
import LoomCore

final class TextDrag {
    private static let labelLength = 60
    private static let edge: CGFloat = 12

    let source: Field
    let pressed: FieldSpot
    let text: String
    let label: String
    private let edit: LoomTextEdit
    var isActive = false
    private(set) var pointer: CGPoint
    private var offer = LoomTextDropOffer()
    private var isOverItself = false
    private(set) var target: (field: Field, spot: FieldSpot)?
    var cancelScroll: () -> Void = {}

    init(_ source: Field, _ pressed: FieldSpot, from start: CGPoint) {
        (self.source, self.pressed, edit, text) = (source, pressed, source.edit, source.edit.selected)
        pointer = start
        let line = LoomSingleLine.flattened(text)
        label = line.count > Self.labelLength ? line.prefix(Self.labelLength) + "\u{2026}" : line
    }

    var cursor: UInt32 {
        guard let target else { return UInt32(isOverItself ? LOOM_CURSOR_ARROW : LOOM_CURSOR_NOT_ALLOWED) }
        return UInt32(moved(in: target.field) == nil ? LOOM_CURSOR_DRAG_COPY : LOOM_CURSOR_ARROW)
    }

    func isCurrent(with focused: Field?) -> Bool {
        source === focused && source.edit == edit
    }

    func leave(at p: CGPoint, modifiers: LoomModifierFlags) {
        cancelScroll()
        (pointer, offer, isOverItself, target) = (p, LoomTextDropOffer(local: modifiers), false, nil)
    }

    func aim(at spot: FieldSpot, in field: Field) {
        isOverItself = field === source && LoomTextDrop.isInside(spot.offset, dragged: NSRange(edit.selection))
        target = isOverItself ? nil : (field, spot)
    }

    func moved(in field: Field) -> Range<Int>? {
        LoomTextDrop.action(offer: offer, fromSelf: field === source) == .move ? edit.selection : nil
    }

    static func pull(_ p: CGPoint, in area: CGRect) -> CGPoint {
        func distance(_ at: CGFloat, _ low: CGFloat, _ high: CGFloat) -> CGFloat {
            let zone = min(edge, (high - low) / 4)
            return at < low + zone ? at - low - zone : max(0, at - high + zone)
        }
        return CGPoint(x: distance(p.x, area.minX, area.maxX), y: distance(p.y, area.minY, area.maxY))
    }
}

import Foundation
import LoomCore

struct LoomSnapshotRequest {
    let ids: [String]
    let padding: CGFloat

    init?(_ value: Value) {
        let source: Value
        if case let .record(record) = value {
            source = record["ids"] ?? .null
            padding = CGFloat(max(0, record["padding"]?.asDouble ?? 0))
        } else {
            source = value
            padding = 0
        }
        switch source {
        case let .list(items): ids = items.compactMap(\.asString)
        case let .string(id): ids = [id]
        default: return nil
        }
        if ids.isEmpty { return nil }
    }

    static func allows(_ element: Element, for media: Element) -> Bool {
        LoomElementTexture.permits(element, for: media)
    }

    func area(covering frames: [CGRect]) -> CGRect {
        frames.reduce(CGRect.null) { $0.union($1) }.insetBy(dx: -padding, dy: -padding)
    }
}

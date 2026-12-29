import Foundation
import LoomCore

struct LoomSnapshotRequest {
    let ids: [String]
    let padding: CGFloat

    init?(_ value: Value) {
        let record: LoomRecord? = if case let .record(fields) = value { fields } else { nil }
        padding = CGFloat(max(0, record?["padding"]?.asDouble ?? 0))
        switch record?["ids"] ?? value {
        case let .list(items): ids = items.compactMap(\.asString)
        case let .string(id): ids = [id]
        default: return nil
        }
        if ids.isEmpty { return nil }
    }

    func area(covering frames: [CGRect]) -> CGRect {
        frames.reduce(CGRect.null) { $0.union($1) }.insetBy(dx: -padding, dy: -padding)
    }
}

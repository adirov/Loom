import Foundation

public struct LoomTableSizing {
    private let minimum: CGFloat
    private let step: CGFloat
    public let initialSize: CGSize

    public init(_ metadata: LoomRecord) {
        minimum = metadata.dimension("minimumHeight")
        step = metadata.dimension("heightStep")
        initialSize = CGSize(width: metadata.dimension("initialWidth"), height: metadata.dimension("initialHeight"))
    }

    public func height(_ measured: CGFloat) -> CGFloat {
        guard measured.isFinite else { return minimum }
        let aligned = step > 0 ? ceil(measured / step) * step : measured
        return aligned.isFinite ? max(aligned, minimum) : minimum
    }

    public func bounds(_ size: CGSize) -> CGRect {
        CGRect(origin: .zero, size: size.width >= minimum && size.height >= minimum ? size : initialSize)
    }
}

public enum LoomTableRow {
    public static let hostedShape = LoomShape.of(sorted: ["h", "k"])
    public static let revisionShape = LoomShape.of(sorted: ["h", "ins", "k", "r", "upd"])
    public static let spacerShape = LoomShape.of(sorted: ["h", "k", "spacer"])
    private static let keyUnit = 1 << 32

    public static func hosted(height: CGFloat, key: Int) -> Value {
        .record(LoomRecord(shape: hostedShape, values: [.double(height), .int(key)]))
    }

    public static func spacer(height: CGFloat, key: Int) -> Value {
        .record(LoomRecord(shape: spacerShape, values: [.double(height), .int(key), .bool(true)]))
    }

    public static func row(height: CGFloat, key: Int, revision: Int, insert: Int = 0, transition: Value = .null) -> Value {
        .record(LoomRecord(shape: revisionShape, values: [.double(height), .int(insert), .int(key), .int(revision), transition]))
    }

    public static func compact(height: CGFloat, key: Int, revision: Int) -> Value {
        guard key > 0, key < keyUnit, let points = Int(exactly: height), points > 0, points < (1 << 21) else {
            return row(height: height, key: key, revision: revision)
        }
        return .int(points * keyUnit + key)
    }

    public static func height(_ item: Value) -> CGFloat? {
        if case let .int(packed) = item, packed >= keyUnit {
            return CGFloat(packed / keyUnit)
        }
        guard case let .record(record) = item, record.shape === revisionShape || record.shape === spacerShape else { return nil }
        return record.values[0].asFiniteDouble.map { CGFloat($0) }
    }

    public static func identity(_ item: Value) -> (height: CGFloat, key: Int, revision: Int)? {
        guard let height = height(item) else { return nil }
        if case let .int(packed) = item { return (height, packed % keyUnit, 0) }
        guard case let .record(record) = item, record.shape === revisionShape,
              case let .int(key) = record.values[2], case let .int(revision) = record.values[3] else { return nil }
        return (height, key, revision)
    }

    public static func insertion(_ item: Value) -> Int {
        guard case let .record(record) = item, record.shape === revisionShape, case let .int(insert) = record.values[1] else { return 0 }
        return insert
    }

    public static func hasTransition(_ item: Value) -> Bool {
        guard case let .record(record) = item, record.shape === revisionShape else { return false }
        switch record.values[4] {
        case .record, .bool(true): return true
        default: return false
        }
    }
}

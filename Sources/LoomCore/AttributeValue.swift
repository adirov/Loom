import Foundation

open class LoomAttributeValue: NSObject {
    #if !canImport(ObjectiveC)
    public let foundationTypeBits: UInt = 1 << 8
    #endif
}

public extension LoomAttributeValue {
    static func stored(_ value: Any) -> Any {
        #if canImport(ObjectiveC)
        return value
        #else
        return value is String || value is LoomAttributeValue ? value : NSArray(object: value)
        #endif
    }

    static func restored(_ value: Any) -> Any {
        #if canImport(ObjectiveC)
        return value
        #else
        guard let box = value as? NSArray, box.count == 1 else { return value }
        return box[0]
        #endif
    }
}

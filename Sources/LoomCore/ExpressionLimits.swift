public enum VM {
    public static let stackLimit = 256
    public static let stepLimit = 100_000
    public static let collectionLimit = 100_000
    public static let callDepthLimit = 32
    public static let tailDepthLimit = 96
    static let tailDepthUnit = 128
    public static let stringLimit = 1 << 20

    static func string(_ s: String) -> Value { s.utf8.count <= stringLimit ? .string(s) : .null }
}

package final class VMStack {
    #if LOOM_NO_SWIFT_ENGINE
    var expressions: [Expr] = []
    #else
    var held = VMValues(capacity: 64)
    #endif
    package init() {}
}

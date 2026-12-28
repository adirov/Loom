public enum VM {
    public static let stackLimit = 256
    public static let stepLimit = 100_000
    public static let collectionLimit = 100_000
    public static let callDepthLimit = 32
    public static let tailDepthLimit = 96
    public static let stringLimit = 1 << 20

    static func string(_ s: String) -> Value { s.utf8.count <= stringLimit ? .string(s) : .null }
}

package final class VMStack {
    var expressions: [Expr] = []
    package init() {}
}

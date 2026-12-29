#if LOOM_PORTABLE
public struct LoomFrameInfo: Sendable {
    public let width, height, frames, rate: Int
    public let tintable: Bool

    public init(width: Int, height: Int, frames: Int, rate: Int, tintable: Bool = false) {
        (self.width, self.height, self.frames, self.rate, self.tintable) = (width, height, frames, rate, tintable)
    }
}

public struct LoomFrameBytes: Sendable {
    public let rowBytes: Int
    public let data: [UInt8]

    public init(rowBytes: Int, data: [UInt8]) {
        (self.rowBytes, self.data) = (rowBytes, data)
    }
}

public protocol LoomFrameSource: AnyObject {
    func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void)
    func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void)
    func close(_ key: String)
}

public enum LoomFrames {
    public static var source: LoomFrameSource?
}
#endif

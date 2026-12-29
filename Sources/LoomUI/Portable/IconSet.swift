@_exported import class LoomCore.LoomIconCatalog
import Foundation
import LoomCore

public final class LoomIconSet: LoomIconCatalog {
    public struct FormatError: Error, CustomStringConvertible {
        public let description: String
    }

    private let makeImage: (LoomVector) -> LoomImage?
    private let lock = NSLock()
    private var images: [String: LoomImage] = [:]

    init(table: LoomVectorTable, makeImage: @escaping (LoomVector) -> LoomImage?) {
        self.makeImage = makeImage
        super.init(table: table)
    }

    public override convenience init(table: LoomVectorTable) {
        self.init(table: table, makeImage: LoomImage.iconFactory())
    }

    public convenience init(bytes: [UInt8]) throws {
        self.init(table: try Self.read(bytes, limitError: FormatError.init))
    }

    public func image(named name: String) -> LoomImage? {
        lock.lock()
        defer { lock.unlock() }
        if let hit = images[name] { return hit }
        guard let vector = table.vector(named: name), let image = makeImage(vector) else { return nil }
        images[name] = image
        return image
    }

    public var cachedImages: Int {
        lock.lock()
        defer { lock.unlock() }
        return images.count
    }
}

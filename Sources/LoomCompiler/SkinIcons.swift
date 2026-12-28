import Foundation
import LoomCore

public enum LoomSkinIcons {
    public struct Limits: Equatable {
        public var count: Int, sourceBytes: Int, side: ClosedRange<Float>
        public var vector: VectorLimits

        public init(count: Int, sourceBytes: Int, side: ClosedRange<Float> = 1...128, vector: VectorLimits = .skinIcon) {
            (self.count, self.sourceBytes, self.side) = (count, sourceBytes, side)
            self.vector = vector
        }
    }

    public struct Layer {
        public var id: String, official: Bool, icons: [String: String]

        public init(id: String, official: Bool, icons: [String: String]) {
            (self.id, self.official, self.icons) = (id, official, icons)
        }
    }

    public struct Result {
        public var table: [UInt8]?
        public var names: [String]
        public var failures: [String: String]
    }

    public struct Failure: Error, CustomStringConvertible {
        public let description: String

        public init(_ description: String) {
            self.description = description
        }
    }

    public static let imported = Limits(count: 64, sourceBytes: 512 << 10)
    public static let official = Limits(count: LoomVectorTable.maxIconSetEntries, sourceBytes: 1536 << 10)
    public static let failurePrefix = "icon."

    public static func compile(_ layers: [Layer]) throws -> Result {
        var vectors: [String: LoomVector] = [:]
        var failures: [String: String] = [:]
        for layer in layers {
            let limits = layer.official ? official : imported
            guard layer.icons.count <= limits.count else {
                throw Failure("Use at most \(limits.count) icons in \(layer.id.prefix(64)).")
            }
            guard layer.icons.values.reduce(0, { $0 + $1.utf8.count }) <= limits.sourceBytes else {
                throw Failure("Keep the icons of \(layer.id.prefix(64)) under \(limits.sourceBytes >> 10) KiB of SVG.")
            }
            if let name = layer.icons.keys.first(where: { !LoomVectorTable.isValidName($0) }) {
                throw Failure("Rename icon \(name.prefix(64)) to an app icon name: letters, digits, _, - and . only.")
            }
            for (name, source) in layer.icons.sorted(by: { $0.key < $1.key }) {
                do {
                    vectors[name] = try vector(source, limits: limits)
                    failures[failurePrefix + name] = nil
                } catch {
                    failures[failurePrefix + name] = String(String(describing: error).prefix(512))
                }
            }
        }
        guard !vectors.isEmpty else { return Result(table: nil, names: [], failures: failures) }
        guard vectors.count <= LoomVectorTable.maxIconSetEntries else { throw Failure("Use at most \(LoomVectorTable.maxIconSetEntries) icons in the skin and its parents together.") }
        let table = try LoomVectorTable.encode(vectors.map { LoomVectorTable.Entry(name: $0.key, vector: $0.value) })
        guard table.count <= LoomVectorTable.maxIconSetBytes else { throw Failure("Simplify the icons: their vectors exceed \(LoomVectorTable.maxIconSetBytes >> 20) MiB.") }
        return Result(table: table, names: vectors.keys.sorted(), failures: failures)
    }

    public static func vector(_ source: String, limits: Limits = imported) throws -> LoomVector {
        guard !source.utf8.contains(0) else { throw Failure("Remove binary data from the SVG.") }
        guard source.utf8.count <= limits.vector.maxSourceBytes else {
            throw Failure("Keep each icon under \(limits.vector.maxSourceBytes >> 10) KiB of SVG.")
        }
        let vector = try LoomSVG.compile(source, limits: limits.vector).vector
        guard limits.side.contains(vector.content.width), limits.side.contains(vector.content.height) else {
            throw Failure("Give the icon a width and height of \(Int(limits.side.lowerBound)) to \(Int(limits.side.upperBound)) points.")
        }
        return vector
    }
}

import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public struct SVGError: Error, CustomStringConvertible {
    public let message: String
    public var description: String { "svg: \(message)" }
}

public enum LoomSVG {
    public static func compile(_ source: String, limits: VectorLimits = .app) throws -> (vector: LoomVector, warnings: [String]) {
        var steps = 0
        return try compile(source, limits: limits, steps: &steps)
    }

    static func compile(_ source: String, limits: VectorLimits, steps: inout Int) throws -> (vector: LoomVector, warnings: [String]) {
        let bytes = Array(source.utf8)
        let numbers = [limits.maxNodes, limits.maxPoints, limits.maxStops, limits.maxDepth, limits.maxGradients, limits.maxClips, limits.maxDash, limits.maxSourceBytes, limits.maxUseDepth].map { UInt64(clamping: $0) }
        do {
            var reply = Reply(try loom_svg_compile(bytes, bytes.count, numbers, numbers.count).bytes())
            let drawn = try reply.byte() == 0
            steps += try Int(clamping: reply.number())
            guard drawn else { throw SVGError(message: try reply.text()) }
            let (vector, end) = try reply.decode(limits)
            guard end == reply.at else { throw LoomBridgeError.failed }
            return (vector, try (0 ..< reply.number()).map { _ in try reply.text() })
        } catch let error as SVGError {
            throw error
        } catch {
            throw SVGError(message: "the picture could not be read")
        }
    }

    private struct Reply {
        let bytes: [UInt8]
        var at = 0

        init(_ bytes: [UInt8]) { self.bytes = bytes }

        mutating func byte() throws -> UInt8 {
            guard at < bytes.count else { throw LoomBridgeError.failed }
            defer { at += 1 }
            return bytes[at]
        }

        mutating func number() throws -> UInt64 {
            guard bytes.count - at >= 8 else { throw LoomBridgeError.failed }
            defer { at += 8 }
            return (0 ..< 8).reduce(0) { $0 | UInt64(bytes[at + $1]) << (8 * UInt64($1)) }
        }

        mutating func block() throws -> [UInt8] {
            let length = try number()
            guard length <= UInt64(bytes.count - at) else { throw LoomBridgeError.failed }
            defer { at += Int(length) }
            return Array(bytes[at ..< at + Int(length)])
        }

        mutating func text() throws -> String { String(decoding: try block(), as: UTF8.self) }

        mutating func decode(_ limits: VectorLimits) throws -> (LoomVector, Int) {
            let length = try number()
            guard length <= UInt64(bytes.count - at) else { throw LoomBridgeError.failed }
            defer { at += Int(length) }
            return try LoomVector.decode(bytes, from: at, limits: limits, checked: false)
        }
    }

    public static func isSafeResourceName(_ name: String) -> Bool {
        !name.isEmpty && name.count <= 256 && !name.hasPrefix("/") && !name.contains("..") && !name.contains("\\") && !name.contains(":")
    }

    public static func fileResolver(base: URL) -> (String) -> String? {
        { name in
            guard isSafeResourceName(name) else { return nil }
            return try? String(contentsOf: base.appendingPathComponent(name), encoding: .utf8)
        }
    }
}

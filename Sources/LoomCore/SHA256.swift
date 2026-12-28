import LoomWireBytes

package enum LoomSHA256 {
    package static let digestLength = LoomWireSHA256.digestLength
    package typealias Hasher = LoomWireSHA256.Hasher

    package static func hmac(key: [UInt8], message: [UInt8]) -> [UInt8] {
        LoomWireSHA256.hmac(key: key, message: message)
    }

    package static func digest(_ message: [UInt8]) -> [UInt8] {
        LoomWireSHA256.digest(message)
    }

    package static func digest<C: Collection>(_ message: C) -> [UInt8] where C.Element == UInt8 {
        LoomWireSHA256.digest(message)
    }
}

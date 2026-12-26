import Foundation

public enum LoomSystem {
    case mac, linux, windows

    #if os(Windows)
    public static let current = windows
    #elseif canImport(Darwin)
    public static let current = mac
    #else
    public static let current = linux
    #endif
}

public enum LoomPlatform {
    public static let untrustedContentUnavailable = "plugins and widgets need macOS 10.15 or later"

    public static let supportsUntrustedContent: Bool = {
        if #available(macOS 10.15, *) { return true }
        return false
    }()

    public static func allows(_ trust: LoomTrust) -> Bool {
        trust == .app || supportsUntrustedContent
    }
}

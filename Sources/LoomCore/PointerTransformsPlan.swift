import Foundation

public enum LoomPointerTransformsPlan {
    public static let maxColors = 4096

    public static func validColorListCount(_ count: Int) -> Bool {
        count > 0 && count <= maxColors
    }

    public static func shouldReuseBinding(sameSpecification: Bool, sameReference: @autoclosure () -> Bool) -> Bool {
        sameSpecification && sameReference()
    }

    public static func shouldRestoreBackground(hadColors: Bool) -> Bool {
        hadColors
    }

    public static func shouldClearBackground(hadColors: Bool, hasColors: Bool) -> Bool {
        hadColors && !hasColors
    }
}

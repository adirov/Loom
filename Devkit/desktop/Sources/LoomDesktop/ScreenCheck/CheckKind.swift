#if LOOM_CAPTURE
import Foundation
import LoomCore
@_spi(LoomDesktop) import LoomRenderer

protocol CheckKind: AnyObject {
    static var name: String { get }
    init()
    func start(_ screen: Screen)
    func see(_ frame: CheckFrame) -> [CheckFinding]
    func finish() -> [CheckFinding]
}

extension CheckKind {
    func start(_: Screen) {}
    func finish() -> [CheckFinding] { [] }
}

enum CheckKinds {
    static let all: [any CheckKind.Type] = [RowsJump.self, PictureFlashes.self, NeedlessDrawing.self]
}

struct CheckWork {
    var evaluations = 0
    var layouts = 0
    var shapings = 0
    var paints = 0
}

struct CheckItem {
    let element: Element
    let name: String
    let line: Int
    let origin: CGPoint
    let size: CGSize
    let parent: Int?
    let scrollers: [ObjectIdentifier]
    var work: CheckWork?
}

struct CheckPicture {
    let width: Int
    let height: Int
    let pixels: [SIMD4<UInt8>]
}

struct CheckFrame {
    struct Changes {
        var scrolled: [ObjectIdentifier: CGPoint] = [:]
        var resized = false
        var animating = false
        var state = false
        var rows = false
    }

    let data: String
    let step: String
    let index: Int
    let items: [CheckItem]
    let changed: Changes
    let screen: Screen

    func picture() -> CheckPicture? {
        guard case let .drawn(width, height, pixels) = screen.presentedPicture() else { return nil }
        return CheckPicture(width: width, height: height, pixels: pixels)
    }
}

struct CheckFinding: Encodable {
    let kind: String
    let line: Int
    let element: String
    let data: String
    let step: String
    let frame: Int
    let message: String
    let values: [String: Double]
}
#endif

import Loom2D
@testable import LoomTools
import XCTest

class Loom2DTestCase: XCTestCase {
    override func setUp() {
        super.setUp()
        Loom2D.install()
    }
}

enum GalleryFixtures {
    static let pages = LoomDemoCatalog.read(
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures")
    ).engine

    static func page(_ id: String) -> LoomGalleryPage? {
        pages.first { $0.id == id }
    }
}

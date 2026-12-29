import LoomCompiler
import XCTest
@testable import LoomCore

final class WindowCoverTests: XCTestCase {
    private let area = CGRect(x: 0, y: 0, width: 300, height: 200)

    private func hides(_ source: String, _ frames: [String: CGRect] = [:]) throws -> Bool {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("ZStack { \(source) }"), trust: .app)
        return LoomWindowCover.hides(area, by: runtime.root, frame: { frames[$0.style.id] ?? self.area }, alpha: { color in
            guard case let .rgba(value) = color else { return 1 }
            return CGFloat(value & 0xff) / 255
        })
    }

    func testOnlyAWholeWindowThatLetsNothingThroughHidesWhatIsUnderIt() throws {
        for solid in [".background(\"#101010ff\")", ".backdrop(material: \"ultraDark\")"] {
            XCTAssertTrue(try hides("Rect()\(solid).id(\"a\")"), solid)
            XCTAssertTrue(try hides("ZStack { Rect()\(solid) }"), solid)
            for open in [".opacity(0.99)", ".cornerRadius(20)", ".hidden(true)", ".scale(0.9)", ".rotation(3)"] {
                XCTAssertFalse(try hides("Rect()\(solid)\(open)"), solid + open)
                XCTAssertFalse(try hides("ZStack { Rect()\(solid) }\(open)"), solid + open)
            }
            XCTAssertFalse(try hides("Rect()\(solid).id(\"a\")", ["a": CGRect(x: 0, y: 0, width: 300, height: 100)]), "half of the window")
        }
        for open in ["", ".background(\"#10101080\")", ".backdrop(material: \"window\")", ".backdrop(material: \"light\")", ".backdrop(material: \"dark\")", ".backdrop(blur: 20)"] { XCTAssertFalse(try hides("Rect()\(open)"), open) }
    }
}

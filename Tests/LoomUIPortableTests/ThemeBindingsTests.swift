@testable import LoomCore
@testable import LoomUI
import XCTest

final class ThemeBindingsTests: XCTestCase {
    func testAColorIsLiteralWhenNoPartOfItComesFromTheTheme() {
        let red = ColorRef.rgba(0xff0000ff), accent = ColorRef.token("accent")
        for color in [red, .alpha(red, 0.5), .fixed(.alpha(red, 0.5), 0.2), .mix(red, red, 0.5), .mixColors(red, red, 0.5), .mixHSB(red, red, 0.5)] {
            XCTAssertTrue(color.isLiteral, "\(color)")
        }
        for color in [accent, .themed(red, red), .shade(red, 0.2), .alpha(accent, 0.5), .fixed(accent, 0.2), .mix(red, accent, 0.5), .mixColors(accent, red, 0.5), .mixHSB(red, accent, 0.5)] {
            XCTAssertFalse(color.isLiteral, "\(color)")
        }
    }
}

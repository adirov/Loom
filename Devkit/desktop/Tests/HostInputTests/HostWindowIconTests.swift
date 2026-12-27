import Foundation
import HostInput
import PlatformServices
import XCTest

final class HostWindowIconTests: XCTestCase {
    private final class Icon: PlatformApplicationIcon {
        let size: CGSize
        var asked: [CGSize] = []

        init(_ width: CGFloat, _ height: CGFloat) { size = CGSize(width: width, height: height) }

        func bitmap(pixelSize: CGSize) -> PlatformImage? {
            asked.append(pixelSize)
            return PlatformImage(width: 2, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([1, 2, 3, 4, 5, 6, 7, 8])))
        }
    }

    func testTheLongerSideOfTheIconHas256Pixels() throws {
        for (icon, size) in [(Icon(1024, 512), CGSize(width: 256, height: 128)), (Icon(1, 1000), CGSize(width: 1, height: 256)), (Icon(1000, 1), CGSize(width: 256, height: 1))] {
            let picture = try XCTUnwrap(HostWindowIcon.picture(icon))
            XCTAssertEqual(icon.asked, [size])
            XCTAssertTrue(picture.width == 2 && picture.height == 1)
            XCTAssertEqual(picture.rgba, [1, 2, 3, 4, 5, 6, 7, 8])
        }
    }

    func testAnIconWithoutASizeHasNoPicture() {
        for icon in [Icon(0, 0), Icon(0, 1), Icon(1, 0), Icon(-1, 1), Icon(.infinity, 1)] {
            XCTAssertNil(HostWindowIcon.picture(icon))
            XCTAssertTrue(icon.asked.isEmpty)
        }
    }

    func testWithoutAChosenIconTheWindowShowsTheProgramsOwn() throws {
        let own = Icon(512, 512), chosen = Icon(1024, 512)
        HostWindowIcon.fallback = own
        defer { HostWindowIcon.fallback = nil }
        XCTAssertNotNil(HostWindowIcon.chosen(nil))
        XCTAssertNotNil(HostWindowIcon.chosen(chosen))
        XCTAssertEqual(own.asked, [CGSize(width: 256, height: 256)])
        XCTAssertEqual(chosen.asked, [CGSize(width: 256, height: 128)])
    }
}

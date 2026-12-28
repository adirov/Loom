#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class ControlImageTests: XCTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var textFieldInset: CGFloat = 8
        var asked: [CGRect] = [], dragged: [(paths: [String], width: Int?, frame: CGRect?)] = []

        func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? {
            asked.append(area)
            return ControlImageTests.image(Int(area.width * scale), Int(area.height * scale), [0, 0, 200, 255])
        }

        func dragFiles(_ paths: [String], picture: (image: LoomPixelImage, frame: CGRect)?) -> Bool {
            dragged.append((paths, picture?.image.width, picture?.frame))
            return true
        }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200)), red: [UInt8] = [0, 0, 200, 255], white: [UInt8] = [255, 255, 255, 255]

    override func setUp() { LoomView.makeSurface = { Surface($0) } }
    override func tearDown() { LoomView.makeSurface = nil }

    private static func image(_ width: Int, _ height: Int, _ color: [UInt8]) -> LoomPixelImage? {
        LoomBitmap.image((0 ..< width * height).flatMap { _ in color }, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }

    private func chat() throws -> (view: LoomView, surface: Surface) {
        let view = LoomView(document: try LoomCompiler.compile("Spacer()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 20, y: 30, width: 100, height: 80), trust: .app)
        view.backgroundToken = "clear"
        window.root.addSubview(view)
        return (view, try XCTUnwrap(view.surface as? Surface))
    }

    func testAPartOfAViewIsGivenWithTheViewsOnIt() throws {
        let (view, surface) = try chat(), badge = LoomHostView(frame: CGRect(x: 60, y: 40, width: 20, height: 20))
        badge.backgroundColor = .white
        view.addSubview(badge)
        let part = LoomModalMorph.controlImage(view, rect: CGRect(x: 50, y: 30, width: 40, height: 24))
        XCTAssertEqual(surface.asked, [CGRect(x: 50, y: 30, width: 40, height: 24)])
        XCTAssertEqual([part?.width, part?.height], [40, 24])
        XCTAssertEqual([try pixel(part, 5, 5), try pixel(part, 15, 15), try pixel(part, 35, 15)], [red, white, red])
        XCTAssertEqual(LoomModalMorph.controlImage(view)?.width, 100)
        XCTAssertEqual(surface.asked.last, CGRect(x: 0, y: 0, width: 100, height: 80))
    }

    func testThePictureHasTheScaleOfItsWindow() throws {
        let view = try chat().view
        for scale in [1, 1.25, 1.5, 2] {
            window.backingScaleFactor = scale
            let part = try XCTUnwrap(LoomModalMorph.controlImage(view, rect: CGRect(x: 40, y: 20, width: 60, height: 40)))
            XCTAssertEqual([part.width, part.height], [Int(60 * scale), Int(40 * scale)])
            XCTAssertEqual(LoomModalMorph.controlImage(view, rect: CGRect(x: 40, y: 20, width: 60, height: 40), scale: 1)?.width, 60)
            XCTAssertEqual(try pixel(part, part.width - 1, part.height - 1), red)
        }
    }

    func testAViewThatIsNotShownTooSmallOrProtectedGivesNoPicture() throws {
        let (view, surface) = try chat(), other = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        other.backgroundColor = .white
        XCTAssertNil(LoomModalMorph.controlImage(other))
        view.addSubview(other)
        XCTAssertNotNil(LoomModalMorph.controlImage(other))
        window.backingScaleFactor = 2
        XCTAssertNil(LoomModalMorph.controlImage(other, rect: CGRect(x: 0, y: 0, width: 0.5, height: 20)))
        XCTAssertNil(LoomModalMorph.controlImage(view, rect: .zero))
        surface.asked = []
        view.preventsCapture = true
        XCTAssertNil(LoomModalMorph.controlImage(other))
        XCTAssertNil(LoomModalMorph.controlImage(view, rect: CGRect(x: 0, y: 0, width: 20, height: 20)))
        XCTAssertEqual(surface.asked, [])
    }

    func testADragTakesTheGivenPictureAlong() throws {
        let (view, surface) = try chat(), part = CGRect(x: 50, y: 30, width: 40, height: 24)
        XCTAssertTrue(view.dragFiles(["/tmp/photo.jpg"], picture: (try XCTUnwrap(LoomModalMorph.controlImage(view, rect: part)), part)))
        XCTAssertTrue(view.dragFiles(["/tmp/a", "/tmp/b"]))
        XCTAssertEqual(surface.dragged.map(\.paths), [["/tmp/photo.jpg"], ["/tmp/a", "/tmp/b"]])
        XCTAssertEqual(surface.dragged.map(\.width), [40, nil])
        XCTAssertEqual(surface.dragged.map(\.frame), [part, nil])
    }
}
#endif

import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ViewportImageTests: XCTestCase {
    private func gradient() throws -> CGImage {
        let context = try XCTUnwrap(CGContext(data: nil, width: 1, height: 32, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        for row in 0 ..< 32 {
            context.setFillColor(CGColor(srgbRed: CGFloat(row) / 31, green: 0.2, blue: 1 - CGFloat(row) / 31, alpha: 1))
            context.fill(CGRect(x: 0, y: row, width: 1, height: 1))
        }
        return try XCTUnwrap(context.makeImage())
    }

    private func view(mode: String, attached: Bool = true) throws -> (LoomView, CGImage) {
        let image = try gradient()
        var theme = LoomTheme.light
        theme.images = { name in name == "grad" ? image : nil }
        let source = """
        state attached = true
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 200, height: 300)
                if attached {
                    Image("grad").contentMode("\(mode)").frame(width: 100, height: 40).id("v")
                }
                Rect().frame(width: 200, height: 900)
            }
        }.frame(width: 200, height: 400)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), theme: theme, initialState: ["attached": .bool(attached)],
                            frame: NSRect(x: 0, y: 0, width: 200, height: 400), trust: .app, rendersInitially: false)
        view.updateNow()
        return (view, image)
    }

    func testViewportModeParsesFourFiniteNumbersAndRejectsEverythingElse() {
        XCTAssertEqual(LoomImagePlacement.viewportRect("viewport 0 -30 600 860"), CGRect(x: 0, y: -30, width: 600, height: 860))
        XCTAssertEqual(LoomImagePlacement.viewportRect("viewport 0.5,-30.25, 600.0, 860"), CGRect(x: 0.5, y: -30.25, width: 600, height: 860))
        XCTAssertNil(LoomImagePlacement.viewportRect("viewport 0 -30 600"))
        XCTAssertNil(LoomImagePlacement.viewportRect("viewport 0 -30 0 860"))
        XCTAssertNil(LoomImagePlacement.viewportRect("viewport 0 -30 600 -1"))
        XCTAssertNil(LoomImagePlacement.viewportRect("viewport a b c d"))
        XCTAssertNil(LoomImagePlacement.viewportRect("stretch"))
        XCTAssertEqual(ImageLayer.gravity("viewport 0 -30 600 860"), .resize)
    }

    func testContentsRectFollowsTheContentOrientation() {
        let attached = CGRect(x: 0, y: -30, width: 400, height: 1000)
        let layer = CGRect(x: 40, y: 220, width: 100, height: 50)
        let top = LoomViewportFlight.contentsRect(layerRect: layer, attached: attached, contentsFlipped: true)
        XCTAssertEqual(top.minX, 0.1, accuracy: 1e-9)
        XCTAssertEqual(top.width, 0.25, accuracy: 1e-9)
        XCTAssertEqual(top.minY, 0.25, accuracy: 1e-9)
        XCTAssertEqual(top.height, 0.05, accuracy: 1e-9)
        let bottom = LoomViewportFlight.contentsRect(layerRect: layer, attached: attached, contentsFlipped: false)
        XCTAssertEqual(bottom.minY, 1 - 0.25 - 0.05, accuracy: 1e-9)
        XCTAssertEqual(bottom.height, top.height, accuracy: 1e-9)
    }

    func testVouchedKeysAdmitHostValuesThatPlainHostTextRejects() throws {
        let font = NSFont.systemFont(ofSize: 13)
        let string = NSAttributedString(string: "Vouched link", attributes: [.font: font, .link: ClosureLink(action: {})])
        let line = CTLineCreateWithAttributedString(string)
        let size = CGSize(width: 120, height: 17)
        XCTAssertNil(LoomHostTextLayout(lines: [line], origins: [CGPoint(x: 0, y: 13)], size: size, lineHeight: 17,
                                        string: string, paletteIdentity: 1, supported: true))
        XCTAssertNil(LoomHostTextLayout(lines: [line], origins: [CGPoint(x: 0, y: 13)], size: size, lineHeight: 17,
                                        string: string, paletteIdentity: 1, supported: true, vouchedKeys: ["Attribute__Other"]))
        let vouched = try XCTUnwrap(LoomHostTextLayout(lines: [line], origins: [CGPoint(x: 0, y: 13)], size: size, lineHeight: 17,
                                                       string: string, paletteIdentity: 1, supported: true,
                                                       links: [(NSRange(location: 0, length: 7), "chat#0")],
                                                       vouchedKeys: [NSAttributedString.Key.link.rawValue]))
        XCTAssertEqual(vouched.links.map(\.target), ["chat#0"])
        XCTAssertEqual(vouched.string as String, "Vouched link")
    }

    func testAnAttachedImageInAListKeepsItsSliceWhileTheListScrolls() throws {
        let image = try gradient()
        var theme = LoomTheme.light
        theme.images = { name in name == "grad" ? image : nil }
        for followsContent in [false, true] {
            let view = LoomView(document: try LoomCompiler.compile("""
            ScrollView {
                List(spacing: 0) { for i in range(40) key i { Image("grad").contentMode("viewport 0 0 200 400").frame(width: 200, height: 100).id("v\\(i)") } }
            }.frame(width: 200, height: 400)
            """), theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 400), trust: .app, rendersInitially: false)
            view.updatesNativeContentOnScroll = !followsContent
            view.updateNow()
            let scroll = try XCTUnwrap(view.firstScroll())
            for step in [15, 15, 15, 60, 60, 60, 60, 60, 60, -20, -20, -20] as [CGFloat] {
                view.scrollByUser(scroll, by: step)
                for row in Int(scroll.scrollOffset.y / 100)..<Int(scroll.scrollOffset.y / 100) + 4 {
                    let element = try XCTUnwrap(view.element(id: "v\(row)"))
                    let layer = try XCTUnwrap(element.renderObject as? CALayer)
                    let slice = layer.contentsAreFlipped() ? layer.contentsRect.minY : 1 - layer.contentsRect.maxY
                    XCTAssertEqual(slice, view.rect(of: element).minY / 400, accuracy: 0.0001, "row \(row) at \(scroll.scrollOffset.y), follows native content \(followsContent)")
                }
            }
        }
    }
}

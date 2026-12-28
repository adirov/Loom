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

    #if !LOOM_NO_SWIFT_ENGINE
    private func layers(_ view: LoomView) throws -> (image: ImageLayer, scroll: ScrollLayer) {
        let element = try XCTUnwrap(view.element(id: "v"))
        let image = try XCTUnwrap(element.renderObject as? ImageLayer)
        let scroll = try XCTUnwrap(Renderer.viewport(of: image))
        return (image, scroll)
    }
    #endif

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

    #if !LOOM_NO_SWIFT_ENGINE
    func testAnAttachedImageKeepsItsGradientSliceFixedToTheViewportWhileScrolling() throws {
        let attached = CGRect(x: 0, y: -30, width: 200, height: 460)
        let (view, _) = try view(mode: "viewport 0 -30 200 460")
        XCTAssertEqual(view.renderer.viewportImages.count, 1)
        var (image, scroll) = try layers(view)
        XCTAssertEqual(image.contentsGravity, .resize)

        func expected() -> CGRect {
            LoomViewportFlight.contentsRect(layerRect: scroll.convert(image.bounds, from: image), attached: attached,
                                          contentsFlipped: image.contentsAreFlipped())
        }

        let opening = scroll.convert(image.bounds, from: image)
        XCTAssertEqual(opening.minY, 300, accuracy: 0.01)
        XCTAssertEqual(image.contentsRect, expected())
        let scrollElement = try XCTUnwrap(view.firstScroll())
        view.scroll(scrollElement, by: 120)
        view.updateNow()
        (image, scroll) = try layers(view)
        let moved = scroll.convert(image.bounds, from: image)
        XCTAssertEqual(moved.minY, opening.minY - 120, accuracy: 0.5)
        XCTAssertEqual(image.contentsRect, expected())
        XCTAssertEqual(image.contentsRect.height, 40 / attached.height, accuracy: 1e-6)
        let visualTop = image.contentsAreFlipped() ? image.contentsRect.minY : 1 - image.contentsRect.maxY
        XCTAssertEqual(visualTop, (moved.minY - attached.minY) / attached.height, accuracy: 1e-6)
    }

    func testAnImageInAViewTakenOutOfItsWindowKeepsItsSlice() throws {
        let (view, _) = try view(mode: "viewport 0 -30 200 460"), (parent, _) = try self.view(mode: "stretch")
        let image = try layers(view).image, slice = image.contentsRect
        let window = makeWindow(frame: view.frame)
        defer { window.close() }
        window.contentView?.addSubview(parent)
        parent.addSubview(view)
        window.displayIfNeeded()
        XCTAssertEqual(Renderer.contentsAreFlipped(image), image.contentsAreFlipped())
        view.removeFromSuperview()
        view.renderer.placeViewportImages()
        XCTAssertEqual(image.contentsRect, slice)
    }

    func testOrdinaryImagesAreNotTrackedAndARemovedImageLeavesTheRegistry() throws {
        let (plain, _) = try view(mode: "stretch")
        XCTAssertTrue(plain.renderer.viewportImages.isEmpty)
        XCTAssertEqual(try layers(plain).image.contentsRect, CGRect(x: 0, y: 0, width: 1, height: 1))

        let (attachedView, _) = try view(mode: "viewport 0 -30 200 460")
        let image = try layers(attachedView).image
        XCTAssertEqual(attachedView.renderer.viewportImages.count, 1)
        attachedView.runtime.set("attached", .bool(false))
        attachedView.updateNow()
        XCTAssertTrue(attachedView.renderer.viewportImages.isEmpty)
        XCTAssertEqual(image.contentsRect, CGRect(x: 0, y: 0, width: 1, height: 1))
        XCTAssertFalse((image.animationKeys() ?? []).contains { $0.hasPrefix(Renderer.viewportPrefix) })
    }

    func testContentResidualsAreCounteredOnTheAttachedImage() throws {
        let (view, _) = try view(mode: "viewport 0 -30 200 460")
        var (image, scroll) = try layers(view)
        scroll.addResidual(y: 24, curve: Renderer.compensationCurve, offset: 0)
        view.renderer.placeViewportImages()
        let keys = (image.animationKeys() ?? []).filter { $0.hasPrefix(Renderer.viewportPrefix) }
        XCTAssertEqual(keys.count, 1)
        let counter = try XCTUnwrap(image.animation(forKey: keys[0]) as? CABasicAnimation)
        XCTAssertEqual(counter.keyPath, "contentsRect")
        XCTAssertTrue(counter.isAdditive)
        let from = try XCTUnwrap((counter.fromValue as? NSValue)?.rectValue)
        XCTAssertEqual(abs(from.minY), 24 / 460, accuracy: 1e-6)
        XCTAssertEqual(from.minY > 0, image.contentsAreFlipped())
        scroll.dropResiduals()
        view.renderer.placeViewportImages()
        (image, scroll) = try layers(view)
        XCTAssertFalse((image.animationKeys() ?? []).contains { $0.hasPrefix(Renderer.viewportPrefix) })
    }

    func testHostedFlightAnimatesViewportContentsRectWithoutSnapping() throws {
        let attached = CGRect(x: 0, y: -30, width: 300, height: 460)
        let image = try gradient()
        var theme = LoomTheme.light
        theme.images = { name in name == "grad" ? image : nil }
        let now = CACurrentMediaTime()
        let source = """
        state flying = false
        state since = 0
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 300, height: 200)
                ZStack(alignment: .topLeading) {
                    Image("grad").contentMode("viewport 0 -30 300 460").frame(width: 120, height: 40).offset(x: 160, y: 10).id("v")
                        .keyframes(x: flying ? [100, 130, 160] : [], y: flying ? [50, 30, 10] : [], width: flying ? [180, 150, 120] : [], height: flying ? [30, 35, 40] : [], duration: 0.67, since: since)
                }.frame(width: 300, height: 60).id("row")
                    .keyframes(x: flying ? [-60, -30, 0] : [], y: flying ? [80, 40, 0] : [], duration: 0.67, since: since)
                Rect().frame(width: 300, height: 300)
            }
        }.frame(width: 300, height: 400)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), theme: theme, initialState: ["flying": .bool(false), "since": .double(now)],
                            frame: NSRect(x: 0, y: 0, width: 300, height: 400), trust: .app, rendersInitially: false)
        view.updateNow()
        let (restingImage, scroll) = try layers(view)
        let restingRect = restingImage.contentsRect
        let expectedResting = LoomViewportFlight.contentsRect(layerRect: CGRect(x: 160, y: 210, width: 120, height: 40), attached: attached, contentsFlipped: restingImage.contentsAreFlipped())
        XCTAssertEqual(restingRect.minX, expectedResting.minX, accuracy: 1e-6)
        XCTAssertEqual(restingRect.minY, expectedResting.minY, accuracy: 1e-6)
        XCTAssertEqual(restingRect.width, expectedResting.width, accuracy: 1e-6)
        XCTAssertEqual(restingRect.height, expectedResting.height, accuracy: 1e-6)

        let rowElement = try XCTUnwrap(view.element(id: "row"))
        let host = LoomPresentationHost(frame: NSRect(x: 0, y: 200, width: 300, height: 60))
        view.addSubview(host)
        view.setPresentationHosts([(element: rowElement, host: host)])
        view.runtime.set("since", .double(CACurrentMediaTime()))
        set(view, "flying", .bool(true))

        let hostedImage = try XCTUnwrap(view.element(id: "v")?.renderObject as? ImageLayer)
        XCTAssertNil(Renderer.viewport(of: hostedImage))
        XCTAssertEqual(hostedImage.contentsRect.minX, restingRect.minX, accuracy: 1e-6)
        XCTAssertEqual(hostedImage.contentsRect.minY, restingRect.minY, accuracy: 1e-6)
        XCTAssertEqual(hostedImage.contentsRect.width, restingRect.width, accuracy: 1e-6)
        XCTAssertEqual(hostedImage.contentsRect.height, restingRect.height, accuracy: 1e-6)

        let anim = try XCTUnwrap(hostedImage.animation(forKey: Renderer.viewportFlightKey) as? CAKeyframeAnimation)
        XCTAssertEqual(anim.keyPath, "contentsRect")
        let values = try XCTUnwrap(anim.values as? [NSValue]).map(\.rectValue)
        XCTAssertEqual(values.count, 3)
        let expectedStart = LoomViewportFlight.contentsRect(layerRect: CGRect(x: 40, y: 330, width: 180, height: 30), attached: attached, contentsFlipped: hostedImage.contentsAreFlipped())
        XCTAssertEqual(values[0].minX, expectedStart.minX, accuracy: 1e-6)
        XCTAssertEqual(values[0].minY, expectedStart.minY, accuracy: 1e-6)
        XCTAssertEqual(values[0].width, expectedStart.width, accuracy: 1e-6)
        XCTAssertEqual(values[0].height, expectedStart.height, accuracy: 1e-6)
        XCTAssertEqual(values[2].minX, restingRect.minX, accuracy: 1e-6)
        XCTAssertEqual(values[2].minY, restingRect.minY, accuracy: 1e-6)
        XCTAssertEqual(values[2].width, restingRect.width, accuracy: 1e-6)
        XCTAssertEqual(values[2].height, restingRect.height, accuracy: 1e-6)

        view.setPresentationHosts([])
        set(view, "flying", .bool(false))
        let landed = try layers(view).image
        XCTAssertEqual(landed.contentsRect.minX, restingRect.minX, accuracy: 1e-6)
        XCTAssertEqual(landed.contentsRect.minY, restingRect.minY, accuracy: 1e-6)
        XCTAssertNil(landed.animation(forKey: Renderer.viewportFlightKey))
        _ = scroll
    }
    #endif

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

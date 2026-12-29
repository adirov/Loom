import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ImageSourceCrossfadeTests: XCTestCase {
    private func layer(_ view: LoomView, _ id: String) -> CALayer? {
        var found: CALayer?
        view.runtime.root.forEachDescendant { element in
            if found == nil, element.kind == .image, element.style.id == id { found = element.renderObject as? CALayer }
        }
        return found
    }

    private func view(_ images: FakeImageSource) throws -> LoomView {
        _ = NSApplication.shared
        return try rendered("""
        state active = false
        ZStack {
            Image(active ? "peer:action:active" : "peer:action:normal").frame(width: 40, height: 40).crossfade(0.3, hosted: true).id("art")
            Image(active ? "peer:mask:active" : "peer:mask:normal").frame(width: 40, height: 40).crossfade(0.3).id("mask")
        }
        """, width: 100, height: 100, images: images)
    }

    func testHostImageNameChangeCrossfadesOnlyWithHostedAndNotWithAPlainCrossfade() throws {
        let images = FakeImageSource()
        let view = try view(images)
        let art = try XCTUnwrap(layer(view, "art"))
        let mask = try XCTUnwrap(layer(view, "mask"))
        XCTAssertNil(art.animation(forKey: "contents"))
        XCTAssertNil(mask.animation(forKey: "contents"))
        view.runtime.set("active", .bool(true))
        view.updateNow()
        XCTAssertTrue(art.contents as AnyObject? === FakeImageSource.image("peer:action:active"))
        let fade = try XCTUnwrap(art.animation(forKey: "contents") as? CABasicAnimation)
        XCTAssertEqual(fade.duration, 0.3, accuracy: 0.0001)
        XCTAssertNil(mask.animation(forKey: "contents"))
    }

    func testAsynchronousHostImageCrossfadesWhenItArrives() throws {
        let images = FakeImageSource()
        let view = try view(images)
        let art = try XCTUnwrap(layer(view, "art"))
        let mask = try XCTUnwrap(layer(view, "mask"))
        images.synchronous = false
        view.runtime.set("active", .bool(true))
        view.updateNow()
        XCTAssertNil(art.animation(forKey: "contents"))
        XCTAssertTrue(art.contents as AnyObject? === FakeImageSource.image("peer:action:normal"), "the old image stays until the new one arrives")
        XCTAssertNil(mask.contents, "a plain crossfade still clears at once, as before")
        let load = try XCTUnwrap(images.loads.last { $0.name == "peer:action:active" })
        load.update(FakeImageSource.image("peer:action:active"), false)
        let fade = try XCTUnwrap(art.animation(forKey: "contents") as? CABasicAnimation)
        XCTAssertEqual(fade.duration, 0.3, accuracy: 0.0001)
        art.removeAnimation(forKey: "contents")
        load.update(FakeImageSource.image("peer:action:active"), false)
        XCTAssertNil(art.animation(forKey: "contents"))
    }

    func testASizeChangeWhileTheNewImageLoadsKeepsTheFade() throws {
        _ = NSApplication.shared
        let images = FakeImageSource()
        let view = try rendered("""
        state name = "peer:a"
        state side = 40
        VStack { Image(name).frame(width: side, height: side).crossfade(0.3, hosted: true).id("art") }
        """, width: 100, height: 100, images: images)
        let art = try XCTUnwrap(layer(view, "art"))
        view.runtime.set("side", .int(50))
        view.updateNow()
        XCTAssertNil(art.animation(forKey: "contents"), "the same name at a new size does not fade")
        images.synchronous = false
        view.runtime.set("name", .string("peer:bb"))
        view.updateNow()
        view.runtime.set("side", .int(60))
        view.updateNow()
        XCTAssertTrue(art.contents as AnyObject? === FakeImageSource.image("peer:a"))
        try XCTUnwrap(images.loads.last).update(FakeImageSource.image("peer:bb"), false)
        XCTAssertEqual(try XCTUnwrap(art.animation(forKey: "contents") as? CABasicAnimation).duration, 0.3, accuracy: 0.0001)
    }

    func testCrossfadeArguments() throws {
        func style(_ modifier: String) throws -> (Double, Bool) {
            let runtime = LoomTestPage(document: try LoomCompiler.compile("Image(\"a\")\(modifier)"))
            let style = try XCTUnwrap(runtime.root.children.first ?? runtime.root).style
            return (style.crossfade, style.crossfadesHosted)
        }
        XCTAssertTrue(try style(".crossfade()") == (0.2, false))
        XCTAssertTrue(try style(".crossfade(0.3)") == (0.3, false))
        XCTAssertTrue(try style(".crossfade(hosted: true)") == (0.2, true))
        XCTAssertTrue(try style(".crossfade(0.4, hosted: true)") == (0.4, true))
        XCTAssertTrue(try style(".crossfade(0.4, hosted: false)") == (0.4, false))
        XCTAssertThrowsError(try LoomCompiler.compile("Image(\"a\").crossfade(0.4, other: true)"))
    }
}

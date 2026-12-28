import AppKit
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ElementBackingTests: XCTestCase {
    private func view(_ source: String) throws -> LoomView {
        return try rendered(source, width: 60, height: 40)
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) throws -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: 4)
        let context = try XCTUnwrap(CGContext(data: &bytes, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: XCTUnwrap(image.colorSpace), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: -x, y: y + 1 - image.height, width: image.width, height: image.height))
        return bytes
    }

    func testAnElementHasItsOwnPictureAndCanBeHidden() throws {
        for card in ["", ".cornerRadius(1)"] {
            let view = try view("state color = \"#ff0000\" on paint(next) { color = next } HStack(spacing: 0) { Rect().fill(\"#0000ff\").frame(width: 20, height: 40) VStack(spacing: 0) { Rect().fill(color).frame(width: 10, height: 5) Rect().fill(\"#00ff00\").frame(width: 10, height: 5) }\(card).id(\"part\") }")
            let part = try XCTUnwrap(view.element(id: "part")), backing = LoomElementBacking(part, in: view)
            XCTAssertTrue(backing.isAttached)
            let picture = try XCTUnwrap(backing.picture(scale: 2))
            XCTAssertEqual([picture.width, picture.height], [20, 20])
            XCTAssertGreaterThan(try pixel(picture, 10, 4)[0], 200)
            XCTAssertGreaterThan(try pixel(picture, 10, 15)[1], 200)
            for scale: CGFloat in [0, -1, .infinity, .nan, 100_000] { XCTAssertNil(backing.picture(scale: scale)) }
            func keys(_ layer: CALayer) -> Set<String> {
                let own = Set((layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") })
                return (layer.sublayers ?? []).reduce(own) { $0.union(keys($1)) }
            }
            backing.hide()
            backing.hide()
            let root = try XCTUnwrap(view.layer), kept = keys(root)
            XCTAssertEqual(kept.count, 1)
            var other: LoomElementBacking? = LoomElementBacking(part, in: view)
            other?.hide()
            XCTAssertEqual(keys(root).count, 2)
            other = nil
            XCTAssertEqual(keys(root), kept)
            backing.show()
            backing.show()
            XCTAssertTrue(keys(root).isEmpty)
            LoomElementBacking(part, in: view).hide()
            XCTAssertTrue(keys(root).isEmpty)
            XCTAssertTrue(view.handle("paint", [.string("#0000ff")]))
            view.updateNow()
            XCTAssertTrue(backing.isAttached)
            let updated = try XCTUnwrap(backing.picture(scale: 2))
            XCTAssertGreaterThan(try pixel(updated, 10, 4)[2], 200)
            XCTAssertGreaterThan(try pixel(updated, 10, 15)[1], 200)
        }
    }

    func testDetachedLayerLosesOnlyItsBackingAnimation() throws {
        let view = try view("Rect().fill(.accent).frame(width: 10, height: 10).id(\"part\")")
        let part = try XCTUnwrap(view.element(id: "part")), layer = try XCTUnwrap(view.captureLayers(of: part)?.first ?? part.renderObject as? CALayer)
        let first = LoomElementBacking(part, in: view), second = LoomElementBacking(part, in: view)
        first.hide()
        second.hide()
        layer.removeFromSuperlayer()
        XCTAssertFalse(first.isAttached)
        first.show()
        XCTAssertEqual((layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") }.count, 1)
        second.show()
        XCTAssertFalse((layer.animationKeys() ?? []).contains { $0.hasPrefix("loom.elementBacking.") })
    }

    func testAnElementThatLeftIsNotAttached() throws {
        let view = try view("state shown = true on leave() { shown = false } VStack { if shown { Rect().fill(.accent).frame(width: 10, height: 10).id(\"part\") } }")
        let backing = LoomElementBacking(try XCTUnwrap(view.element(id: "part")), in: view)
        XCTAssertTrue(backing.isAttached)
        view.handle("leave")
        view.updateNow()
        XCTAssertFalse(backing.isAttached)
    }

    func testAnElementShowsAndHidesTheViewsHostedInside() throws {
        let native = NSView(frame: .zero), window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 60, height: 40), styleMask: .borderless, backing: .buffered, defer: false)
        native.wantsLayer = true
        native.layer?.backgroundColor = CGColor(red: 1, green: 0, blue: 0, alpha: 1)
        let control = LoomHostedControl(native)
        let view = LoomView(document: try LoomCompiler.compile("VStack(spacing: 0) { Media(\"card\").frame(width: 60, height: 20) Rect().fill(\"#00ff00\").frame(width: 60, height: 20) }.id(\"row\")"),
                            context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 60, height: 40), trust: .app, rendersInitially: false)
        view.media = { _, _ in control }
        window.contentView = view
        view.updateNow()
        window.displayIfNeeded()
        CATransaction.flush()
        XCTAssertTrue(native.isDescendant(of: view))
        let row = try XCTUnwrap(view.element(id: "row")), layer = try XCTUnwrap(native.layer)
        XCTAssertNotNil(layer.superlayer)
        func isHidden() -> Bool { (layer.animationKeys() ?? []).contains { $0.hasPrefix("loom.elementBacking.") } }
        let plain = LoomElementBacking(row, in: view), whole = LoomElementBacking(row, in: view, withHosted: true)
        XCTAssertTrue(whole.isAttached)
        plain.hide()
        XCTAssertFalse(isHidden())
        plain.show()
        let shown = try XCTUnwrap(whole.displayed(in: CGRect(x: 0, y: 0, width: 60, height: 100)))
        XCTAssertEqual(shown.frame, CGRect(x: 0, y: 0, width: 60, height: 40))
        let scale = shown.image.height / 40
        XCTAssertGreaterThan(try pixel(shown.image, 10, 10 * scale)[0], 200)
        XCTAssertGreaterThan(try pixel(shown.image, 10, 30 * scale)[1], 200)
        whole.hide(for: 4)
        XCTAssertTrue(isHidden())
        whole.show()
        XCTAssertFalse(isHidden())

        let media = try XCTUnwrap(view.elements(where: { $0.kind == .media }).first)
        let timed = LoomElementBacking(media, in: view, withHosted: true)
        XCTAssertTrue(timed.isAttached)
        whole.hide()
        timed.hide(for: 4)
        timed.hide(for: 1)
        let hides = (layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") }.compactMap { layer.animation(forKey: $0) }
        XCTAssertEqual(hides.count, 2)
        XCTAssertEqual(hides.filter(\.isRemovedOnCompletion).map(\.duration), [4])
        timed.show()
        XCTAssertTrue(isHidden())
        whole.show()
        XCTAssertFalse(isHidden())
    }
}

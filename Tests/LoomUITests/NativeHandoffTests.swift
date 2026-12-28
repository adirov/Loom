import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class WindowCountingView: NSView {
    var leftWindow = 0
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { leftWindow += 1 }
    }
}

private final class PlainProbe: LoomNativeControl {
    let view: NSView = WindowCountingView()
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

@MainActor
final class NativeHandoffTests: LoomUITestCase {
    func testANativeHandedOverToAnotherDocumentKeepsItsViewWithoutTheFactory() throws {
        let source = try loomView("""
        VStack { Media("diamond").frame(width: 40, height: 40).id("flying") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        let flying = PlainProbe()
        source.media = { _, _ in flying }
        var built = 0
        let target = try loomView("""
        VStack { Spacer().frame(height: 100); Media("transfer:1").frame(width: 30, height: 30).id("slot") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        target.media = { _, _ in built += 1; return PlainProbe() }
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        container.addSubview(target)
        container.addSubview(source)
        keepWindow(container)
        source.updateNow()
        target.updateNow()
        XCTAssertEqual(built, 1)
        XCTAssertTrue(flying.view.superview === source)
        let control = try XCTUnwrap(source.releaseNativeControl(id: "flying"))
        XCTAssertTrue(target.adoptNative(control, forElementId: "slot"))
        XCTAssertEqual(built, 1)
        let slot = try XCTUnwrap(target.element(id: "slot"))
        XCTAssertTrue(target.nativeView(for: slot) === flying.view)
        XCTAssertTrue(flying.view.superview === target)
        XCTAssertEqual(flying.view.frame, target.rect(of: slot))
        source.updateNow()
        target.updateNow()
        XCTAssertTrue(flying.view.superview === target)
        XCTAssertNil(source.nativeView(for: try XCTUnwrap(source.element(id: "flying"))))
    }

    func testAWindowOverlayHandsItsNativeToThePresenter() throws {
        let presenter = try loomView("""
        VStack { Media("transfer:1").frame(width: 30, height: 30).id("slot") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        presenter.media = { _, _ in PlainProbe() }
        host(presenter)
        presenter.updateNow()
        let flying = PlainProbe()
        let overlay = try XCTUnwrap(presenter.presentWindowOverlay(try LoomCompiler.compile("""
        Media("diamond").frame(width: 40, height: 40).id("flying")
        """), media: { _, _ in flying }))
        XCTAssertTrue(flying.view.superview === overlay.view)
        XCTAssertEqual(overlay.rect(ofElement: "slot", in: presenter), overlay.view.convert(try XCTUnwrap(presenter.frame(ofElement: "slot")), from: presenter))
        XCTAssertTrue(overlay.handOff(elementId: "flying", to: presenter, elementId: "slot"))
        XCTAssertTrue(presenter.nativeView(for: try XCTUnwrap(presenter.element(id: "slot"))) === flying.view)
        overlay.close()
        XCTAssertTrue(flying.view.superview === presenter)
    }

    func testAHandedOverNativeLandsInAScrolledRowWithoutLeavingTheWindow() throws {
        let presenter = try loomView("""
        ScrollView {
            VStack(spacing: 0) {
                for r in range(20) key r { Media("row:\\(r)").frame(width: 30, height: 40).id("row\\(r)") }
            }
        }.frame(width: 300, height: 300).id("feed")
        """, width: 300, height: 300, trust: .app)
        presenter.mediaFollowsScroll = true
        presenter.hostedViewsFollowScroll = true
        presenter.media = { _, _ in PlainProbe() }
        host(presenter)
        presenter.updateNow()
        let flying = PlainProbe()
        let overlay = try XCTUnwrap(presenter.presentWindowOverlay(try LoomCompiler.compile("""
        Media("diamond").frame(width: 30, height: 40).id("flying")
        """), media: { _, _ in flying }))
        let counting = try XCTUnwrap(flying.view as? WindowCountingView)
        XCTAssertTrue(overlay.handOff(elementId: "flying", to: presenter, elementId: "row3"))
        let slot = try XCTUnwrap(presenter.element(id: "row3"))
        XCTAssertTrue(presenter.nativeView(for: slot) === flying.view)
        XCTAssertTrue(flying.view.superview is LoomMediaScrollContainer.Document)
        XCTAssertEqual(counting.leftWindow, 0)
        XCTAssertTrue(flying.view.window === presenter.window)
        overlay.close()
        XCTAssertEqual(counting.leftWindow, 0)
    }
}

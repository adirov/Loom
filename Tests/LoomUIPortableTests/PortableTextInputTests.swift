#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableTextInputTests: XCTestCase {
    private static var clock = 0.0
    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private let host = LoomHostView(frame: CGRect(x: 10, y: 20, width: 100, height: 40))

    override func setUp() {
        Self.clock = max(Self.clock, LoomHostMotion.latest, LoomHostClock.now)
        LoomHostMotion.now = { Self.clock }
        window.root.addSubview(host)
    }

    override func tearDown() {
        wait(60)
        LoomHostMotion.now = { LoomHostClock.now }
        super.tearDown()
    }

    private func wait(_ seconds: Double) {
        Self.clock += seconds
        LoomHostMotion.advance(to: Self.clock)
    }

    func testARemovedViewFadesOutFirst() {
        var ended: [Bool] = []
        performSubviewRemoval(host, animated: true) { ended.append($0) }
        XCTAssertTrue(host.superview === window.root)
        wait(0.1)
        XCTAssertTrue(ended.isEmpty)
        wait(0.2)
        XCTAssertEqual(ended, [true])
        XCTAssertNil(host.superview)
        window.root.addSubview(host)
        performSubviewRemoval(host, animated: false) { ended.append($0) }
        XCTAssertNil(host.superview)
        XCTAssertEqual(ended, [true])
    }

    func testAScrollNobodyTakesGoesToTheViewAround() {
        let outer = ScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 50)), inner = ScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 40))
        let document = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 200))
        window.root.addSubview(outer)
        outer.documentView = document
        document.addSubview(inner)
        inner.documentView = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 30))
        inner.scrollWheel(with: InputEventStub(dy: -20))
        XCTAssertEqual(inner.offset, .zero)
        XCTAssertEqual(outer.offset.y, 20)
        XCTAssertEqual(outer.contentView.documentVisibleRect, outer.documentVisibleRect)
    }

    func testClippingAndTheSecretRoleAreKept() throws {
        host.clipsToBounds = true
        XCTAssertTrue(host.masksToBounds)
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: host.bounds, trust: .app)
        view.setAccessibilitySubrole(.secureTextField)
        XCTAssertEqual(view.accessibilitySubrole(), .secureTextField)
    }

    #if !(canImport(AppKit) && canImport(CoreText))
    func testATextContainerKeepsItsPaddingAndWraps() {
        let text = LoomTypesetter.Text("one two three four five six", font: .systemFont(ofSize: 13))
        let wide = text.containerSize(width: 1000), narrow = text.containerSize(width: 60)
        XCTAssertGreaterThan(wide.width, 10)
        XCTAssertLessThanOrEqual(narrow.width, 60)
        XCTAssertGreaterThan(narrow.height, wide.height * 2)
        let empty = LoomTypesetter.Text("").containerSize(width: 60)
        XCTAssertEqual(empty.width, 10)
        XCTAssertGreaterThan(empty.height, 0)
        XCTAssertEqual(text.containerSize(width: 4), CGSize(width: 4, height: wide.height * 22))
    }

    func testADoubleClickPicksAWord() {
        let text = NSAttributedString(string: "one two")
        XCTAssertEqual(text.doubleClick(at: 5), NSRange(location: 4, length: 3))
        XCTAssertEqual(text.doubleClick(at: 99), NSRange(location: 4, length: 3))
        XCTAssertEqual(NSAttributedString(string: "").doubleClick(at: 0), NSRange(location: 0, length: 0))
    }
    #endif
}
#endif

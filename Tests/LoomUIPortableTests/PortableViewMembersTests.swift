#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class PortableViewMembersTests: XCTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var log: [String] = []

        func snapshot(scale: CGFloat) -> LoomPixelImage? {
            LoomBitmap.image([10, 20, 30, 255, 5, 10, 20, 51, 9, 9, 9, 9, 0, 0, 0, 0, 1, 2, 3, 255, 9, 9, 9, 9], width: 2, height: 2, bytesPerRow: 12, space: LoomRasterSpace.sRGB)
        }
        func tokenRect(_ element: Element, token id: Int64) -> CGRect? { id == 7 ? CGRect(x: 5, y: 4, width: 40, height: 22) : nil }
        func picture(in rect: CGRect, scale: CGFloat) -> LoomPixelImage? {
            log.append("\(PortableViewMembersTests.text(rect)) at \(Int(scale))")
            return LoomBitmap.image([0, 0, 0, 255], width: 1, height: 1, bytesPerRow: 4, space: LoomRasterSpace.sRGB)
        }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private var heard: [String] = []

    override func setUp() { LoomPortableInput.shared.isActive = true }

    override func tearDown() {
        LoomPortableInput.shared.isActive = true
        LoomView.makeSurface = nil
    }

    private static func text(_ rect: CGRect) -> String { "\(Int(rect.minX)),\(Int(rect.minY)) \(Int(rect.width))x\(Int(rect.height))" }

    private func view(_ source: String = "Rect()", at frame: CGRect) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
        view.onHostPointerMove = { [unowned self] in heard.append($0.map { "\(Int($0.x)),\(Int($0.y))" } ?? "gone") }
        return view
    }

    private func after(_ change: () -> Void) -> [String] {
        heard = []
        change()
        return heard
    }

    private func send(_ kind: LoomEventKind, _ x: CGFloat, _ y: CGFloat) -> [String] {
        let event = InputEventStub(kind, in: window, at: CGPoint(x: x, y: y))
        return after { _ = window.send(event) }
    }

    func testAHostHearsThePointerWhileItIsOverTheVisiblePartOfItsView() throws {
        let clip = LoomHostView(frame: CGRect(x: 10, y: 10, width: 100, height: 60)), view = try view(at: CGRect(x: 0, y: 0, width: 100, height: 100))
        window.root.addSubview(clip)
        clip.addSubview(view)
        XCTAssertEqual(send(.moved, 5, 30), [])
        XCTAssertEqual(send(.moved, 20, 30), ["10,20"])
        XCTAssertEqual(send(.moved, 30, 30), ["20,20"])
        XCTAssertEqual(send(.moved, 30, 75), ["gone"])
        XCTAssertEqual(send(.moved, 30, 80), [])
        view.pointerTrackingRects = [CGRect(x: -6, y: -6, width: 112, height: 112)]
        XCTAssertEqual(send(.moved, 5, 75), ["-5,65"])
        XCTAssertEqual(send(.exited, 20, 30), ["gone"])
        XCTAssertEqual(send(.moved, 20, 30), ["10,20"])
        view.isHidden = true
        XCTAssertEqual(send(.moved, 20, 30), ["gone"])
        view.isHidden = false
        XCTAssertEqual(send(.moved, 20, 30), ["10,20"])
        view.removeFromSuperview()
        clip.addSubview(view)
        XCTAssertEqual(send(.moved, 150, 30), [])
        view.onHostPointerMove = nil
        XCTAssertEqual(send(.moved, 20, 30), [])
    }

    func testAViewAboveTakesThePointerAndASubviewDoesNot() throws {
        let view = try view(at: CGRect(x: 10, y: 10, width: 100, height: 100)), cover = LoomHostView(frame: CGRect(x: 60, y: 0, width: 100, height: 200))
        view.addSubview(LoomHostView(frame: CGRect(x: 0, y: 0, width: 30, height: 30)))
        window.root.addSubview(view)
        window.root.addSubview(cover)
        XCTAssertEqual(send(.moved, 20, 20), ["10,10"])
        XCTAssertEqual(send(.moved, 70, 20), ["gone"])
        cover.isEventLess = true
        XCTAssertEqual(send(.moved, 70, 20), ["60,10"])
    }

    func testAWindowInTheBackgroundIsFollowedOnlyOnRequest() throws {
        let view = try view(at: CGRect(x: 10, y: 10, width: 100, height: 100))
        window.root.addSubview(view)
        window.isKeyWindow = false
        XCTAssertEqual(send(.moved, 20, 20), [])
        view.tracksPointerInActiveApp = true
        XCTAssertEqual(send(.moved, 20, 20), ["10,10"])
        LoomPortableInput.shared.isActive = false
        XCTAssertEqual(send(.moved, 20, 20), ["gone"])
    }

    func testADragIsHeardOnlyWhereItEntersAndLeaves() throws {
        let view = try view(at: CGRect(x: 10, y: 10, width: 100, height: 100))
        window.root.addSubview(view)
        XCTAssertEqual(send(.primaryDown, 5, 5), [])
        XCTAssertEqual(send(.primaryDragged, 20, 20), [])
        XCTAssertEqual(send(.primaryUp, 20, 20), ["10,10"])
        XCTAssertEqual(send(.primaryDragged, 5, 5), [])
        XCTAssertEqual(send(.primaryUp, 5, 5), ["gone"])
        view.tracksPointerDuringDrag = true
        XCTAssertEqual(send(.primaryDragged, 20, 20), ["10,10"])
        XCTAssertEqual(send(.primaryDragged, 30, 30), [])
        XCTAssertEqual(send(.primaryDragged, 5, 5), ["gone"])
    }

    func testADragAndItsReleaseBelongToTheViewOfThePress() throws {
        let first = try view(at: CGRect(x: 10, y: 10, width: 50, height: 50)), second = try view(at: CGRect(x: 100, y: 10, width: 50, height: 50))
        for (name, view) in [("first", first), ("second", second)] {
            view.onHostPointerMove = nil
            view.onHostPrimaryPointer = { [unowned self] event, point in
                heard.append("\(name) \(event.eventKind) \(Int(point.x))")
                return true
            }
            window.root.addSubview(view)
        }
        XCTAssertEqual(send(.primaryDown, 20, 20), ["first primaryDown 10"])
        XCTAssertEqual(send(.primaryDragged, 110, 20), ["first primaryDragged 100"])
        XCTAssertEqual(send(.primaryUp, 110, 20), ["first primaryUp 100"])
        XCTAssertEqual(send(.primaryDown, 80, 20), [])
        XCTAssertEqual(send(.primaryDragged, 110, 20), [])
        XCTAssertEqual(send(.primaryDown, 110, 20), ["second primaryDown 10"])
        second.removeFromSuperview()
        XCTAssertEqual(send(.primaryDragged, 20, 20), [])
        XCTAssertEqual(send(.primaryDown, 20, 20), ["first primaryDown 10"])
        window.router.setPointer(.primaryDown, with: self, priority: .modal) { _ in .invoked }
        XCTAssertEqual(send(.primaryDown, 20, 20), [])
        XCTAssertEqual(send(.primaryDragged, 20, 20), [])
    }

    func testAMoveThatTheWindowTakesOnlyEntersAndLeaves() throws {
        window.root.addSubview(try view(at: CGRect(x: 10, y: 10, width: 100, height: 100)))
        window.router.setPointer(.moved, with: self, priority: .modal) { _ in .invoked }
        XCTAssertEqual(send(.moved, 20, 20), ["10,10"])
        XCTAssertEqual(send(.moved, 30, 30), [])
        XCTAssertEqual(send(.moved, 5, 5), ["gone"])
        window.router.removeAll(of: self)
        XCTAssertEqual(send(.moved, 20, 20), ["10,10"])
        XCTAssertEqual(send(.moved, 30, 30), ["20,20"])
    }

    func testAHostHearsWhenItsViewOrAViewAroundItIsHidden() throws {
        let around = LoomHostView(frame: window.root.bounds), view = try view(at: around.bounds)
        view.onHostHide = { [unowned self, unowned view] in heard.append("hidden \(view.isHiddenOrHasHiddenAncestor)") }
        view.onHostUnhide = { [unowned self, unowned view] in heard.append("shown \(!view.isHiddenOrHasHiddenAncestor)") }
        around.addSubview(view)
        window.root.addSubview(around)
        XCTAssertEqual(after { around.isHidden = true }, ["hidden true"])
        XCTAssertEqual(after { view.isHidden = true }, [])
        XCTAssertEqual(after { around.isHidden = false }, [])
        XCTAssertEqual(after { view.isHidden = false }, ["shown true"])
        around.isHidden = true
        XCTAssertEqual(after { view.removeFromSuperview() }, ["shown true"])
        XCTAssertEqual(after { around.addSubview(view) }, ["hidden true"])
    }

    func testAPictureAndATokenAreTakenWhereTheirElementIs() throws {
        LoomView.makeSurface = { Surface(plain: $0) }
        let source = "state query = \"\"\nstate top = 20\nVStack(alignment: .leading, spacing: 0) { Rect().frame(width: 100, height: top) TokenField(\"To\", text: $query, tokens: []).frame(width: 100, height: 40).id(\"people\") Spacer() }"
        let view = try view(source, at: CGRect(x: 10, y: 10, width: 100, height: 60)), other = try self.view(source, at: view.frame)
        let people = try XCTUnwrap(view.element(id: "people")), found = try XCTUnwrap(view.renderedImage(ofElement: "people", scale: 2))
        XCTAssertEqual(Self.text(found.frame), "0,20 100x40")
        XCTAssertNil(view.renderedImage(ofElement: "missing", scale: 2))
        XCTAssertNil(view.renderedImage(ofElement: "people", scale: 0))
        XCTAssertEqual((view.surface as? Surface)?.log, ["0,20 100x40 at 2"])
        XCTAssertEqual(view.tokenRect(people, token: 7).map(Self.text), "5,24 40x22")
        XCTAssertNil(view.tokenRect(people, token: 8))
        XCTAssertNil(other.tokenRect(people, token: 7))
        view.runtime.set("top", .int(10))
        XCTAssertEqual(view.tokenRect(people, token: 7).map(Self.text), "5,14 40x22")
    }

    func testASnapshotIsWrittenAsAPNGWithStraightColors() throws {
        XCTAssertNil(try view(at: CGRect(x: 0, y: 0, width: 2, height: 2)).snapshotPNG(scale: 1))
        LoomView.makeSurface = { Surface(plain: $0) }
        let view = try view(at: CGRect(x: 0, y: 0, width: 2, height: 2)), png = LoomView.withSoftwareSnapshot { view.snapshotPNG(scale: 1) }
        let pixels: [UInt8] = [30, 20, 10, 255, 100, 50, 25, 51, 0, 0, 0, 0, 3, 2, 1, 255]
        XCTAssertEqual(png, LoomPortablePNG.encodeRGBA(width: 2, height: 2, pixels: pixels).map { Data($0) })
    }

    func testAViewReadsTheEnvironmentItIsGiven() throws {
        let document = try LoomCompiler.compile("Text(tr(\"title\")).id(\"title\")")
        let first = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { "\($0)!" }), trust: .app)
        let second = LoomView(document: first.runtime.document, theme: .dark, environment: first.runtime.environment, trust: .app)
        XCTAssertEqual([first, second].map { $0.element(id: "title")?.style.text }, ["title!", "title!"])
        XCTAssertTrue(second.theme.isDark)
        XCTAssertEqual((second.runtime.environment as? ContextEnvironment)?.theme.isDark, true)
        XCTAssertEqual(LoomView(document: document, theme: .dark, trust: .app).element(id: "title")?.style.text, "title")
    }
}
#endif

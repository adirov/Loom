import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class DroppableField: LoomNativeControl {
    let view: NSView = {
        let field = NSTextView(frame: .zero)
        field.registerForDraggedTypes([.fileURL, .string])
        return field
    }()
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

private final class ShieldDraggingInfo: NSObject, NSDraggingInfo {
    let draggingPasteboard: NSPasteboard
    var draggingLocation: NSPoint
    weak var window: NSWindow?

    init(files: [String], location: NSPoint, window: NSWindow?) {
        draggingPasteboard = NSPasteboard(name: NSPasteboard.Name("loom.test.shield.\(UUID().uuidString)"))
        draggingPasteboard.clearContents()
        draggingPasteboard.writeObjects(files.map { URL(fileURLWithPath: $0) as NSURL })
        draggingLocation = location
        self.window = window
    }

    deinit { draggingPasteboard.releaseGlobally() }

    var draggingDestinationWindow: NSWindow? { window }
    var draggingSourceOperationMask: NSDragOperation { .copy }
    var draggedImageLocation: NSPoint { draggingLocation }
    var draggedImage: NSImage? { nil }
    var draggingSource: Any? { nil }
    var draggingSequenceNumber: Int { 1 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation: NSDraggingFormation = .default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
}

final class DropShieldTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomView {
        let view = try loomView(source, width: 300, height: 200, trust: .app)
        view.backgroundToken = "clear"
        view.media = { _, _ in DroppableField() }
        keepWindow(view, deferred: true)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func scene(raised: Bool) -> String {
        """
        state shielded = true
        state count = -1
        state dropped = []
        ZStack(alignment: .topLeading) {
            Media("field").frame(width: 200, height: 60).margin(leading: 20, top: 120).id("field")
            if shielded {
                ZStack {
                    Rect().frame(width: 100, height: 40).onDrop { dropped = files }.id("card")
                }.padding(top: 10).frame(width: 260, height: 190).margin(leading: 10, top: 0).hitThrough()\(raised ? ".aboveNatives()" : "")
                    .dropKinds("files").onDropHover { count = hovering ? files.count : -1 }.id("zone")
            }
        }.frame(width: 300, height: 200)
        """
    }

    private func drag(_ view: LoomView, _ point: CGPoint) -> ShieldDraggingInfo {
        ShieldDraggingInfo(files: ["/tmp/a.jpg", "/tmp/b.mov"], location: view.convert(point, to: nil), window: view.window)
    }

    func testARaisedDropTargetPutsAShieldOverTheNativeViewsInItsFrame() throws {
        let view = try makeView(scene(raised: true))
        let shield = try XCTUnwrap(view.dropShield)
        XCTAssertTrue(view.subviews.last === shield)
        XCTAssertEqual(shield.frame, CGRect(x: 10, y: 0, width: 260, height: 190))
        XCTAssertTrue(shield.registeredDraggedTypes.contains(.fileURL))
        XCTAssertFalse(shield.registeredDraggedTypes.contains(.string), "a text drag over the field still reaches the field")
        let field = try XCTUnwrap(view.subviews.first { $0 is NSTextView })
        XCTAssertLessThan(try XCTUnwrap(view.subviews.firstIndex(of: field)), try XCTUnwrap(view.subviews.firstIndex(of: shield)))
        XCTAssertNil(shield.hitTest(NSPoint(x: 50, y: 150)))
    }

    func testADropTargetThatIsNotRaisedLeavesNativeViewsTheirDrags() throws {
        let view = try makeView(scene(raised: false))
        XCTAssertNil(view.dropShield)
    }

    func testTheShieldHandsDragsOverANativeViewToTheDocument() throws {
        let view = try makeView(scene(raised: true))
        let shield = try XCTUnwrap(view.dropShield)
        let overField = CGPoint(x: 60, y: 150)
        XCTAssertEqual(shield.draggingEntered(drag(view, overField)), .copy)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(2))
        let card = view.rect(of: try XCTUnwrap(view.element(id: "card")))
        let drop = drag(view, CGPoint(x: card.midX, y: card.midY))
        XCTAssertEqual(shield.draggingUpdated(drop), .copy)
        XCTAssertTrue(shield.prepareForDragOperation(drop))
        XCTAssertTrue(shield.performDragOperation(drop))
        XCTAssertEqual(view.runtime.value(of: "dropped"), .list([.string("/tmp/a.jpg"), .string("/tmp/b.mov")]))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(-1))
    }

    func testFilesComeFromTheirAddressesOrFromTheOldListOfNames() {
        let board = NSPasteboard(name: NSPasteboard.Name("loom.test.names.\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        board.clearContents()
        board.writeObjects([URL(fileURLWithPath: "/tmp/a.png") as NSURL])
        XCTAssertEqual(LoomDropContents(board).files, ["/tmp/a.png"])
        board.declareTypes([LoomDropContents.filenames], owner: nil)
        board.setPropertyList(["/tmp/old.png"], forType: LoomDropContents.filenames)
        XCTAssertEqual(LoomDropContents(board).files, ["/tmp/old.png"])
    }

    func testTheShieldGoesAwayWithItsDropTarget() throws {
        let view = try makeView(scene(raised: true))
        let shield = try XCTUnwrap(view.dropShield)
        view.runtime.set("shielded", .bool(false))
        view.updateNow()
        XCTAssertNil(view.dropShield)
        XCTAssertNil(shield.superview)
        XCTAssertTrue(shield.registeredDraggedTypes.isEmpty)
    }
}

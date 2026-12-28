import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeControlRetireTests: XCTestCase {
    private final class ReentrantInput: LoomNativeTextInput {
        static var onDeinit: (() -> Void)?
        let field = NSTextField()
        var onSubmit: ((String) -> Void)?
        var view: NSView { field }
        var responder: NSResponder? { field }
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        func frame(for rect: CGRect) -> CGRect { rect }
        func shake() {}
        deinit { ReentrantInput.onDeinit?() }
    }

    private final class ReentrantMedia: EmptyControl {
        static var onDeinit: (() -> Void)?
        deinit { ReentrantMedia.onDeinit?() }
    }

    override func tearDown() {
        ReentrantInput.onDeinit = nil
        ReentrantMedia.onDeinit = nil
        super.tearDown()
    }

    private var reentered = 0

    private func input(_ source: String) throws -> (LoomView, NSWindow, LoomUIContext) {
        let doc = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.nativeControls = [.textField]
        context.makeNativeControl = { element, _ in element.kind == .textField ? ReentrantInput() : nil }
        let view = LoomView(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 240, height: 120))
        let window = makeWindow(view, frame: NSRect(x: 0, y: 0, width: 240, height: 120), style: [.titled])
        view.updateNow()
        XCTAssertEqual(view.natives.count, 1)
        ReentrantInput.onDeinit = { [weak self, weak view] in
            self?.reentered += 1
            view?.updateNow()
        }
        return (view, window, context)
    }

    func testAControlWhoseDeinitUpdatesTheViewIsReleasedAfterAContextRefresh() throws {
        let source = """
        state typed = "a"
        VStack {
            TextField("first", text: $typed).id("first").frame(height: 16)
            Text("tail").id("tail")
        }
        """
        let (view, window, context) = try input(source)
        view.update(context: context)
        XCTAssertEqual(reentered, 0)

        awaitMain()
        XCTAssertEqual(reentered, 1)
        window.close()
    }

    func testAPooledMediaControlWhoseDeinitUpdatesTheViewIsReleasedAfterTheUpdate() throws {
        let first = try Document(data: LoomCompiler.compile(#"VStack { Media("clip").id("clip").frame(width: 40, height: 40) }"#, trust: .app).encoded())
        let second = try Document(data: LoomCompiler.compile(#"VStack { Text("no media").id("text") }"#, trust: .app).encoded())
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let view = LoomView(document: first, context: context, frame: NSRect(x: 0, y: 0, width: 240, height: 120))
        view.media = { _, _ in ReentrantMedia() }
        let window = makeWindow(view, frame: NSRect(x: 0, y: 0, width: 240, height: 120), style: [.titled])
        view.updateNow()
        XCTAssertEqual(view.natives.count, 1)

        var reentered = 0
        ReentrantMedia.onDeinit = { [weak view] in
            reentered += 1
            view?.updateNow()
        }
        view.update(context: context, document: second)
        view.updateNow()
        XCTAssertEqual(view.natives.count, 0)
        XCTAssertEqual(reentered, 0)

        awaitMain()
        XCTAssertEqual(reentered, 1)
        window.close()
    }

    func testAControlWhoseDeinitUpdatesTheViewIsReleasedAfterTheUpdate() throws {
        let source = """
        state show = true
        state typed = "a"
        VStack {
            if show {
                TextField("first", text: $typed).id("first").frame(height: 16)
            }
            Text("tail").id("tail")
        }
        """
        let (view, window, _) = try input(source)
        view.runtime.set("show", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.natives.count, 0)
        XCTAssertEqual(reentered, 0)

        awaitMain()
        XCTAssertEqual(reentered, 1)
        window.close()
    }
}

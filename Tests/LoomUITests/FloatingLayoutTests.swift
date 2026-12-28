import AppKit
import XCTest
import LoomCompiler
@testable import LoomUI

final class FloatingLayoutTests: XCTestCase {
    private func page(_ source: String = "Rect().fill(.background)") throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 320, height: 240), trust: .app)
    }

    private func host(_ page: LoomView) -> NSWindow {
        let window = makeWindow(page, frame: page.bounds)
        page.updateNow()
        addTeardownBlock { window.close() }
        return window
    }

    func testSheetGrowsBackAndTheFooterCoversTheScroll() throws {
        let parent = try page()
        let body = try page("ScrollView { Rect().fill(.background).frame(width: 120, height: 400) }.fillWidth().fillHeight()")
        body.updateNow()
        body.setScrollInsets(top: 8, bottom: 5)
        let footer = try page()
        let modal = LoomModalView.present(body, size: CGSize(width: 400, height: 200), in: parent, style: .init(sheet: .bottom), animated: false)
        defer { modal.close(.noneDelayed(0)) }
        modal.setFooter(footer, height: 48)
        XCTAssertEqual(modal.containerFrame, CGRect(x: 0, y: 40, width: 320, height: 200))
        XCTAssertEqual(body.frame, CGRect(x: 0, y: 0, width: 320, height: 200))
        XCTAssertEqual(footer.frame, CGRect(x: 0, y: 152, width: 320, height: 48))
        XCTAssertEqual(body.firstScroll()?.contentInsetTop, 8)
        XCTAssertEqual(body.firstScroll()?.contentInsetBottom, 53)
        modal.view.setFrameSize(CGSize(width: 500, height: 160))
        XCTAssertEqual(modal.containerFrame, CGRect(x: 50, y: 0, width: 400, height: 160))
        XCTAssertEqual(footer.frame, CGRect(x: 0, y: 112, width: 400, height: 48))
        modal.resize(CGSize(width: 240, height: 120), animated: false)
        XCTAssertEqual(modal.containerFrame, CGRect(x: 130, y: 40, width: 240, height: 120))
        body.setScrollInsets(top: 7, bottom: 11)
        XCTAssertEqual(body.firstScroll()?.contentInsetTop, 7)
        XCTAssertEqual(body.firstScroll()?.contentInsetBottom, 59)
        modal.setFooter(nil)
        XCTAssertNil(footer.superview)
        XCTAssertEqual(body.firstScroll()?.contentInsetBottom, 11)
        modal.setFooter(footer, height: 30)
        modal.close(.noneDelayed(0))
        XCTAssertNil(footer.superview)
        XCTAssertEqual(body.firstScroll()?.contentInsetBottom, 11)
    }

    func testPopoverFlipsTracksAndClosesWhenItsAnchorDisappears() throws {
        let source = try page("""
        state shown = true
        state y = 200
        ZStack(alignment: .topLeading) {
            if shown { Rect().fill(.accent).frame(width: 20, height: 20).offset(x: 10, y: y).id("target") }
        }.background(.accent).fillWidth().fillHeight()
        """)
        let window = host(source)
        let content = try page()
        let size = CGSize(width: 112, height: 80)
        XCTAssertNil(source.presentPopover(content, at: "missing", size: size))
        let modal = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        let held = try XCTUnwrap(source.popoverLocation("target"))
        var closed = 0
        modal.onDisappear = { closed += 1 }
        defer { modal.close(.noneDelayed(0)) }
        XCTAssertEqual(modal.containerFrame, CGRect(x: 0, y: 112, width: 112, height: 80))
        let arrow = try XCTUnwrap(modal.popover?.pointer?.layer)
        XCTAssertEqual(arrow.frame, CGRect(x: 12, y: 80, width: 16, height: 8))
        CATransaction.flush()
        let image = try XCTUnwrap(source.renderedImage(of: source.bounds, scale: 1))
        let pixels = NSBitmapImageRep(cgImage: image)
        let base = try XCTUnwrap(pixels.colorAt(x: 20, y: 193))
        let outside = try XCTUnwrap(pixels.colorAt(x: 13, y: 198))
        XCTAssertGreaterThan(base.redComponent, outside.redComponent + 0.3)
        source.runtime.set("y", .int(10))
        source.updateNow()
        XCTAssertEqual(modal.containerFrame.minY, 38)
        XCTAssertEqual(arrow.frame.minY, -8)
        modal.onPopoverKey = { $0 == 125 }
        XCTAssertTrue(modal.routeKey(125))
        XCTAssertFalse(modal.routeKey(36))
        source.runtime.set("shown", .bool(false))
        source.updateNow()
        XCTAssertFalse(modal.isPresented)
        XCTAssertNil(source.anchoredPopover)
        XCTAssertNil(content.superview)
        source.runtime.set("shown", .bool(true))
        source.updateNow()
        XCTAssertNil(held()); XCTAssertEqual(closed, 1)
        let next = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        XCTAssertTrue(next.isClosing)
    }

    func testPopoverTracksOnlyTheVisiblePartOfAScrolledAnchor() throws {
        let source = try page("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 20, height: 20).id("target")
                    Rect().frame(width: 20, height: 240)
                }
            }.frame(width: 100, height: 80).offset(x: 60, y: 80).id("list")
        }.fillWidth().fillHeight()
        """)
        _ = host(source)
        let list = try XCTUnwrap(source.element(id: "list"))
        let content = try page()
        let size = CGSize(width: 64, height: 40)
        let modal = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, edge: .right, animated: false))
        defer { modal.close(.noneDelayed(0)) }
        let top = source.rect(of: list).minY
        XCTAssertEqual(modal.containerFrame.midY, top + 10)
        source.scroll(list, by: 10)
        XCTAssertEqual(modal.containerFrame.midY, top + 5)
        source.scroll(list, by: 20)
        XCTAssertFalse(modal.isPresented)
        XCTAssertNil(content.superview)
        XCTAssertNil(source.presentPopover(try page(), at: "target", size: size, animated: false))
        source.scroll(list, by: -30)
        let reopened = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        reopened.close(.noneDelayed(0))
    }

    func testClippedAnchorCannotReplaceAnOpenPopover() throws {
        let source = try page("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 20, height: 20).offset(x: 80).id("clipped")
            }.frame(width: 60, height: 40).clip()
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 20, height: 20).offset(x: 80).id("visible")
            }.frame(width: 60, height: 40).offset(y: 80)
        }.fillWidth().fillHeight()
        """)
        _ = host(source)
        let size = CGSize(width: 80, height: 40)
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "visible", size: size, animated: false))
        defer { modal.close(.noneDelayed(0)) }
        XCTAssertNil(source.presentPopover(try page(), at: "clipped", size: size, animated: false))
        XCTAssertTrue(modal.isPresented)
    }

    func testPopoverFollowsItsHostWithoutConsumingAModalSource() throws {
        let parent = try page()
        let source = try page("Rect().fill(.accent).frame(width: 20, height: 20).id(\"target\")")
        source.setFrameSize(CGSize(width: 60, height: 40))
        source.setFrameOrigin(CGPoint(x: 80, y: 30))
        parent.addSubview(source)
        _ = host(parent)
        source.updateNow()
        let owner = LoomPresentationHost(frame: source.bounds)
        parent.addSubview(owner)
        LoomModalMorphContext.registerOwner(owner)
        defer { LoomModalMorphContext.clearOwner(owner) }
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 80, height: 40), animated: false))
        XCTAssertTrue(LoomModalMorphContext.consumeOwner() === owner)
        let start = modal.containerFrame
        source.setFrameOrigin(CGPoint(x: 120, y: 50))
        XCTAssertEqual(modal.containerFrame, start.offsetBy(dx: 40, dy: 20))
        source.isHidden = true
        XCTAssertFalse(modal.isPresented)
    }

    func testPreviewDeclinesAccessibilityFocusUntilDetached() throws {
        let source = try page()
        let window = host(source)
        let body = try page("""
        VStack {
            KeyEntry(text: "1", selection: [0, 0]).id("entry")
            TimePicker(time: ["hours": 1, "minutes": 2]).id("time")
            CodeField(count: 4).id("code")
        }
        """)
        source.addSubview(body)
        body.updateNow()
        let entry = try XCTUnwrap(body.element(id: "entry")?.renderObject as? KeyEntryLayer)
        let time = try XCTUnwrap(body.element(id: "time")?.renderObject as? TimePickerLayer)
        let code = try XCTUnwrap(body.element(id: "code")?.renderObject as? CodeFieldLayer)
        let fields: [(NSAccessibilityElement, LoomKeyFieldResponder)] = [
            (entry.accessibilityEntry, entry.responder),
            (try XCTUnwrap(time.fieldAccessibilityElements.first), time.responder),
            (try XCTUnwrap(code.accessibilityCells.first), code.responder)
        ]
        XCTAssertTrue(fields.allSatisfy { $0.1.acceptsFirstResponder })
        let preview = LoomModalView.present(body, size: source.bounds.size, in: source, animated: false, options: .preserveFocus)
        for (field, responder) in fields {
            XCTAssertTrue(window.makeFirstResponder(source))
            XCTAssertFalse(responder.acceptsFirstResponder, String(describing: field))
            XCTAssertFalse(responder.becomeFirstResponder(), String(describing: field))
            field.setAccessibilityFocused(true)
            XCTAssertTrue(window.firstResponder === source)
        }
        preview.close(.noneDelayed(0))
        source.addSubview(body)
        for (field, responder) in fields {
            field.setAccessibilityFocused(true)
            XCTAssertTrue(window.firstResponder === responder, String(describing: field))
        }
    }

    func testPreviewLeavesKeysFocusAndHitsWithTheWindow() throws {
        let source = try page()
        let window = host(source)
        XCTAssertTrue(window.makeFirstResponder(source))
        let previousTarget = LoomModalView.resolveWindowTarget
        let previousEscape = LoomModalView.installWindowEscapeHandler
        defer {
            LoomModalView.resolveWindowTarget = previousTarget
            LoomModalView.installWindowEscapeHandler = previousEscape
        }
        LoomModalView.resolveWindowTarget = { _ in XCTFail("A preview cannot activate an overlay window"); return nil }
        LoomModalView.installWindowEscapeHandler = { _, _ in XCTFail("Unexpected Escape binding"); return nil }
        let body = try page(#"TextField("Name").secretField("name").id("name")"#)
        let footer = try page(#"CodeField(count: 4).secretField("code").id("code")"#)
        let preview = try XCTUnwrap(LoomModalView.present(body, size: CGSize(width: 100, height: 80), for: window,
                                                         style: .init(dim: nil, visualEffect: true), animated: false,
                                                         options: [.preserveFocus, .contentBelowBackground, .redirectMouseAfterClosing]))
        defer { preview.close(.noneDelayed(0)) }
        XCTAssertTrue(preview.isPresented)
        XCTAssertFalse(LoomModalView.hasModals(in: window))
        XCTAssertFalse(preview.routeKey(53))
        XCTAssertFalse(body.acceptsFirstResponder)
        preview.setFooter(footer, height: 40)
        for (page, id) in [(body, "name"), (footer, "code")] {
            page.updateNow()
            XCTAssertTrue(page.secretField(id).isAttached)
            XCTAssertNil(page.firstTextInputResponder())
            XCTAssertNil(page.textInputResponder(id: id))
            XCTAssertFalse(page.focusField(id: id))
            XCTAssertFalse(page.secretField(id).focus())
            page.moveFocus(forward: true)
            page.secretField(id).submit()
            XCTAssertTrue(window.firstResponder === source)
        }
        for point in [CGPoint(x: 12, y: 10), CGPoint(x: 160, y: 120)] {
            XCTAssertNil(preview.view.hitTest(point))
            XCTAssertTrue(source.hitTest(point) === source)
        }
        XCTAssertTrue(preview.isPresented)
        NotificationCenter.default.post(name: NSWindow.willCloseNotification, object: window)
        XCTAssertFalse(preview.isPresented)
        XCTAssertTrue(body.acceptsFirstResponder)
        XCTAssertNotNil(body.firstTextInputResponder())
        XCTAssertNotNil(footer.textInputResponder(id: "code"))
        XCTAssertTrue(window.firstResponder === source)
        let document = try LoomCompiler.compile(#"Media("modal:content").fillWidth().fillHeight().id("modal.content")"#)
        let chrome = LoomDocumentModal.Chrome(document: document, state: [:], context: .init(theme: .light, localize: { $0 }))
        weak var mounted: LoomDocumentModalView?
        autoreleasepool {
            let root = LoomDocumentModalView(frame: source.bounds, chrome: chrome)
            mounted = root
            root.isPassivePreview = true
            source.addSubview(root.view)
            root.contentView.addSubview(body)
        }
        XCTAssertNotNil(mounted)
        XCTAssertTrue(body.window === window)
        XCTAssertNil(body.firstTextInputResponder())
        XCTAssertFalse(body.secretField("name").focus())
        XCTAssertTrue(source.hitTest(CGPoint(x: 160, y: 120)) === source)
        XCTAssertTrue(window.firstResponder === source)
        mounted?.view.removeFromSuperview()
        XCTAssertNil(mounted)
    }

    func testMorphKeepsTheOriginalContainerUntilTheNextUpdate() throws {
        let document = try LoomCompiler.compile("""
        state shown = true
        state boxWidth = 80
        ZStack(alignment: .topLeading) {
            if shown { Rect().fill(.accent).frame(width: boxWidth, height: 40).id("modal.container") }
        }.fillWidth().fillHeight()
        """)
        let chrome = LoomDocumentModal.Chrome(document: document, state: [:], context: .init(theme: .light, localize: { $0 }))
        let modal = LoomDocumentModalView(frame: CGRect(x: 0, y: 0, width: 320, height: 240), chrome: chrome)
        let host = modal.containerHost
        let original = try XCTUnwrap(modal.containerElement)
        XCTAssertTrue(host.superview === modal.loomView)
        XCTAssertTrue(host.element === original)

        modal.isMorphing = true
        modal.set(["shown": .bool(false)])
        XCTAssertNil(modal.containerElement)
        XCTAssertTrue(host.superview === modal.loomView)
        modal.set(["shown": .bool(true)])
        let replacement = try XCTUnwrap(modal.containerElement)
        XCTAssertFalse(replacement === original)
        XCTAssertTrue(host.element === original)

        modal.isMorphing = false
        modal.set(["boxWidth": .int(120)])
        XCTAssertTrue(host.element === replacement)
        XCTAssertEqual(host.frame.width, 120)

        modal.set(["shown": .bool(false)])
        XCTAssertNil(host.superview)
        XCTAssertTrue(modal.loomView.renderer.presentations.isEmpty)
        modal.set(["shown": .bool(true)])
        let restored = try XCTUnwrap(modal.containerElement)
        XCTAssertTrue(host.superview === modal.loomView)
        XCTAssertTrue(host.element === restored)
    }

    func testPopoverExitIsIndependentOfOutsideClicks() throws {
        let source = try page(#"ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).id("target") }.fillWidth().fillHeight()"#)
        let window = host(source)
        let event = try XCTUnwrap(NSEvent.enterExitEvent(with: .mouseExited, location: .zero, modifierFlags: [], timestamp: 0,
                                                         windowNumber: window.windowNumber, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil))
        for closes in [false, true] {
            let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 112, height: 80),
                                                           transient: false, closeOnMouseExit: closes, animated: false))
            defer { modal.close(.noneDelayed(0)) }
            XCTAssertEqual(modal.containerView.trackingAreas.filter { $0.owner === modal.view }.map(\.options),
                           closes ? [[.mouseEnteredAndExited, .inVisibleRect, .activeInKeyWindow]] : [])
            modal.view.mouseExited(with: event)
            XCTAssertEqual(modal.isClosing, closes)
            XCTAssertNil(modal.popover?.exitArea)
            XCTAssertFalse(modal.containerView.trackingAreas.contains { $0.owner === modal.view })
        }
    }

    func testHorizontalEdgesAndEscape() throws {
        let source = try page("ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).id(\"target\") }.fillWidth().fillHeight()")
        let window = host(source)
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 500, height: 200), edge: .left, arrow: false, transient: false, animated: false))
        XCTAssertEqual(modal.containerFrame, CGRect(x: 20, y: 0, width: 300, height: 200))
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        XCTAssertFalse(modal.isClosing)
        XCTAssertTrue(modal.routeKey(53))
        XCTAssertTrue(modal.isClosing)
    }

    func testAPopoverStaysAtItsAnchorWhenTheWindowIsResizedInOneStep() throws {
        for fillsWindow in [true, false] {
            for width in [160, 600] as [CGFloat] {
                let source = try page("""
                HStack { Spacer(); Rect().frame(width: 40, height: 20).id("target") }.fillWidth()
                """)
                let window = host(source)
                if !fillsWindow {
                    let root = NSView(frame: source.bounds)
                    window.contentView = root
                    source.autoresizingMask = [.width, .height]
                    root.addSubview(source)
                    source.updateNow()
                }
                let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 80, height: 40), transient: false, animated: false))
                defer { modal.close(.noneDelayed(0)) }
                window.setContentSize(NSSize(width: width, height: 240))
                RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                XCTAssertTrue(modal.isPresented, "fills the window \(fillsWindow), width \(width)")
                XCTAssertEqual(modal.containerFrame.maxX, width, "fills the window \(fillsWindow)")
                source.setFrameOrigin(NSPoint(x: 2000, y: 0))
                RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                XCTAssertFalse(modal.isPresented, "the anchor left the window")
            }
        }
    }
}

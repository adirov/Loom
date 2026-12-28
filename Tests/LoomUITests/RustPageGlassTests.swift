import AppKit
import XCTest
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class RustPageGlassTests: XCTestCase {
    private var saved: (Bool, () -> Bool, CGColorSpace?, Bool)!

    override func setUpWithError() throws {
        saved = (LoomMetalGlass.enabled, LoomMetalGlass.reduceTransparency, LoomMetalGlass.workingSpace, LoomMetalGlass.stills)
        LoomMetalGlass.enabled = true
        LoomMetalGlass.reduceTransparency = { false }
        LoomMetalGlass.workingSpace = nil
        LoomMetalGlass.stills = true
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        guard #available(macOS 10.14, *), LoomMetalGlassPipelines.shared != nil else { throw XCTSkip("Metal glass pipelines unavailable") }
    }

    override func tearDown() {
        (LoomMetalGlass.enabled, LoomMetalGlass.reduceTransparency, LoomMetalGlass.workingSpace, LoomMetalGlass.stills) = saved
    }

    private func mount(_ source: String) throws -> (LoomView, NSWindow) {
        let view = try loomView(source, width: 400, height: 300, encoded: true)
        let window = makeWindow(view)
        view.updateNow()
        XCTAssertEqual(view.rustPage?.isLive, true)
        return (view, window)
    }

    private func glass(_ view: LoomView, _ id: String) throws -> LoomMetalGlass {
        try XCTUnwrap(try layer(view, id).surface?.metalGlass, id)
    }

    private func drawn(_ view: LoomView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.rustPage?.layers(id: id).first, id)
    }

    private func isInside(_ layer: CALayer, _ holder: CALayer) -> Bool {
        sequence(first: layer, next: \.superlayer).contains { $0 === holder }
    }

    func testMembersShareOneGroupThatHoldsTheirContent() throws {
        for spacing in [0, 8] {
            let (view, window) = try mount("""
            state extra = false
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    ZStack { Rect().fill("#FF0000").frame(width: 20, height: 20).id("dot") }.frame(width: 100, height: 100).glass(radius: 20).offset(x: 20, y: 20).id("a")
                    ZStack {}.frame(width: 100, height: 100).glass(radius: 20).offset(x: 130, y: 20).id("b")
                    if extra { ZStack {}.frame(width: 60, height: 60).glass(radius: 20).offset(x: 20, y: 130).id("c") }
                }.frame(width: 300, height: 200).glassGroup(spacing: \(spacing))
            }.frame(width: 400, height: 300)
            """)
            defer { window.close() }
            let a = try glass(view, "a"), group = try XCTUnwrap(a.group)
            let owner = try XCTUnwrap(group.owner as? LoomLayer)
            XCTAssertTrue(try glass(view, "b").group === group)
            XCTAssertTrue(group !== a.own)
            XCTAssertEqual(group.spacing, CGFloat(spacing))
            XCTAssertTrue(group.output.superlayer === owner)
            for id in ["a", "b", "dot"] { XCTAssertTrue(isInside(try drawn(view, id), owner), id) }
            XCTAssertTrue(isInside(try drawn(view, "dot"), try layer(view, "a")))
            set(view, "extra", .bool(true))
            XCTAssertTrue(try glass(view, "c").group === group)
            XCTAssertEqual(group.current.count, 3)
            set(view, "extra", .bool(false))
            XCTAssertEqual(group.current.count, 2)
        }
    }

    func testALoneLensingGlassHoldsItsContentAndKeepsItClickable() throws {
        let (view, window) = try mount("""
        state lensing = false
        state x = 0
        state count = 0
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().fill("#FF0000").frame(width: 200, height: 150).onTap { count = count + 1 }.id("button")
            }.frame(width: 200, height: 150).glass(radius: 12, contentLensing: lensing).offset(x: 100 + x, y: 75).id("glass")
        }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        let holder = try layer(view, "glass")
        func place() throws -> CGRect {
            let button = try drawn(view, "button")
            return button.convert(button.bounds, to: view.content)
        }
        XCTAssertFalse(isInside(try drawn(view, "button"), holder))
        let flat = try place()
        for lensing in [true, false, true] {
            set(view, "lensing", .bool(lensing))
            XCTAssertEqual(isInside(try drawn(view, "button"), holder), lensing)
            XCTAssertEqual(try place(), flat)
        }
        set(view, "x", .int(30))
        XCTAssertTrue(isInside(try drawn(view, "button"), holder))
        XCTAssertEqual(try place(), flat.offsetBy(dx: 30, dy: 0))
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let mouse = event(view, type, CGPoint(x: 200, y: 150))
            if type == .leftMouseDown { view.mouseDown(with: mouse) } else { view.mouseUp(with: mouse) }
        }
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
    }

    func testGroupSpacingAndMemberRadiusAnimate() throws {
        let (view, window) = try mount("""
        state wide = false
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack {}.frame(width: 80, height: 80).cornerRadius(wide ? 40 : 8).glass().offset(x: 20, y: 20).animation(duration: 1, curve: "linear").id("a")
                ZStack {}.frame(width: 80, height: 80).glass(radius: 20).offset(x: 130, y: 20)
            }.frame(width: 300, height: 200).glassGroup(spacing: wide ? 40 : 0).animation(duration: 1, curve: "linear")
        }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        let page = try XCTUnwrap(view.rustPage), a = try glass(view, "a"), group = try XCTUnwrap(a.group)
        XCTAssertEqual(group.spacing, 0)
        XCTAssertEqual(a.look.radius, 8)
        let start = Date().timeIntervalSince1970
        func show(_ time: Double) {
            page.clock = { start + time }
            page.sync(.motion)
            page.flushPendingSync()
        }
        page.clock = { start }
        set(view, "wide", .bool(true))
        show(0.5)
        XCTAssertEqual(group.spacing, 20, accuracy: 4)
        XCTAssertEqual(a.look.radius, 24, accuracy: 4)
        XCTAssertTrue(a.group === group)
        show(1.5)
        XCTAssertEqual(group.spacing, 40, accuracy: 0.001)
        XCTAssertEqual(a.look.radius, 40, accuracy: 0.001)
    }
}

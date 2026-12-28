import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LayerMotionTests: XCTestCase {
    @MainActor private func host(_ source: String, width: CGFloat = 80, height: CGFloat = 80) throws -> (LoomView, NSWindow) {
        let document = try LoomCompiler.compile(source, trust: .user)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: width, height: height), trust: .user)
        let window = makeWindow(view)
        view.updateNow()
        return (view, window)
    }

    @MainActor private func layer(_ view: LoomView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer)
    }

    @MainActor func testAReusedLayerMovesFromItsNewPlaceNotFromItsPreviousElement() throws {
        let (view, window) = try host("""
        state shown = false
        state x = 0
        state length = 0
        ZStack(alignment: .topLeading) {
            if !shown {
                ZStack { Text("a") }.frame(width: 12, height: 14).clip().margin(leading: 60, top: 50).animation(duration: length).id("old")
            }
            if shown {
                ZStack { Text("b") }.frame(width: 40 + x, height: 30).clip().margin(leading: x, top: 4).animation(duration: length).id("new")
            }
        }
        """)
        defer { window.close() }
        window.orderFrontRegardless()
        let old = try layer(view, "old")
        CATransaction.flush()
        CATransaction.begin()
        set(view, "shown", .bool(true))
        let reused = try layer(view, "new")
        XCTAssertTrue(reused === old)
        view.runtime.set("length", .double(0.2))
        set(view, "x", .double(10))
        let position = try XCTUnwrap(reused.animation(forKey: "position") as? CABasicAnimation)
        let bounds = try XCTUnwrap(reused.animation(forKey: "bounds") as? CABasicAnimation)
        let from = try XCTUnwrap(position.fromValue as? NSValue).pointValue, size = try XCTUnwrap(bounds.fromValue as? NSValue).rectValue.size
        XCTAssertEqual(size, CGSize(width: 40, height: 30))
        XCTAssertEqual(from.x - size.width / 2, 0)
        reused.removeAllAnimations()
        CATransaction.commit()
        CATransaction.flush()
        set(view, "x", .double(20))
        let next = try XCTUnwrap(reused.animation(forKey: "bounds") as? CABasicAnimation)
        XCTAssertEqual((next.fromValue as? NSValue)?.rectValue.size, CGSize(width: 50, height: 30))
    }

    private static let shine = ##"""
    state tint = "#FF0000"
    state angle = 0.25
    state fade = 1
    func spin() = [cos(angle), sin(angle), 0, 0, -sin(angle), cos(angle), 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
    ZStack(alignment: .topLeading) {
        Rect().background(tint).frame(width: 30, height: 30).id("shine")
        ZStack {
            Rect().background("#0000FF").frame(width: 10, height: 10)
            Text("x").font(size: 9)
        }.frame(width: 40, height: 40).transform(matrix: spin()).opacity(fade).offset(x: 20, y: 20).id("box")
    }
    """##

    @MainActor func testALiteralBackgroundChangeRecolorsTheLayerWithoutTheFullRender() throws {
        let (view, window) = try host(LayerMotionTests.shine)
        defer { window.close() }
        let renders = view.renderer.renders
        #if !LOOM_NO_SWIFT_ENGINE
        let motion = view.renderer.motionRenders
        let recolors = view.renderer.recolorRenders
        #endif
        set(view, "tint", .string("#00FF00"))
        XCTAssertEqual(view.renderer.renders, renders)
        #if !LOOM_NO_SWIFT_ENGINE
        XCTAssertEqual(view.renderer.motionRenders, motion + 1)
        XCTAssertEqual(view.renderer.recolorRenders, recolors + 1)
        #endif
        XCTAssertEqual(try layer(view, "shine").backgroundColor, view.renderer.theme.colorOrNil(.rgba(0x00FF00FF)))
    }

    @MainActor func testColorAnimationFadesTheShadowWhileTheFrameSnaps() throws {
        let (view, window) = try host("""
        state covered = false
        ZStack(alignment: .topLeading) {
            Text("12").font(size: 14).shadow(color: "#000000", radius: 2, x: 0, y: 1, opacity: covered ? 0.42 : 0, path: false)
                .colorAnimation(duration: 0.45, curve: "easeInOut").margin(leading: covered ? 10 : 0).id("label")
        }
        """)
        defer { window.close() }
        let label = try layer(view, "label")
        XCTAssertNil(label.animation(forKey: "shadowOpacity"))
        set(view, "covered", .bool(true))
        XCTAssertEqual(label.shadowOpacity, 0.42, accuracy: 1e-6)
        let fade = try XCTUnwrap(label.animation(forKey: "shadowOpacity") as? CABasicAnimation)
        XCTAssertEqual(fade.duration, 0.45, accuracy: 1e-9)
        XCTAssertEqual((fade.fromValue as? NSNumber)?.doubleValue ?? -1, 0, accuracy: 1e-6)
        XCTAssertNil(label.animation(forKey: "position"))
    }

    @MainActor func testColorAnimationOnATextAddsNoOtherAnimationWhenItsTextChanges() throws {
        func animations(fading: Bool) throws -> [String] {
            let (view, window) = try host("""
            state amount = "12"
            state covered = false
            ZStack(alignment: .topLeading) {
                Text(amount).font(size: 22, weight: .semibold, design: .rounded).monospaced("digits")
                    .shadow(color: "#000000", radius: 2, x: 0, y: 1, opacity: covered ? 0.42 : 0, path: false)\(fading ? ".colorAnimation(duration: 0.45, curve: \"easeInOut\")" : "")
                    .margin(leading: covered ? 4 : 0).id("label")
            }
            """, width: 200)
            defer { window.close() }
            view.runtime.set("amount", .string("9,876.54"))
            set(view, "covered", .bool(true))
            var keys: [String] = []
            func collect(_ layer: CALayer, _ path: String) {
                keys += (layer.animationKeys() ?? []).filter { $0 != "shadowOpacity" }.map { path + ":" + $0 }
                for (index, sublayer) in (layer.sublayers ?? []).enumerated() { collect(sublayer, path + "/\(index)") }
            }
            collect(try layer(view, "label"), "")
            return keys.sorted()
        }
        XCTAssertEqual(try animations(fading: true), try animations(fading: false))
    }

    @MainActor func testAThemedBackgroundChangeStillTakesTheFullRender() throws {
        let (view, window) = try host(LayerMotionTests.shine)
        defer { window.close() }
        let renders = view.renderer.renders
        set(view, "tint", .string("accent"))
        XCTAssertEqual(view.renderer.renders, renders + 1)
    }

    @MainActor func testAMatrixAndOpacityChangeMovesAWholeContainerWithoutTheFullRender() throws {
        let (view, window) = try host(LayerMotionTests.shine)
        defer { window.close() }
        let renders = view.renderer.renders
        #if !LOOM_NO_SWIFT_ENGINE
        let motion = view.renderer.motionRenders
        #endif
        view.runtime.set("angle", .double(1.1))
        set(view, "fade", .double(0.5))
        XCTAssertEqual(view.renderer.renders, renders)
        #if !LOOM_NO_SWIFT_ENGINE
        XCTAssertEqual(view.renderer.motionRenders, motion + 1)
        #endif
        let (fresh, freshWindow) = try host(LayerMotionTests.shine.replacingOccurrences(of: "angle = 0.25", with: "angle = 1.1").replacingOccurrences(of: "fade = 1", with: "fade = 0.5"))
        defer { freshWindow.close() }
        let moved = try layer(view, "box"), expected = try layer(fresh, "box")
        XCTAssertTrue(CATransform3DEqualToTransform(moved.transform, expected.transform))
        XCTAssertEqual(moved.opacity, expected.opacity)
        XCTAssertEqual(moved.frame, expected.frame)
    }

    @MainActor func testClearingAMatrixMovesTheContainerBackToIdentityOnTheMotionPath() throws {
        let (view, window) = try host(##"""
        state turned = true
        ZStack {
            ZStack { Rect().background("#0000FF").frame(width: 10, height: 10) }.frame(width: 40, height: 40)
                .transform(matrix: turned ? [0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1] : nil).id("box")
        }
        """##)
        defer { window.close() }
        let renders = view.renderer.renders
        XCTAssertFalse(CATransform3DIsIdentity(try layer(view, "box").transform))
        set(view, "turned", .bool(false))
        XCTAssertEqual(view.renderer.renders, renders)
        XCTAssertTrue(CATransform3DIsIdentity(try layer(view, "box").transform))
    }

    @MainActor func testAContainerHoldingAListStillTakesTheFullRender() throws {
        let (view, window) = try host(##"""
        state fade = 1
        ZStack {
            ZStack { List { for i in range(3) key i { Text("row") } }.frame(width: 40, height: 40) }.opacity(fade).id("box")
        }
        """##)
        defer { window.close() }
        let renders = view.renderer.renders
        set(view, "fade", .double(0.5))
        XCTAssertEqual(view.renderer.renders, renders + 1)
        XCTAssertEqual(try layer(view, "box").opacity, 0.5)
    }

    @MainActor func testAnUpdateWithNothingChangedAfterAMotionRenderSkipsTheFullRender() throws {
        let (view, window) = try host(LayerMotionTests.shine)
        defer { window.close() }
        let renders = view.renderer.renders
        for step in 1...3 {
            view.runtime.set("angle", .double(0.25 + Double(step) * 0.1))
            set(view, "tint", .string(step % 2 == 0 ? "#00FF00" : "#0000FF"))
            view.updateNow()
        }
        XCTAssertEqual(view.renderer.renders, renders)
        XCTAssertFalse(view.runtime.root.touched)
        let (fresh, freshWindow) = try host(LayerMotionTests.shine.replacingOccurrences(of: "angle = 0.25", with: "angle = 0.55").replacingOccurrences(of: "tint = \"#FF0000\"", with: "tint = \"#0000FF\""))
        defer { freshWindow.close() }
        XCTAssertTrue(CATransform3DEqualToTransform(try layer(view, "box").transform, try layer(fresh, "box").transform))
        XCTAssertEqual(try layer(view, "shine").backgroundColor, try layer(fresh, "shine").backgroundColor)
    }

    @MainActor func testAPendingTouchStillGetsTheFullRenderAfterAMotionRender() throws {
        let (view, window) = try host(LayerMotionTests.shine)
        defer { window.close() }
        let renders = view.renderer.renders
        let text = try XCTUnwrap(view.element(id: "box")?.children.last)
        var p: Element? = text
        while let x = p { x.touched = true; p = x.parent }
        set(view, "tint", .string("#00FF00"))
        XCTAssertEqual(view.renderer.renders, renders)
        view.updateNow()
        XCTAssertEqual(view.renderer.renders, renders + 1)
        XCTAssertFalse(view.runtime.root.touched)
    }
}

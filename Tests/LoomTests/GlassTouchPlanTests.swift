import LoomCompiler
import LoomCore
import XCTest

final class GlassTouchPlanTests: XCTestCase {
    private var runtime: LoomTestPage!
    private var elements: [String: Element] = [:]

    private func open(_ source: String) throws {
        runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        runtime.flush()
        elements = [:]
        runtime.root.forEachDescendant { if !$0.style.id.isEmpty { elements[$0.style.id] = $0 } }
    }

    private func answering(_ id: String) throws -> String? {
        LoomGlassTouchPlan.target(try XCTUnwrap(elements[id]))?.style.id
    }

    private func moved(_ id: String) throws -> String? {
        guard case let .glass(glass) = LoomGlassTouchPlan.answer(to: try XCTUnwrap(elements[id])) else { return nil }
        return glass.style.id
    }

    func testAPressMovesItsOwnGlassOrTheNearestAroundIt() throws {
        try open("""
        ZStack {
            ZStack {
                ZStack { Text("Label").id("label") }.glass(interactive: true).id("inner")
                ZStack { Text("Beside").id("beside") }.glass().id("still")
            }.glass(interactive: true).id("outer")
            ZStack {}.glass(interactive: true, look: "baked").id("baked")
            Text("Bare").id("bare")
        }
        """)
        for (pressed, glass) in ["inner": "inner", "label": "inner", "beside": "outer", "still": "outer", "baked": "baked", "bare": nil] {
            XCTAssertEqual(try answering(pressed), glass, pressed)
            XCTAssertEqual(try moved(pressed), glass, pressed)
        }
    }

    func testFlaggedChildGlassTakesTheHitAreaPress() throws {
        try open("""
        state shown = true
        ZStack {
            ZStack {
                if shown {
                    ZStack {}.glass(interactive: true).id("plain")
                    ZStack {}.glass(interactive: true, ancestorPress: true).id("glass")
                }
                ZStack {}.glass(interactive: true, ancestorPress: true).id("second")
            }.onTap { emit("tap") }.id("hit")
            ZStack { ZStack {}.glass(interactive: true) }.onTap { emit("tap") }.id("row")
            ZStack { ZStack { ZStack {}.glass(interactive: true, ancestorPress: true) } }.onTap { emit("tap") }.id("deep")
            ZStack { ZStack {}.glass(ancestorPress: true) }.onTap { emit("tap") }.id("still")
        }
        """)
        XCTAssertEqual(try moved("hit"), "glass")
        XCTAssertEqual(try moved("plain"), "plain")
        for pressed in ["row", "deep", "still"] { XCTAssertNil(try moved(pressed), pressed) }
    }

    func testADisabledViewOrGlassAnswersButDoesNotMove() throws {
        try open("""
        ZStack {
            ZStack { Text("Off").disabled(true).id("off") }.glass(interactive: true).id("glass")
            ZStack { Text("On").id("on") }.glass(interactive: true).disabled(true).id("disabled")
            ZStack { ZStack {}.glass(interactive: true, ancestorPress: true).disabled(true).id("child") }.id("hit")
        }
        """)
        for (pressed, glass) in ["off": "glass", "on": "disabled", "disabled": "disabled", "hit": "child"] {
            XCTAssertEqual(try answering(pressed), glass, pressed)
            XCTAssertNil(try moved(pressed), pressed)
        }
        XCTAssertEqual(try moved("glass"), "glass")
    }
}

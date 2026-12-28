import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class AccessibilityDisplayTests: XCTestCase {
    private let source = """
    VStack {
        Text(env.reduceMotion ? "still" : "moving").id("motion")
        Text(env.reduceTransparency ? "opaque" : "clear").id("transparency")
    }
    """

    func testTheSlotsAreDeclaredOnlyWhenADocumentReadsThem() throws {
        let reads = try LoomCompiler.compile(source)
        XCTAssertNotNil(reads.slot(named: "env.reduceMotion"))
        XCTAssertNotNil(reads.slot(named: "env.reduceTransparency"))
        let other = try LoomCompiler.compile("Text(env.rtl ? \"r\" : \"l\")")
        XCTAssertNil(other.slot(named: "env.reduceMotion"))
        XCTAssertNotNil(other.slot(named: "env.rtl"))
    }

    func testALayerHostReadsAndFollowsTheSystemSettings() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        hold(LoomAccessibilityDisplay.reduceTransparency, { false }) { LoomAccessibilityDisplay.reduceTransparency = $0 }
        let host = LoomLayerHost(document: try LoomCompiler.compile(source), size: CGSize(width: 100, height: 60))
        XCTAssertEqual(host.element(id: "motion")?.style.text, "still")
        XCTAssertEqual(host.element(id: "transparency")?.style.text, "clear")
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.reduceTransparency = { true }
        LoomAccessibilityDisplay.refresh()
        host.updateNow()
        XCTAssertEqual(host.element(id: "motion")?.style.text, "moving")
        XCTAssertEqual(host.element(id: "transparency")?.style.text, "opaque")
    }

    func testAViewReadsTheSystemSettingsAndAChangeRunsOnChange() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let doc = """
        state changes = 0
        VStack {
            Text(env.reduceMotion ? "still" : "moving").id("motion")
        }.onChange(of: env.reduceMotion) { changes = changes + 1 }
        """
        let view = try rendered(doc, width: 100, height: 60)
        XCTAssertEqual(view.element(id: "motion")?.style.text, "still")
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.refresh()
        view.updateNow()
        XCTAssertEqual(view.element(id: "motion")?.style.text, "moving")
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(1))
    }
}

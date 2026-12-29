import LoomCompiler
@testable import LoomCore
import XCTest

final class SpokenContentTests: XCTestCase {
    private func content(_ source: String, readsSensitive: Bool = false) throws -> LoomSpokenContent {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        return LoomSpokenContent(of: runtime.root, readsSensitive: readsSensitive) { $0.style.text }
    }

    func testTheContentIsReadInOrderAndALabelReplacesWhatIsInside() throws {
        let row = try content("""
        HStack {
            Text("Language")
            VStack { Text("English"); Text("") }
            VStack { Text("not read") }.accessibilityLabel("Default")
            Text("gone").hidden()
            Text("skipped").accessibility(role: "none")
            ViewThatFits { Text("wide"); Text("narrow") }
        }
        """)
        XCTAssertEqual(row.parts, ["Language", "English", "Default", "wide"])
        XCTAssertNil(row.state)
        XCTAssertEqual(row.help, "")
        XCTAssertTrue(LoomSpokenContent().parts.isEmpty)
    }

    func testSensitiveTextIsReadOnlyWhenAskedFor() throws {
        let source = "HStack { Text(\"Code\"); Text(\"1234\").accessibility(role: \"sensitive\") }"
        XCTAssertEqual(try content(source).parts, ["Code"])
        XCTAssertEqual(try content(source, readsSensitive: true).parts, ["Code", "1234"])
        let runtime = LoomTestPage(document: try LoomCompiler.compile("HStack { Text(\"Code\") }"))
        _ = LoomSpokenContent(of: runtime.root, readsSensitive: { XCTFail("nothing here is sensitive"); return true }()) { $0.style.text }
    }

    func testTheFirstControlInsideGivesTheState() throws {
        func state(_ content: String) throws -> (LoomAccessibilityRole, Bool)? { try self.content("HStack { Text(\"Sound\"); \(content) }").state.map { ($0.kind, $0.on) } }
        XCTAssertTrue(try XCTUnwrap(try state("Toggle(value: true); Toggle(value: false)")) == (.toggle, true))
        XCTAssertTrue(try XCTUnwrap(try state("Image(\"box\").checkmark(\"check\").selected(false)")) == (.checkBox, false))
        XCTAssertTrue(try XCTUnwrap(try state("Rect().accessibility(role: \"radio\").accessibilityValue(\"1\")")) == (.radioButton, true))
        XCTAssertTrue(try XCTUnwrap(try state("Image(\"dot\").checkmark(\"check\").selected(true).accessibility(role: \"radio\", value: \"0\")")) == (.radioButton, false))
        XCTAssertTrue(try XCTUnwrap(try state("Rect().accessibility(role: \"checkBox\", value: \"rare\", selected: false)")) == (.checkBox, false))
        XCTAssertTrue(try XCTUnwrap(try state("Image(\"dot\").checkmark(\"check\").selected(true).accessibility(role: \"radio\")")) == (.radioButton, true))
        XCTAssertTrue(try XCTUnwrap(try state("Rect().accessibility(role: \"checkBox\"); Toggle(value: true)")) == (.checkBox, false))
        XCTAssertTrue(try XCTUnwrap(try state("VStack { Toggle(value: true) }")) == (.toggle, true))
        XCTAssertNil(try state("Image(\"photo\"); Rect().accessibility(role: \"button\")"))
    }

    func testTheRowIsNamedByItsFirstPartUnlessItHasALabel() throws {
        let row = try content("HStack { Text(\"Sound\"); Text(\"Note\").accessibilityHelp(\"Turns it off\"); Text(\"›\").accessibilityHelp(\"Later\"); Toggle(value: true) }")
        XCTAssertEqual(row.named("").label, "Sound")
        XCTAssertEqual(row.named("").details, ["Note", "›"])
        XCTAssertEqual(row.named("Alerts").label, "Alerts")
        XCTAssertTrue(row.named("Alerts").details.isEmpty)
        XCTAssertEqual(row.help, "Turns it off")
        XCTAssertEqual(LoomSpokenContent().named("").label, "")
    }

    func testAStateIsAFlagANumberOrTheTextOfOne() {
        for (value, isOn, words) in [(.null, nil, nil), (.bool(false), false, nil), (.int(1), true, nil), (.string("1"), true, nil), (.string("0"), false, nil), (.string("10"), true, "10"), (.string(""), false, "")] as [(Value, Bool?, String?)] {
            XCTAssertTrue(value.spokenState(selected: nil) == (isOn, words), "\(value)")
            for selected in [true, false] { XCTAssertTrue(value.spokenState(selected: selected) == (selected, value.asString), "\(value)") }
        }
    }

    func testArrowsAtTheEndAreNotRead() {
        XCTAssertEqual(LoomSpokenContent.trimmed(" English › "), "English")
        XCTAssertEqual(LoomSpokenContent.trimmed("More > →❯"), "More")
        XCTAssertEqual(LoomSpokenContent.trimmed("a > b"), "a > b")
        XCTAssertEqual(LoomSpokenContent.trimmed("›"), "›")
        XCTAssertEqual(LoomSpokenContent.trimmed("› ›"), "›")
        XCTAssertEqual(LoomSpokenContent.trimmed(" \n"), "")
    }
}

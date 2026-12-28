import XCTest
@testable import LoomCompiler
import LoomCore

final class PropertyOrderTests: XCTestCase {
    func testValidationOrderAndCallSitesForConflictingProperties() {
        let cases = [
            (#"TextField("field").secretText("x").onTap { emit("tap", x) }"#, "the .onTap of a textField gets no pointer position"),
            (#"Rect().secretText("x").secretField("y")"#, ".secretField belongs on a TextField or a CodeField"),
            (#"TextField("field", text: $t).secretField("x")"#, ".secretField keeps the text out of state"),
            (#"Text("").secretText("x").markdown().selectable()"#, ".secretText draws the host's plain text: leave out .selectable"),
            (#"Rect().scrollerInsets(top: 8).contentInsets(top: 4)"#, ".contentInsets belongs on a vertical ScrollView"),
            (#"Label().scrollerInsets(top: 3).secretText("s")"#, ".secretText draws the host's plain text: leave out .markdown"),
            (#"Label().scrollerInsets(top: 1)"#, ".scrollerInsets belongs on a vertical ScrollView")
        ]
        for (view, message) in cases {
            let source = """
            state t = ""
            component Label() { Text("test").markdown() }
            VStack {
                \(view)
            }
            """
            XCTAssertThrowsError(try LoomCompiler.compile(source), view) { error in
                let diagnostic = error as? CompileError
                XCTAssertEqual(diagnostic?.line, 4, view)
                XCTAssertEqual(diagnostic?.column, 5, view)
                XCTAssertTrue(diagnostic?.message.hasPrefix(message) == true, "\(view): \(error)")
            }
        }
    }

    func testComponentAndCallerOverridesKeepTheirFinalPositions() throws {
        let document = try LoomCompiler.compile("""
        component Label() {
            Text("hello").opacity(0.1).frame(width: 10, height: 12).opacity(0.2)
        }
        Label().frame(width: 30).id("label").opacity(0.8)
        """)
        let props = document.nodes[Int(document.root)].props
        XCTAssertEqual(props.map(\.key), [.text, .height, .width, .id, .opacity])
        XCTAssertEqual(props.last?.value, .constant(.double(0.8)))
    }
}

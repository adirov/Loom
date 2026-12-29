import XCTest
@testable import LoomCompiler
import LoomCore

final class LetNamedOnTests: XCTestCase {
    func text(_ source: String) throws -> String {
        let rt = LoomTestPage(document: try LoomCompiler.compile(source))
        var text = rt.root.style.id == "t" ? rt.root.style.text : "?"
        rt.root.forEachDescendant { e in if e.style.id == "t" { text = e.style.text } }
        return text
    }

    func testALocalNamedOnIsAnOrdinaryBoolean() throws {
        let states = "state a = 1\nstate b = [5]\nstate none = []\n"
        XCTAssertEqual(try text(states + "component C() {\n let on = a != nil && b[0] > -900\n Text(on ? \"yes\" : \"no\").id(\"t\")\n}\nC()"), "yes")
        XCTAssertEqual(try text(states + "component C() {\n let on = a != nil && none[0] > -900\n Text(\"\\(on)\").id(\"t\")\n}\nC()"), "false", "a comparison with a missing element is false, not nil")
        XCTAssertEqual(try text(states + "component C(items) {\n VStack { for p in items key p {\n let on = p > 2\n Text(on ? \"big\" : \"small\").id(\"t\")\n } }\n}\nC(items: [1, 5])"), "big")
        XCTAssertEqual(try text(states + "component C() {\n Scene3D(background: \"#000\") {\n let on = a != nil && b[0] > -900\n Mesh(.box).visible(on)\n Panel3D { Text(\"\\(on)\").id(\"t\") }\n }.frame(height: 50)\n}\nC()"), "true")
        XCTAssertEqual(try text(states + "func f(a, b) {\n let on = a != nil && b[0] > -900\n return on\n}\nText(\"\\(f(a, b))\").id(\"t\")"), "true")
        XCTAssertThrowsError(try LoomCompiler.compile(states + "let on = a != nil\nText(\"x\")"), "a top-level computed let is a compile error, never a silent nil")
    }
}

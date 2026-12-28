import XCTest

final class ValueMethodErrorTests: XCTestCase {
    func testAnUnknownMethodOfAValueIsNotTakenForALibrary() {
        let cases = [
            ("state name = \"Ann\"\nText(name.uppercased())", "2:6: unknown function uppercased on name"),
            ("state items = [1]\nVStack { for item in items { Text(item.formatted()) } }", "2:35: unknown function formatted on item"),
            ("component Row(title) { Text(title.capitalized()) }\nRow(title: \"a\")", "1:29: unknown function capitalized on title"),
            ("func shout(text) = text.uppercased()\nText(shout(\"a\"))", "1:20: unknown function uppercased on text"),
            ("state items = [1]\nButton(\"Send\") { emit(\"send\", items.joined(\",\")) }", "2:31: unknown function joined on items"),
        ]
        for (source, expected) in cases {
            let found = diagnostic(source)
            XCTAssertTrue(found.hasPrefix(expected), "\(found), expected \(expected)")
        }
    }

    func testAnUnknownMethodOfAFieldIsReportedAtItsName() {
        let found = diagnostic("state user = [\"name\": \"Ann\"]\nText(user.name.uppercased())")
        XCTAssertTrue(found.hasPrefix("2:16: unknown function uppercased"), found)
    }

    func testAFunctionOfTheDocumentIsNamed() {
        XCTAssertEqual(diagnostic("state name = \"Ann\"\nfunc shout(text) = upper(text)\nText(name.shout())"), "3:6: unknown function shout on name; write shout(name)")
    }

    func testMethodsAndLibrariesKeepWorking() {
        for source in [
            "state name = \"Ann\"\nText(name.upper().trim())",
            "state user = [\"tags\": [\"a\"]]\nText(user.tags.join(\", \"))",
            "import format\nstate format = 1\nText(format.bytes(1536))",
            "enum Tab { all, unread }\nText(Tab.from(\"all\") ?? \"\")",
        ] {
            XCTAssertEqual(diagnostic(source), "compiled", source)
        }
        XCTAssertEqual(diagnostic("Text(format.bytes(1536))"), "1:6: add `import format` to use format.bytes")
    }
}

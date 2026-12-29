import LoomCompiler
import LoomCore
import XCTest

final class TypedDictionaryMemberTests: XCTestCase {
    private func texts(_ source: String) throws -> [String?] {
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        return LoomTestPage(document: document).root.children.map(\.style.text)
    }

    func testKeysNamedLikeListMembersKeepTheirValues() throws {
        XCTAssertEqual(try texts("""
        state person: [string: string] = ["first": "Ada", "last": "Lovelace", "count": "two", "isEmpty": "no"]
        func shout(s: string) -> string = upper(s)
        VStack {
            Text(shout(person.first)); Text(shout(person.last)); Text(shout(person.count)); Text(shout(person.isEmpty))
        }
        """), ["ADA", "LOVELACE", "TWO", "NO"])
    }

    func testKeysNamedLikeListMembersAreChecked() {
        for member in ["first", "last", "count", "isEmpty"] {
            XCTAssertThrowsError(try LoomCompiler.compile("""
            state totals: [string: int] = ["\(member)": 2]
            func shout(s: string) -> string = upper(s)
            Text(shout(totals.\(member)))
            """)) { XCTAssertTrue("\($0)".contains("expected string, got int"), "\($0)") }
        }
    }

    func testMembersOfAnOptionalDictionaryAreOptional() throws {
        for member in ["first", "last", "count", "isEmpty"] {
            XCTAssertThrowsError(try LoomCompiler.compile("""
            state data: [string: string]? = nil
            func read(d: [string: string]?) -> string = d.\(member)
            Text(read(data))
            """)) { XCTAssertTrue("\($0)".contains("expected string, got string?"), "\($0)") }
        }
        XCTAssertEqual(try texts("""
        state data: [string: string]? = nil
        func read(d: [string: string]?) -> string? = d.first
        VStack { Text(read(data) ?? "none") }
        """), ["none"])
    }

    func testListsAndStringsKeepTheirMemberTypes() throws {
        for member in ["names.count", "names.first", "title.count"] {
            XCTAssertThrowsError(try LoomCompiler.compile("""
            state names: [string] = ["Ada"]
            state title: string = "Ada"
            func shout(s: string) -> string = upper(s)
            Text(shout(\(member)))
            """), member)
        }
    }
}

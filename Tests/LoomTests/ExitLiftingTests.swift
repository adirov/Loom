import LoomCompiler
import LoomCore
import XCTest

final class ExitLiftingTests: XCTestCase {
    private func lifted(_ views: String, by exit: String = "fade/0.2", hiding hidden: Set<String> = []) throws -> [String: LoomTransition.Side] {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("ZStack { \(views) }"))
        let side = try XCTUnwrap(LoomTransition("|" + exit).exit)
        let found = LoomExitLifting.views(in: runtime.root, leavingBy: side) { !hidden.contains($0.style.id) }
        return Dictionary(uniqueKeysWithValues: found.map { ($0.element.style.id, $0.side) })
    }

    private func view(_ id: String, _ exit: String, _ content: String = "") -> String { "ZStack { Text(\"a\") \(content) }.id(\"\(id)\").transition(\"fade|\(exit)\")" }

    func testAViewWithLiftAndABlurIsLiftedWithItsOwnSide() throws {
        let views = [view("a", "fade/0.5+blur8+lift"), view("b", "fade+lift"), view("c", "fade+blur8"), "ZStack { \(view("d", "slideLeft+blur2+lift")) }"].joined(separator: "\n")
        let found = try lifted(views)
        XCTAssertEqual(found.keys.sorted(), ["a", "d"])
        XCTAssertEqual(found["a"], LoomTransition("|fade/0.5+blur8+lift").exit)
        XCTAssertEqual(found["d"]?.name, "slideLeft")
    }

    func testTheOutermostShownViewIsLiftedWithAllItHolds() throws {
        let views = view("a", "fade+blur8+lift", view("b", "fade+blur8+lift"))
        XCTAssertEqual(try lifted(views).keys.sorted(), ["a"])
        XCTAssertEqual(try lifted(views, hiding: ["a"]).keys.sorted(), ["b"])
        XCTAssertEqual(try lifted(views, hiding: ["a", "b"]).keys.sorted(), [])
    }

    func testABlockThatGoesAtOnceLiftsNothing() throws {
        XCTAssertEqual(try lifted(view("a", "fade+blur8+lift"), by: "none").keys.sorted(), [])
        XCTAssertEqual(try lifted(view("a", "fade+blur8+lift"), by: "none/0.2").keys.sorted(), ["a"])
    }
}

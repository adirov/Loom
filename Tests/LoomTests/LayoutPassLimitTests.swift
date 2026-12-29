import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutPassLimitTests: XCTestCase {
    private let screen = CGSize(width: 390, height: 800)

    private func nest(levels: Int, around inner: String = "Text(\"some words that need several lines in a narrow column\")") -> String {
        (0..<levels).reversed().reduce(inner) { view, level in
            level % 2 == 0
                ? "HStack(align: .firstBaseline) {\n\(view)\nText(\"b\")\n}.margin(2)"
                : "HStack {\n\(view)\nText(\"some more words\")\n}.frame(maxWidth: 300)"
        }
    }

    private func viewCount(_ e: Element) -> Int {
        e.children.reduce(1) { $0 + viewCount($1) }
    }

    func testDeeplyNestedViewsTakeABoundedNumberOfMeasurements() throws {
        for levels in [12, 48] {
            let runtime = LoomRustSession(document: try LoomCompiler.compile(nest(levels: levels)))
            let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
            engine.placePage(runtime, in: screen)
            let limit = max(16_384, 64 * viewCount(runtime.root)) + 2 * viewCount(runtime.root)
            guard engine.measureCount <= limit else { return XCTFail("\(levels) levels took \(engine.measureCount) measurements") }
            let measured = engine.measureCount
            engine.placePage(runtime, in: screen)
            XCTAssertEqual(engine.measureCount, measured)
        }
    }

    func testTheLimitGrowsWithTheNumberOfViews() throws {
        var beyond = 0
        for seed in 0..<UInt64(60) {
            let document = try LoomCompiler.compile(RelayoutFuzzTests.source(RelayoutFuzzTests.tree(seed: seed, wide: true)))
            let runtime = LoomRustSession(document: document)
            let measurer = RelayoutFuzzTests.Measurer()
            let engine = LoomHostLayout(measurer: measurer)
            engine.leastPassLimit = 1
            engine.placePage(runtime, in: screen)
            if engine.measureCount > viewCount(runtime.root) { beyond += 1 }
            var shot = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(runtime.root, &shot, measurer)
            XCTAssertEqual(shot, RelayoutFuzzTests.fresh(document, [:], screen), "seed \(seed)")
        }
        XCTAssertGreaterThan(beyond, 10)
    }

    func testViewsAreExactAgainAfterAPassThatReachedTheLimit() throws {
        var approximate = 0
        for seed in 0..<UInt64(120) {
            let tree = RelayoutFuzzTests.tree(seed: seed, wide: true)
            tree.kids.append(RelayoutFuzzTests.FNode(.leaf, "Text(extra ? \"some words\" : \"\").frame(width: 40, height: 20)"))
            let document = try LoomCompiler.compile("state extra = false\n" + RelayoutFuzzTests.source(tree))
            let runtime = LoomRustSession(document: document)
            let measurer = RelayoutFuzzTests.Measurer()
            let engine = LoomHostLayout(measurer: measurer)
            (engine.leastPassLimit, engine.measuresPerView) = (viewCount(runtime.root) / 2, 0)
            engine.placePage(runtime, in: screen)
            var shot = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(runtime.root, &shot)
            if shot != RelayoutFuzzTests.fresh(document, [:], screen) { approximate += 1 }
            engine.leastPassLimit = .max
            let changes = seed % 2 == 0
            runtime.set("extra", .bool(changes))
            runtime.flush()
            let size = changes ? screen : CGSize(width: 391, height: 800)
            engine.placePage(runtime, in: size)
            shot = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(runtime.root, &shot, measurer)
            XCTAssertTrue(shot == RelayoutFuzzTests.fresh(document, ["extra": .bool(changes)], size), "seed \(seed)")
        }
        XCTAssertGreaterThan(approximate, 10)
    }

    func testShownRowsAreExactAgainAfterAPassThatReachedTheLimit() throws {
        let row = nest(levels: 8, around: "Text(\"row \\(i) with some words that need several lines\")")
        let document = try LoomCompiler.compile("ScrollView { List { for i in range(0, 200) {\n\(row)\n} } }")
        func session(reachingLimit: Bool) -> LoomLayoutSession {
            let session = LoomLayoutSession(document: document, measurer: RelayoutFuzzTests.Measurer(), visibleRowsOnly: true)
            if reachingLimit { (session.engine.leastPassLimit, session.engine.measuresPerView) = (200, 0) }
            _ = session.layout(in: screen)
            return session
        }
        func shownRows(_ session: LoomLayoutSession) throws -> [Int: CGRect] {
            let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
            return Dictionary(uniqueKeysWithValues: list.children.compactMap { row in
                row.locals.last?.asInt.flatMap { index in row.layoutChildren.first.map { (index, $0.frame) } }
            })
        }
        let exact = session(reachingLimit: false), stopped = session(reachingLimit: true)
        XCTAssertNotEqual(try shownRows(stopped)[0], try shownRows(exact)[0])
        stopped.engine.leastPassLimit = .max
        for session in [exact, stopped] { _ = session.layout(in: CGSize(width: 391, height: 800)) }
        let expected = try shownRows(exact), found = try shownRows(stopped)
        for index in 0..<4 {
            XCTAssertNotNil(expected[index])
            XCTAssertEqual(found[index], expected[index], "row \(index)")
        }
    }

    func testAskingForManySizesNeverUsesUpTheLimit() throws {
        let document = try LoomCompiler.compile("VStack { Text(\"one two three four five six seven eight nine ten\") }")
        let runtime = LoomRustSession(document: document)
        let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
        (engine.leastPassLimit, engine.measuresPerView) = (20, 0)
        for width in stride(from: CGFloat(40), through: 440, by: 1) {
            let fresh = LoomRustSession(document: document)
            let size = CGSize(width: width, height: .infinity)
            XCTAssertEqual(engine.measurePage(runtime, size), LoomHostLayout(measurer: RelayoutFuzzTests.Measurer()).measurePage(fresh, size))
        }
        XCTAssertGreaterThan(engine.measureCount, 20)
    }

    func testManySmallChangesNeverUseUpTheLimit() throws {
        let document = try LoomCompiler.compile("""
        state count = 0
        VStack {
            HStack {
                Rect().frame(width: 20 + count, height: 10)
                Text("some words that need several lines").grow(1)
            }.frame(width: 160, height: 90)
            Text("below")
        }
        """)
        for onlySizes in [false, true] {
            let runtime = LoomRustSession(document: document)
            let measurer = RelayoutFuzzTests.Measurer()
            let engine = LoomHostLayout(measurer: measurer)
            (engine.leastPassLimit, engine.measuresPerView) = (30, 0)
            engine.placePage(runtime, in: screen)
            for count in 1...60 {
                runtime.set("count", .int(count))
                runtime.flush()
                if onlySizes { _ = engine.measurePage(runtime, screen) } else { engine.placePage(runtime, in: screen) }
                var shot = RelayoutFuzzTests.Shot()
                RelayoutFuzzTests.shot(runtime.root, &shot)
                XCTAssertEqual(shot, RelayoutFuzzTests.fresh(document, ["count": .int(count)], screen), "\(count)")
            }
            XCTAssertGreaterThan(engine.measureCount, 60)
        }
    }

    func testLayingOutAtSeveralSizesInTurnNeverUsesUpTheLimit() throws {
        let document = try LoomCompiler.compile("""
        HStack {
            Text("a few words that need several lines")
            VStack { Text("some more words that need several lines").grow(1) Text("b") }.grow(1)
            Text("and the last words")
        }
        """)
        let runtime = LoomRustSession(document: document)
        let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
        (engine.leastPassLimit, engine.measuresPerView) = (60, 0)
        for round in 0..<150 {
            let size = CGSize(width: [120, 200, 280][round % 3], height: 400)
            engine.placePage(runtime, in: size)
            var shot = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(runtime.root, &shot)
            XCTAssertEqual(shot, RelayoutFuzzTests.fresh(document, [:], size), "round \(round)")
        }
        XCTAssertGreaterThan(engine.measureCount, 60)
    }
}

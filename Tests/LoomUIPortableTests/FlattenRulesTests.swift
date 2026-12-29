import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class FlattenRulesTests: XCTestCase {
    private func check(_ sources: [String], _ expected: Bool, line: UInt = #line, _ rule: (Element) -> Bool) throws {
        for source in sources { XCTAssertEqual(try root(source, rule), expected, source, line: line) }
    }

    func testOnlyRowsWithoutLiveViewsAreOnePicture() throws {
        try check([
            #"HStack { Text("Title"); Spacer(); VStack { Image("star"); Rect(); Circle(); Divider() } }"#,
            #"HStack { for n in [1, 2] { Text("a") } }"#,
        ], true, Flattener.hasFlatKinds)
        try check([
            #"HStack { Text("a"); ScrollView { Text("b") } }"#,
            #"HStack { VStack { Toggle(value: false) } }"#,
            "state level = 0.5\nHStack { Slider(value: $level) }",
            "state tab = 0\nHStack { Segments(titles: [\"A\", \"B\"], binding: $tab) }",
            "state rows = [1, 2]\nHStack { for row in rows { Text(\"a\") }.onMove { rows = rows } }",
        ], false, Flattener.hasFlatKinds)
    }

    func testATextBoxIsADrawnShapeAroundText() throws {
        let shape = #".background(.accent).cornerRadius(8, curve: "drawn")"#
        try check([
            #"HStack { Text("Badge") }"# + shape,
            #"HStack { if true { Text("a") }; for n in [1, 2] { Text("b") } }"# + shape,
        ], true, Flattener.isTextBox)
        try check([
            #"HStack { Text("Badge") }.background(.accent)"#,
            #"HStack { Text("Badge") }.background(.accent).cornerRadius(8)"#,
            #"HStack { Text("Badge") }.cornerRadius(8, curve: "drawn")"#,
            #"Text("Badge")"# + shape,
            "HStack { }" + shape,
            "HStack { Rect() }" + shape,
            #"HStack { VStack { Text("a") } }"# + shape,
            #"HStack { Text("a").opacity(0.5) }"# + shape,
            #"HStack { Text("Badge") }"# + shape + ".opacity(0.5)",
            #"HStack { Text("Badge") }"# + shape + ".border(.separator, 1)",
            #"HStack { Text("Badge") }"# + shape + ".border(bottom: 1)",
        ], false, Flattener.isTextBox)
    }

    private func cellKind(_ cell: String, in container: String = "LazyGrid(columns: 3, cellHeight: 40)", margin: CGSize = .zero) throws -> Flattener.TextCellKind {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("ScrollView { \(container) { for n in [1] key n { \(cell) } } }"), trust: .app))
        for rows in runtime.lazyForEaches { runtime.realize(rows, row: 0) }
        _ = runtime.flush()
        LoomHostLayout(measurer: FixedTextMeasurer(text: CGSize(width: 10, height: 10), image: CGSize(width: 10, height: 10))).placePage(runtime, in: CGSize(width: 200, height: 400))
        func find(_ e: Element) -> Element? { e.style.id == "cell" ? e : e.children.lazy.compactMap(find).first }
        return try withExtendedLifetime(runtime) { Flattener.textCellKind(try XCTUnwrap(find(XCTUnwrap(runtime.root)), cell), margin: margin) { $0 != .token("surface") } }
    }

    func testACellThatOnlyHoldsTextIsBare() throws {
        let text = #"ZStack { Text("a") }.id("cell")"#
        for style in [#".transition("pop").background("clear").cornerRadius(10)"#, #".background("clear").cornerRadius(10).transition("pop")"#, #".background(.surface).transition("pop")"#, #".transition("pop")"#, #".transition("fade")"#, #".fillWidth().fillHeight().transition("scale")"#] {
            XCTAssertEqual(try cellKind(text + style), .bare, style)
        }
        for style in [".background(.accent)", ".opacity(0.5)", ".border(.separator, 1)", ".border(bottom: 1)", ".clip()", #".transition("grow|shrink")"#, ".pressColor(.accent)", #".matchedGeometry("a")"#] {
            XCTAssertEqual(try cellKind(text + style), .none, style)
        }
        XCTAssertEqual(try cellKind(#"ZStack { Text("a"); Rect() }.id("cell")"#), .none)
        XCTAssertEqual(try cellKind(#"ZStack { Text("a").opacity(0.5) }.id("cell")"#), .none)
        XCTAssertEqual(try cellKind(#"Text("a").id("cell")"#), .none)
        XCTAssertEqual(try cellKind(text, in: "List"), .none, "a row of a list has its own rules")
    }

    func testACellWithSolidBackgroundAndUniformCornersIsSolidText() throws {
        let text = #"ZStack { Text("a") }.id("cell")"#
        for style in [#".background("accent@0.1").cornerRadius(10).transition("pop")"#, #".background(.accent).transition("fade")"#, #".fillWidth().fillHeight().background(.accent).cornerRadius(8).transition("scale")"#] {
            XCTAssertEqual(try cellKind(text + style), .solid, style)
        }
        for style in [#".background(.accent).cornerRadius(8, curve: "drawn").transition("pop")"#, #".background(.accent).cornerRadius(topLeading: 8).transition("pop")"#, #".background(.accent).clip().transition("pop")"#, #".background(.accent).border(.separator, 1).transition("pop")"#, #".background(.accent).opacity(0.5).transition("pop")"#, #".background(.accent).pressColor(.surface).transition("pop")"#, #".background(.accent).transition("grow|shrink")"#] {
            XCTAssertEqual(try cellKind(text + style), .none, style)
        }
        XCTAssertEqual(try cellKind(text + #".background(.accent).transition("pop")"#, in: "List"), .none)
    }

    func testTextThatDoesNotFitItsCellKeepsItsOwnLayer() throws {
        func cell(_ size: Int, _ text: String = #"Text("a")"#) -> String { "ZStack { \(text) }.frame(width: \(size), height: \(size)).transition(\"pop\").id(\"cell\")" }
        let margin = CGSize(width: 2, height: 3)
        XCTAssertEqual(try cellKind(cell(10)), .bare)
        XCTAssertEqual(try cellKind(cell(9)), .none)
        XCTAssertEqual(try cellKind(cell(16), margin: margin), .bare)
        XCTAssertEqual(try cellKind(cell(15), margin: margin), .none)
        XCTAssertEqual(try cellKind(cell(15, #"if true { Text("a") }"#), margin: margin), .none)
    }

    func testATransitionOfABareCellIsNoReasonForAnotherLayer() throws {
        try root(#"ZStack { Text("a") }.transition("pop")"#) { cell in
            XCTAssertTrue(Flattener.needsOwnLayer(cell.style, isDrawnShape: true))
            XCTAssertFalse(Flattener.needsOwnLayer(cell.style, isDrawnShape: true, entersAlone: true))
            XCTAssertFalse(Flattener.hasFlatStyles(cell, scope: .drawnRoot) { _ in false })
            XCTAssertTrue(Flattener.hasFlatStyles(cell, scope: .bareRoot) { _ in false })
        }
        for style in [".shadow()", ".animation(0.3)", ".blur(2)", ".zIndex(1)"] {
            XCTAssertFalse(try root(#"ZStack { Text("a") }.transition("pop")"# + style) { Flattener.hasFlatStyles($0, scope: .bareRoot) { _ in false } }, style)
        }
    }

    func testEffectsAndMotionNeedALayer() throws {
        let ownLayer = { (e: Element) in Flattener.needsOwnLayer(e.style, isDrawnShape: false) }
        try check([
            "Rect()", "Rect().background(.accent)", "Rect().opacity(0.5)", "Rect().clip()", "Rect().border(.separator, 1)",
        ], false, ownLayer)
        try check([
            "Rect().blur(2)", "Rect().offset(x: 3)", "Rect().offset(y: 3)", "Rect().rotation(8)", "Rect().scale(2)", "Rect().scale(x: 0.5)",
            "Rect().scale(y: 0.5)", "Rect().zIndex(1)", "Rect().shadow()", "Rect().glassGroup(spacing: 8)", "Rect().pressScale(0.95)",
            "Rect().hoverColor(.highlight)", "Rect().ripple(.accent)", "Rect().animation(0.3)", #"Rect().transition("grow|shrink")"#,
            #"Rect().colorAnimation(duration: 0.3, curve: "easeInOut")"#, "Rect().keyframes(scale: [1, 0.5], duration: 1, repeat: true)",
            #"Text("a").contentTransition("textMorph")"#, #"Rect().flightTarget("send", hold: 0.2)"#,
        ], true, ownLayer)
    }

    func testADrawnShapeIsNoReasonForALayerOfItsOwn() throws {
        let shape = #"HStack { Text("Badge") }.background(.accent).cornerRadius(8, curve: "drawn")"#
        try root(shape) { box in
            XCTAssertTrue(Flattener.needsOwnLayer(box.style, isDrawnShape: false))
            XCTAssertFalse(Flattener.needsOwnLayer(box.style, isDrawnShape: true))
        }
        try root(shape + ".blur(2)") { XCTAssertTrue(Flattener.needsOwnLayer($0.style, isDrawnShape: true)) }
        try root(shape + ".zIndex(1)") { XCTAssertTrue(Flattener.needsOwnLayer($0.style, isDrawnShape: true)) }
    }

    func testAChildThatBlendsAsAGroupCannotBeDrawnPieceByPiece() throws {
        try check([
            #"HStack { Text("a") }"#, #"Text("a").opacity(0.5)"#, "Rect().opacity(0.5)", #"Image("star").opacity(0.5)"#, #"Image("star").background(.accent)"#,
            #"Text("a").opacity(0.5).background(.accent)"#, "Rect().opacity(0.5).border(.separator, 1)",
        ], false, Flattener.blendsAsGroup)
        try check([
            #"HStack { Text("a") }.opacity(0.5)"#, #"HStack { Text("a") }.clip()"#,
            #"Image("star").opacity(0.5).background(.accent)"#, #"Image("star").opacity(0.5).border(.separator, 1)"#,
        ], true, Flattener.blendsAsGroup)
    }
}

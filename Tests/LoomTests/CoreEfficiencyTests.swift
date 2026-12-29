import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class CoreEfficiencyTests: XCTestCase {
    func testKindsAndPropertiesMatchTheDocumentVocabulary() {
        XCTAssertEqual(NodeKind.named("Physics"), .zstack)
        XCTAssertEqual(NodeKind.named("LazyVGrid"), .list)
        XCTAssertEqual(NodeKind.named("Pager"), .hscroll)
        XCTAssertNil(NodeKind.named("Text\0x"))
        XCTAssertEqual(PropKey.aliases.count, 24)
        for (alias, key) in PropKey.aliases { XCTAssertEqual(PropKey.named(alias), key) }
        let hidden: Set<PropKey> = [.menuPoint, .tapPoint, .hoverPoint, .rowHeight, .changeOf, .onChangeOf, .greyTint, .secretFormat, .scrollBinding, .geometryBinding]
        for key in PropKey.allCases {
            XCTAssertEqual(PropKey.named(String(describing: key)), hidden.contains(key) ? nil : key)
        }
        XCTAssertEqual(PropKey.allCases.filter { !$0.affectsLayout }.count, 182)
        XCTAssertEqual(NodeKind.allCases.filter(\.isFieldInput), [.searchField, .tokenField, .timePicker, .codeField, .keyEntry])
        XCTAssertEqual(NodeKind.allCases.filter(\.isTransparent), [.conditional, .forEach, .group, .bind])
        XCTAssertEqual(NodeKind.allCases.filter(\.isScroll), [.scroll, .hscroll])
    }

    func testStyleNamesUsePageSemantics() {
        var style = Style()
        for (name, align) in [("fill", Align.stretch), ("bottom", .end), ("middle", .center), ("natural", .start), ("top", .start)] {
            style.apply(.textAlign, .string(name))
            XCTAssertEqual(style.textAlign, align)
            XCTAssertEqual(style.naturalTextAlignment, name == "natural")
        }
        for (name, direction) in [("ltr", 1), ("rightToLeft", 2), ("automatic", 0)] {
            style.apply(.layoutDirection, .string(name))
            XCTAssertEqual(style.layoutDirection, UInt8(direction))
        }
        XCTAssertEqual([false, true, "off", "leading", "bottom", Value.null].map(LoomElastic.init), [.none, .both, .none, .top, .bottom, .both])
        XCTAssertEqual(Style.percent("1100%"), 10)
        XCTAssertNil(Style.percent("-1%"))
        XCTAssertEqual(Style.length("fill"), .infinity)
        XCTAssertEqual(Style.length(.double(-.infinity)), -1e7)
        XCTAssertNil(Style.finite(.double(.infinity)))
        XCTAssertEqual(DropKinds.parse("files, images"), 3)
        XCTAssertEqual(DropKinds.parse(.list(["file", "string", 42])), 5)
        XCTAssertEqual(DropKinds.parse(.list(["file,image"])), 7)
    }

    func testElementTraitsFollowDirectionAndStyleChanges() {
        let e = Element(node: 0, kind: .zstack)
        XCTAssertFalse(e.needsLayer)
        e.storedStyle.background = .token("card")
        XCTAssertTrue(e.needsLayer)
        e.storedStyle.anchor = .string("bottomLeading")
        XCTAssertEqual(e.style.transformAnchor, CGPoint(x: 0, y: 1))
        e.storedDirection = Element.directionRTL
        XCTAssertEqual(e.style.transformAnchor, CGPoint(x: 1, y: 1))
        e.storedStyle.align = .string("topTrailing")
        XCTAssertEqual(e.alignment(axis: 0), .end)
        XCTAssertEqual(e.alignment(axis: 1), .start)
        e.storedStyle.align = .null
        XCTAssertEqual(e.alignment(axis: 0), .center)
        let slider = Element(node: 1, kind: .slider)
        slider.storedDirection = Element.directionRTL
        XCTAssertTrue(slider.insetsLayer)
        XCTAssertFalse(slider.roundsLayer)
        XCTAssertTrue(slider.style.flipsForRightToLeft)
        slider.storedStyle.vertical = true
        XCTAssertFalse(slider.style.flipsForRightToLeft)
        XCTAssertFalse(slider.insetsLayer)
    }

    func testNameValidationMatchesCharacterRules() {
        func reference(_ name: String, limit: Int, dot: Bool) -> Bool {
            guard !name.isEmpty, name.count <= limit, !dot || name.contains(".") else { return false }
            return name.allSatisfy { $0.isLetter || $0.isNumber || $0 == "_" || (dot && $0 == ".") }
        }
        let names = ["", "a", "a.b", "app.open_chat", "a b", "a-b", "a.", ".", "_", "é", "é.b", "ab\u{301}.c", "١٢.x", "x٣", "a\u{0}b", "a.b.c", "Z9_.q", String(repeating: "a", count: 64), String(repeating: "a", count: 65), String(repeating: "b", count: 127) + ".", String(repeating: "é", count: 64), "日本.語", "😀.x"]
        for name in names {
            XCTAssertEqual(Document.validName(name, limit: 128, dot: true), reference(name, limit: 128, dot: true), name)
            XCTAssertEqual(Document.validName(name, limit: 64, dot: false), reference(name, limit: 64, dot: false), name)
        }
    }

    func testStringTableRejectsInvalidUTF8OfAnyLength() throws {
        let doc = try LoomCompiler.compile("Text(\"QQQQ\")\n")
        let bytes = [UInt8](doc.encoded())
        let marker = Array("QQQQ".utf8)
        guard let at = (0...(bytes.count - marker.count)).first(where: { Array(bytes[$0..<$0 + marker.count]) == marker }) else { return XCTFail("no string") }
        for bad: [UInt8] in [[0xF0, 0x90, 0x80, 0x41], [0xC3, 0x41, 0x41, 0x41], [0x41, 0x41, 0x41, 0x80], [0xED, 0xA0, 0x80, 0x41]] {
            var mutated = bytes
            mutated.replaceSubrange(at..<at + 4, with: bad)
            XCTAssertThrowsError(try Document(data: Data(mutated)), "\(bad)")
        }
        var valid = bytes
        valid.replaceSubrange(at..<at + 4, with: [0xC3, 0xA9, 0x41, 0x42])
        let decoded = try Document(data: Data(valid))
        XCTAssertTrue(decoded.nodes.contains { $0.props.contains { $0.value == .constant(.string("éAB")) } })
    }

    func testSlotSetSubtractingLeavesNoEmptyWords() {
        XCTAssertTrue(SlotSet(70).subtracting(SlotSet(70)).isEmpty)
        XCTAssertEqual(SlotSet(70).subtracting(SlotSet(70)), SlotSet())
        var both = SlotSet(70)
        both.insert(200)
        XCTAssertEqual(both.subtracting(SlotSet(70)), SlotSet(200))
        XCTAssertEqual(both.subtracting(SlotSet(200)), SlotSet(70))
    }

    func testSlotSetIsOnly() {
        XCTAssertTrue(SlotSet(3).isOnly(3))
        XCTAssertFalse(SlotSet(3).isOnly(4))
        XCTAssertFalse(SlotSet().isOnly(0))
        var two = SlotSet(3)
        two.insert(70)
        XCTAssertFalse(two.isOnly(3))
        XCTAssertFalse(two.isOnly(70))
        XCTAssertTrue(SlotSet(70).isOnly(70))
        XCTAssertTrue(SlotSet(200).isOnly(200))
        XCTAssertFalse(SlotSet(200).isOnly(136))
        var padded = SlotSet(5)
        padded.formUnion(SlotSet(130))
        XCTAssertFalse(padded.isOnly(5))
        for s in [0, 1, 63, 64, 127, 128, 191, 300] {
            XCTAssertEqual(SlotSet(s).isOnly(s), SlotSet(s).slots == [s])
        }
    }

    func testColourParsingKeepsItsResults() {
        XCTAssertEqual(ColorRef(string: "accent"), .token("accent"))
        XCTAssertEqual(ColorRef(string: "#ff0000"), .rgba(0xff0000ff))
        XCTAssertEqual(ColorRef(string: "#ff0000@0.5"), .rgba(0xff000080))
        XCTAssertEqual(ColorRef(string: "accent@0.5"), .alpha(.token("accent"), 0.5))
        XCTAssertEqual(ColorRef(string: "#fff|#000"), .themed(.rgba(0xffffffff), .rgba(0x000000ff)))
        XCTAssertEqual(ColorRef(string: "accent@0.5|text"), .themed(.alpha(.token("accent"), 0.5), .token("text")))
        XCTAssertNil(ColorRef(string: "a|b|c"))
        XCTAssertNil(ColorRef(string: "a@x"))
        XCTAssertNil(ColorRef(string: "|a"))
        XCTAssertNil(ColorRef(string: "clear"))
        XCTAssertEqual(ColorRef(string: "é|ü@1"), .themed(.token("é"), .token("ü")))
    }

    func testFullListWalkKeepsOffsetsAndEstimate() throws {
        let rt = try loomRuntime("""
        state n = 50
        ScrollView {
            List(spacing: 2) {
                for i in range(n) { Text("row \\(i)").frame(height: i % 2 == 0 ? 20 : 30) }
            }
        }
        """)
        let fe = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0..<5 { rt.realize(fe, row: i) }
        final class M: TextMeasurer {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 40, height: 17) }
            func imageSize(_ element: Element) -> CGSize { .zero }
        }
        let le = LoomHostLayout(measurer: M())
        le.placePage(rt, in: CGSize(width: 300, height: 400), realizedRowsOnly: true)
        XCTAssertEqual(fe.estimatedRowHeight, 20)
        XCTAssertEqual(Array(fe.rowOffsets.prefix(6)), [0, 22, 54, 76, 108, 130])
        XCTAssertEqual(fe.rowOffsets[49], 130 + 44 * 22)
        XCTAssertTrue(fe.offsetsValid)
    }
}

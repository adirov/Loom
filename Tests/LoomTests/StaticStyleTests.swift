import XCTest
import LoomCompiler
@testable import LoomCore
@_spi(LoomBench) import LoomCore

final class StaticStyleTests: XCTestCase {
    private struct Generator {
        var state: UInt64
        mutating func next(_ count: Int) -> Int {
            state = state &* 2_862_933_555_777_941_757 &+ 3_037_000_493
            return Int((state >> 33) % UInt64(count))
        }
    }

    private static let keys: [PropKey] = [
        .tint, .borderColor, .borderWidth, .shadow, .offsetX, .scale, .minWidth, .margin, .marginH, .marginTop,
        .placeholder, .accessibilityLabel, .contentTransition, .animation, .padding, .paddingH, .paddingLeading,
        .paddingV, .cornerRadius, .opacity, .fontSize, .font, .fontWeight, .monospaced, .lineHeight, .background,
        .foreground, .hidden, .align, .spacing, .width, .height, .lineLimit, .textAlign, .text, .spans, .clip,
        .disabled, .grow, .tooltip, .key, .markdown, .columns, .minCellWidth, .selectable, .pixelCenter
    ]

    private static func pick(_ options: [Value], _ g: inout Generator) -> Value {
        options[g.next(options.count)]
    }

    private static func constant(_ key: PropKey, _ g: inout Generator) -> Value {
        let weights: [Value] = [.string("medium"), .string("bold"), .int(11), .string("title")]
        let animations: [Value] = [.double(0), .double(0.25), .record(["duration": .double(0.2), "appear": .string("fade")])]
        let markdown: [Value] = [.bool(true), .string("bold"), .record(["weight": .string("medium"), "color": .string("#abc")])]
        let selections: [Value] = [.bool(true), .string("all"), .string("round"), .bool(false)]
        switch key {
        case .tint, .borderColor, .background, .foreground: return .string(["#ace", "#123456", "clear", "accent", "#10203040", "#fff|#000"][g.next(6)])
        case .align, .textAlign: return .string(["leading", "bottom", "center", "trailing", "natural", "firstTextBaseline"][g.next(6)])
        case .text, .placeholder, .accessibilityLabel, .tooltip, .contentTransition, .key: return .string(["", "a", "hello", "textMorph"][g.next(4)])
        case .fontWeight, .font: return pick(weights, &g)
        case .animation: return pick(animations, &g)
        case .hidden, .clip, .disabled, .monospaced: return .bool(g.next(2) == 0)
        case .width, .height: return g.next(4) == 0 ? .string("50%") : .int(g.next(80))
        case .spans: return .list([.record(["text": .string("span")])])
        case .markdown: return pick(markdown, &g)
        case .selectable, .pixelCenter: return pick(selections, &g)
        default: return .int(g.next(32))
        }
    }

    private struct Fixture {
        let document: Document
        let rows: (inout Generator, Int) -> Value
        let global: (inout Generator) -> Value
    }

    private static func fixture(seed: UInt64) -> Fixture {
        var g = Generator(state: seed)
        var exprs = [Expr(code: [.slot(0)])]
        var rowFields: [(String, PropKey)] = []
        var globalFields: [(String, PropKey)] = []
        let kinds: [NodeKind] = [.rect, .text, .zstack, .vstack, .text, .rect, .text]
        var nodes: [Node] = []
        for index in 0..<kinds.count {
            var props: [Prop] = []
            let constants = g.next(6)
            for _ in 0..<constants {
                let key = keys[g.next(keys.count)]
                props.append(Prop(key, .constant(constant(key, &g))))
            }
            for _ in 0..<g.next(4) {
                let key = keys[g.next(keys.count)]
                let field = "p\(exprs.count)"
                if g.next(3) == 0 {
                    globalFields.append((field, key))
                    exprs.append(Expr(code: [.slot(1), .field(.make(field))]))
                } else {
                    rowFields.append((field, key))
                    exprs.append(Expr(code: [.local(0), .field(.make(field))]))
                }
                props.append(Prop(key, .expr(Int32(exprs.count - 1))))
                for _ in 0..<g.next(3) {
                    let key = keys[g.next(keys.count)]
                    props.append(Prop(key, .constant(constant(key, &g))))
                }
            }
            nodes.append(Node(kind: kinds[index], props: props, children: index == 3 ? [4, 5] : []))
        }
        nodes.append(Node(kind: .forEach, props: [Prop(.items, .expr(0))], children: [0, 1, 2, 3, 6]))
        nodes.append(Node(kind: .vstack, props: [Prop(.spacing, .constant(.int(2)))], children: [7]))
        let rows: (inout Generator, Int) -> Value = { g, count in
            var items: [Value] = []
            for _ in 0..<count {
                var fields: [String: Value] = [:]
                for (name, key) in rowFields { fields[name] = constant(key, &g) }
                items.append(.record(LoomRecord(fields)))
            }
            return .list(items)
        }
        let global: (inout Generator) -> Value = { g in
            var fields: [String: Value] = [:]
            for (name, key) in globalFields { fields[name] = constant(key, &g) }
            return .record(LoomRecord(fields))
        }
        var initial = g
        let document = Document(state: [StateSlot(name: "rows", initial: rows(&initial, 12)), StateSlot(name: "global", initial: global(&initial))],
                                exprs: exprs, nodes: nodes, root: Int32(nodes.count - 1))
        return Fixture(document: document, rows: rows, global: global)
    }

    private struct Snapshot: Equatable {
        var styles: [Style] = []
        var frames: [CGRect] = []
        var stamps: [UInt32] = []
        var nodes: [Int32] = []
    }

    private func snapshot(_ runtime: LoomRuntime) -> Snapshot {
        LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 2000))
        var result = Snapshot()
        runtime.root.forEachDescendant {
            _ = $0.alignCode
            result.styles.append($0.storedStyle)
            result.frames.append($0.frame)
            result.stamps.append($0.styleStamp)
            result.nodes.append($0.node)
        }
        return result
    }

    func testRandomDocumentsMatchUnsharedApplication() {
        var shared = 0
        for seed in UInt64(6202)..<6266 {
            let fixture = StaticStyleTests.fixture(seed: seed)
            let reference = LoomRuntime(document: fixture.document, trust: .app, sharesStaticStyles: false)
            let candidate = LoomRuntime(document: fixture.document, trust: .app, sharesStaticStyles: true)
            XCTAssertEqual(reference.staticStyleCount, 0)
            var g = Generator(state: seed &* 31)
            for step in 0..<8 {
                if step > 0 {
                    let change = g.next(3)
                    let value = change == 0 ? fixture.global(&g) : fixture.rows(&g, change == 1 ? 12 : 4 + g.next(20))
                    for runtime in [reference, candidate] {
                        runtime.set(change == 0 ? "global" : "rows", value)
                        _ = runtime.flush()
                    }
                }
                let a = snapshot(reference), b = snapshot(candidate)
                guard a == b else { return XCTFail("seed \(seed) step \(step)") }
                XCTAssertEqual(reference.realizedTooltipCount, candidate.realizedTooltipCount)
            }
            shared += candidate.staticStyleCount
        }
        XCTAssertGreaterThan(shared, 64)
    }

    func testRepeatedSitesShareOneAppearancePerSite() {
        for unique in [false, true] {
            let document = LoomBenchStyleFixture.document(unique: unique)
            weak var released: LoomRuntime?
            do {
                let reference = LoomBenchStyleFixture.make(document: document, shared: false)
                let candidate = LoomBenchStyleFixture.make(document: document, shared: true)
                released = candidate
                for version in 0..<6 {
                    if version > 0 {
                        for runtime in [reference, candidate] {
                            runtime.set("rows", .list((0..<40).map { .string("#\(String(format: "%06x", version * 1024 + $0))") }))
                            _ = runtime.flush()
                        }
                    }
                    XCTAssertEqual(snapshot(reference), snapshot(candidate))
                }
                let counts = LoomBenchStyleFixture.counts(candidate)
                let baseline = LoomBenchStyleFixture.counts(reference)
                XCTAssertGreaterThanOrEqual(counts.elements, 400)
                XCTAssertEqual(counts.elements, baseline.elements)
                if unique {
                    XCTAssertEqual(counts.staticStyles, 0)
                    XCTAssertEqual(counts.rareBoxes, baseline.rareBoxes)
                } else {
                    XCTAssertEqual(counts.staticStyles, 10)
                    XCTAssertEqual(baseline.rareBoxes, 400)
                    XCTAssertLessThanOrEqual(counts.rareBoxes, 20)
                }
            }
            XCTAssertNil(released)
        }
    }

    func testNullFontInheritsTheParentFontAgain() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("""
        state titled = false
        VStack { Text("a").font(titled ? "title" : null) }.font(size: 30)
        """))
        let text = runtime.root.children[0]
        XCTAssertNil(text.style.font.style)
        XCTAssertEqual(text.style.font.merged(with: runtime.root.style.font).size, 30)
        runtime.set("titled", .bool(true))
        _ = runtime.flush()
        XCTAssertEqual(text.style.font.style, "title")
        runtime.set("titled", .bool(false))
        _ = runtime.flush()
        XCTAssertNil(text.style.font.style)
    }

    func testDynamicTextSharesModifiersAndKeepsLaterValuesInOrder() throws {
        let document = try Document(data: LoomCompiler.compile("""
        state rows = ["one", "two", "three"]
        state size = 80
        VStack {
            for row in rows {
                Text(row).font(size: 12, weight: "medium").monospaced("digits").color(.white).contentTransition("pushNumeric").padding(size)
            }
        }
        """).encoded())
        let reference = LoomRuntime(document: document, trust: .app, sharesStaticStyles: false)
        let runtime = LoomRuntime(document: document, trust: .app, sharesStaticStyles: true)
        func rows(_ runtime: LoomRuntime) -> [Element] { runtime.root.children[0].children.flatMap(\.children) }
        let initial = rows(runtime)
        XCTAssertEqual(initial.map { $0.storedStyle.text }, ["one", "two", "three"])
        let shared = try XCTUnwrap(initial[1].storedStyle.rare)
        XCTAssertTrue(initial[2].storedStyle.rare === shared)
        for target in [reference, runtime] {
            target.set("rows", .list(["", "два", "ثلاثة", "four"].map(Value.string)))
            target.set("size", .int(120))
            _ = target.flush()
        }
        XCTAssertEqual(rows(runtime).map { $0.storedStyle.text }, ["", "два", "ثلاثة", "four"])
        for (actual, expected) in zip(rows(runtime), rows(reference)) {
            XCTAssertEqual(actual.storedStyle, expected.storedStyle)
            XCTAssertEqual(actual.values, expected.values)
            XCTAssertEqual(actual.storedStyle.padding.top, 120)
        }
    }

    func testNullMonospacedKeepsTheParentSetting() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("""
        state plain = false
        VStack { Text("a").monospaced(plain ? false : null) }.monospaced()
        """))
        let text = runtime.root.children[0]
        XCTAssertEqual(text.style.font.merged(with: runtime.root.style.font).monospaced, true)
        runtime.set("plain", .bool(true))
        _ = runtime.flush()
        XCTAssertEqual(text.style.font.merged(with: runtime.root.style.font).monospaced, false)
        runtime.set("plain", .bool(false))
        _ = runtime.flush()
        XCTAssertEqual(text.style.font.merged(with: runtime.root.style.font).monospaced, true)
    }

    func testDynamicTextKeepsTextAndSpanOverridesInOrder() {
        for override in [Prop(.text, .constant(.string("fixed"))), Prop(.spans, .constant(.list([.record(["text": .string("span")])])))] {
            let node = Node(kind: .text, props: [Prop(.text, .expr(0)), Prop(.lineLimit, .constant(.int(1))), override])
            let document = Document(state: [StateSlot(name: "title", initial: .string("initial"))],
                                    exprs: [Expr(code: [.slot(0)])], nodes: [node], root: 0)
            let reference = LoomRuntime(document: document, trust: .app, sharesStaticStyles: false)
            let runtime = LoomRuntime(document: document, trust: .app, sharesStaticStyles: true)
            XCTAssertEqual(runtime.root.storedStyle, reference.root.storedStyle)
            for target in [reference, runtime] {
                target.set("title", .string("changed"))
                _ = target.flush()
            }
            XCTAssertEqual(runtime.root.storedStyle, reference.root.storedStyle)
        }
    }

    func testNullFocusAndScrollIndicatorValuesKeepTheDefaults() throws {
        let runtime = LoomRuntime(document: try LoomCompiler.compile("""
        state locked = false
        VStack {
            Rect().takesFocus(locked ? false : null)
            ScrollView { Text("a") }.scrollIndicators(locked ? false : null)
        }
        """))
        let rect = runtime.root.children[0]
        let scroll = runtime.root.children[1]
        XCTAssertFalse(rect.style.declinesFocus)
        XCTAssertTrue(scroll.style.scrollIndicators)
        runtime.set("locked", .bool(true))
        _ = runtime.flush()
        XCTAssertTrue(rect.style.declinesFocus)
        XCTAssertFalse(scroll.style.scrollIndicators)
        runtime.set("locked", .bool(false))
        _ = runtime.flush()
        XCTAssertFalse(rect.style.declinesFocus)
        XCTAssertTrue(scroll.style.scrollIndicators)
    }

    func testSharedAppearanceCopiesOnWrite() throws {
        let document = try Document(data: LoomCompiler.compile("""
        state rows = [1, 2, 3]
        state width = 1
        VStack {
            for row in rows {
                Rect().border("#123456", 2).shadow(radius: 3).frame(width: 40, height: 40).opacity(row == 2 ? 0.5 : 1)
            }
        }
        """).encoded())
        let reference = LoomRuntime(document: document, trust: .app, sharesStaticStyles: false)
        let runtime = LoomRuntime(document: document, trust: .app, sharesStaticStyles: true)
        func rows(_ runtime: LoomRuntime) -> [Element] { runtime.root.children[0].children.flatMap(\.children) }
        let rects = rows(runtime)
        XCTAssertEqual(rects.count, 3)
        XCTAssertEqual(runtime.staticStyleCount, 1)
        let shared = try XCTUnwrap(rects[1].storedStyle.rare)
        XCTAssertTrue(rects[2].storedStyle.rare === shared)
        rects[1].updateStyle { $0.borderWidth = 9 }
        XCTAssertFalse(rects[1].storedStyle.rare === shared)
        XCTAssertTrue(rects[2].storedStyle.rare === shared)
        XCTAssertEqual(rects[1].storedStyle.borderWidth, 9)
        XCTAssertEqual(rects[2].storedStyle.borderWidth, 2)
        XCTAssertEqual(rects[0].storedStyle.borderWidth, 2)
        XCTAssertEqual(shared.v.borderWidth, 2)
        for target in [reference, runtime] {
            target.set("rows", .list([1, 2, 3, 4, 5].map { .int($0) }))
            _ = target.flush()
        }
        let grown = rows(runtime)
        XCTAssertTrue(grown[4].storedStyle.rare === shared)
        XCTAssertEqual(grown[4].storedStyle, rows(reference)[4].storedStyle)
        XCTAssertEqual(grown[2].storedStyle.opacity, 1)
        XCTAssertEqual(grown[1].storedStyle.opacity, 0.5)
    }

    func testMovingOneElementKeepsItsSharedStyle() throws {
        let document = try Document(data: LoomCompiler.compile("""
        state moved = null
        state shown = null
        state tall = null
        VStack {
            for row in range(3) {
                Rect().border("#123456", 2).shadow(radius: 3).frame(width: 40, height: 40)
                    .offset(x: row == 1 ? moved : 0, y: row == 1 ? moved : 0)
                    .scale(row == 1 ? moved : 1).rotation(row == 1 ? moved : 0).opacity(row == 1 ? shown : 1)
            }
            for row in range(3) {
                Rect().border("#123456", 2).frame(width: 40, height: 40).scale(x: row == 1 ? moved : 1, y: row == 1 ? tall : 1)
            }
        }
        """).encoded())
        let reference = LoomRuntime(document: document, trust: .app, sharesStaticStyles: false)
        let runtime = LoomRuntime(document: document, trust: .app, sharesStaticStyles: true)
        func rects(_ runtime: LoomRuntime) -> [Element] { runtime.root.children.flatMap(\.children).flatMap(\.children) }
        let still = rects(runtime)[2].storedStyle, stillStretched = rects(runtime)[5].storedStyle
        let values: [(Value, CGFloat?)] = [
            (.double(0.25), 0.25), (.int(3), 3), (.null, nil), (.double(.nan), nil), (.int(3), 3), (.double(.infinity), nil), (.string("2"), 2), (.double(-0.5), -0.5),
        ]
        for ((value, number), (tall, height)) in zip(values, values.reversed()) {
            for target in [reference, runtime] {
                target.set("moved", value)
                target.set("shown", value)
                target.set("tall", tall)
                _ = target.flush()
            }
            let shown = rects(runtime)[1].storedStyle
            XCTAssertEqual(shown.offsetX, number ?? 0, "\(value)")
            XCTAssertEqual(shown.offsetY, number ?? 0, "\(value)")
            XCTAssertEqual(shown.scale, number ?? 1, "\(value)")
            XCTAssertEqual(shown.rotation, number ?? 0, "\(value)")
            XCTAssertEqual(shown.opacity, number ?? 1, "\(value)")
            XCTAssertEqual(shown.borderWidth, 2)
            XCTAssertEqual(shown, rects(reference)[1].storedStyle, "\(value)")
            XCTAssertEqual(rects(runtime)[2].storedStyle, still, "\(value)")
            let stretched = rects(runtime)[4].storedStyle
            XCTAssertEqual(stretched.scaleX, number ?? 1, "\(value)")
            XCTAssertEqual(stretched.scaleY, height ?? 1, "\(tall)")
            XCTAssertEqual(stretched, rects(reference)[4].storedStyle, "\(value) \(tall)")
            XCTAssertEqual(rects(runtime)[5].storedStyle, stillStretched, "\(value)")
        }
    }

    func testOpenCloseReleasesSharedStyles() {
        let document = LoomBenchStyleFixture.document(unique: false)
        var boxes: [() -> StyleBox<Rare>?] = []
        for _ in 0..<24 {
            let runtime = LoomBenchStyleFixture.make(document: document, shared: true)
            var last: StyleBox<Rare>?
            runtime.root.forEachDescendant { if let rare = $0.storedStyle.rare { last = rare } }
            if let box = last {
                boxes.append { [weak box] in box }
            }
            XCTAssertEqual(runtime.staticStyleCount, 10)
        }
        XCTAssertEqual(boxes.count, 24)
        XCTAssertTrue(boxes.allSatisfy { $0() == nil })
    }
}

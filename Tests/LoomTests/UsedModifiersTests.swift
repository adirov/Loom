import Foundation
import XCTest
import LoomCompiler
@testable import LoomCore

final class UsedModifiersTests: XCTestCase {
    private static let source = """
    state rows = [1, 2, 3]
    state n = 1
    List {
        for r in rows key r {
            Text("\\(r)").sticky(true)
            HStack {
                Text("\\(n)").contentTransition("numeric")
                Image("a").crossfade(0.2)
                VStack { Text("x") }.contentTransition("fade").opacity(0.5)
            }.zIndex(1).padding(4)
        }
    }
    """

    private func walkedKeys(_ document: Document) -> Set<PropKey> {
        Set(document.nodes.flatMap { $0.props.map(\.key) })
    }

    func testEveryModifierHasTheAnswerOfAWalkOverTheNodes() throws {
        let document = try LoomCompiler.compile(Self.source)
        let walked = walkedKeys(document)
        XCTAssertTrue(walked.isSuperset(of: [.sticky, .contentTransition, .crossfade, .zIndex, .opacity]))
        for key in PropKey.allCases {
            XCTAssertEqual(document.uses(key), walked.contains(key), "\(key)")
            XCTAssertEqual(document.nodes(using: key), Set(document.nodes.indices.filter { document.nodes[$0].prop(key) != nil }.map(Int32.init)), "\(key)")
        }
        XCTAssertTrue(document.uses(.blend, .zIndex))
        XCTAssertFalse(document.uses(.blend, .mask))
        XCTAssertFalse(document.uses())
    }

    func testViewsOfOneDocumentShareOneWalk() throws {
        let document = try LoomCompiler.compile(Self.source)
        XCTAssertEqual(document.usedPropScans, 0)
        let copy = document
        for _ in 0..<3 {
            XCTAssertFalse(document.hasRowPins)
            XCTAssertFalse(copy.hasFlightTargets)
            XCTAssertEqual(copy.contentTransitionNodes.filter { $0 }.count, 2)
            XCTAssertEqual(document.containerTransitionNodes.filter { $0 }.count, 1)
            XCTAssertTrue(copy.uses(.sticky))
        }
        XCTAssertEqual(document.usedPropScans, 1)
        XCTAssertEqual(copy.usedPropScans, 1)
    }

    func testAppearanceHandlersComeFromTheSharedWalk() throws {
        for (modifier, expected) in [("onAppear { n = 1 }", true), ("onDisappear { n = 1 }", true), ("onTap { n = 1 }", false)] {
            let document = try LoomCompiler.compile("state n = 0\nVStack { Text(\"a\").\(modifier) }")
            for _ in 0..<3 { XCTAssertEqual(document.hasAppearanceHandlers, expected, modifier) }
            XCTAssertEqual(document.usedPropScans, 1, modifier)
            XCTAssertFalse(document.hasRowPins)
            XCTAssertEqual(document.usedPropScans, 1, modifier)
        }
    }

    func testAChangedDocumentAnswersForItsOwnNodes() throws {
        let old = try LoomCompiler.compile(Self.source)
        XCTAssertFalse(old.uses(.blend))
        XCTAssertEqual(old.contentTransitionNodes.filter { $0 }.count, 2)
        var edited = old
        let text = try XCTUnwrap(edited.nodes.firstIndex { $0.prop(.contentTransition) != nil && $0.kind == .text })
        edited.nodes[text].props = edited.nodes[text].props.filter { $0.key != .contentTransition }
        let blend = try LoomCompiler.compile("Rect().blend(\"multiply\")")
        edited.nodes[text].props += try XCTUnwrap(blend.nodes.first { $0.prop(.blend) != nil }).props.filter { $0.key == .blend }
        XCTAssertTrue(edited.uses(.blend))
        XCTAssertEqual(edited.contentTransitionNodes.filter { $0 }.count, 1)
        XCTAssertFalse(old.uses(.blend))
        XCTAssertEqual(old.contentTransitionNodes.filter { $0 }.count, 2)
        let decoded = try Document(data: edited.encoded())
        XCTAssertEqual(decoded.usedPropScans, 0)
        XCTAssertEqual(walkedKeys(decoded), Set(PropKey.allCases.filter { decoded.uses($0) }))
    }

    func testADocumentBuiltInCodeNeverKeepsAnOldAnswer() throws {
        let blend = try XCTUnwrap(LoomCompiler.compile("Rect().blend(\"multiply\")").nodes.first { $0.prop(.blend) != nil })
        var document = Document(nodes: [Node(kind: .spacer)])
        XCTAssertFalse(document.uses(.blend))
        document.nodes.append(blend)
        XCTAssertTrue(document.uses(.blend))
        XCTAssertEqual(document.nodes(using: .blend), [1])
        document.nodes[1].props.removeAll()
        XCTAssertFalse(document.uses(.blend))
        document.nodes = [blend]
        XCTAssertEqual(document.nodes(using: .blend), [0])
        document.nodes.removeAll()
        XCTAssertFalse(document.uses(.blend))
    }

    func testViewsOnSeveralThreadsGetTheSameAnswers() throws {
        let expected = try LoomCompiler.compile(Self.source)
        let nodes = expected.contentTransitionNodes, sticky = expected.nodes(using: .sticky)
        for _ in 0..<20 {
            let document = try LoomCompiler.compile(Self.source), lock = NSLock()
            var wrong = 0
            DispatchQueue.concurrentPerform(iterations: 32) { _ in
                let right = document.uses(.sticky) && !document.uses(.mask) && document.contentTransitionNodes == nodes && document.nodes(using: .sticky) == sticky
                if !right { lock.lock(); wrong += 1; lock.unlock() }
            }
            XCTAssertEqual(wrong, 0)
            XCTAssertEqual(document.usedPropScans, 1)
        }
    }

    private static let handled = """
    state rows = [1, 2, 3]
    state shown = 0
    component Cell(title) {
        VStack {
            Text(title).tooltip("whole title")
            Rect().onAppear { shown = shown + 1 }
        }
    }
    VStack {
        List { for r in rows key r { Cell(title: "\\(r)") } }
        List { for r in rows key r { Text("\\(r)") } }
        List { for r in rows key r { if r > 1 { HStack { Text("\\(r)").onDisappear { shown = shown - 1 } } } } }
    }
    """

    private func walked(_ document: Document, from start: Int32, _ keys: Set<PropKey>) -> Bool {
        var visited = Set<Int32>()
        func visit(_ index: Int32) -> Bool {
            guard document.nodes.indices.contains(Int(index)), visited.insert(index).inserted else { return false }
            let node = document.nodes[Int(index)]
            return node.props.contains { keys.contains($0.key) } || node.children.contains(where: visit)
        }
        return visit(start)
    }

    private func assertWalkedAnswers(_ document: Document, line: UInt = #line) {
        for index in document.nodes.indices {
            let under = document.nodes[index].children.contains { walked(document, from: $0, [.onAppear, .onDisappear]) }
            XCTAssertEqual(document.handlesAppearance(under: Int32(index)), under, "\(index)", line: line)
            XCTAssertEqual(document.tooltipNodes?.contains(Int32(index)) ?? false, walked(document, from: Int32(index), [.tooltip]), "\(index)", line: line)
        }
    }

    func testAppearanceAndTooltipAnswersMatchAWalk() throws {
        let document = try LoomCompiler.compile(Self.handled)
        let lists = document.nodes.indices.filter { document.nodes[$0].kind == .list }.map { document.handlesAppearance(under: Int32($0)) }
        XCTAssertEqual(lists.filter { $0 }.count, 2)
        XCTAssertEqual(lists.count, 3)
        assertWalkedAnswers(document)
        var edited = document
        for index in edited.nodes.indices { edited.nodes[index].props.removeAll { [.onAppear, .tooltip].contains($0.key) } }
        XCTAssertNil(edited.tooltipNodes)
        assertWalkedAnswers(edited)
        assertWalkedAnswers(document)
        assertWalkedAnswers(try Document(data: edited.encoded()))
    }

    func testANodeThatContainsItselfEndsTheWalk() {
        let tooltip = Prop(.tooltip, .constant(.string("a"))), appear = Prop(.onAppear, .action(0))
        let document = Document(nodes: [Node(kind: .list, children: [1, 9]), Node(kind: .vstack, children: [0, 1, 2]), Node(kind: .rect, props: [tooltip, appear])])
        XCTAssertTrue(document.handlesAppearance(under: 0))
        XCTAssertFalse(document.handlesAppearance(under: 2))
        XCTAssertEqual(document.tooltipNodes, [0, 1, 2])
    }

    func testSecureBindingsAreRecomputedAfterEdits() {
        var doc = Document(state: [StateSlot(name: "x", initial: .null)], nodes: [Node(kind: .textField, props: [Prop(.binding, .binding(0)), Prop(.secure, .expr(0))])])
        XCTAssertEqual(doc.secretSlots, [0])
        doc.nodes[0].props[1].value = .constant(false)
        XCTAssertTrue(doc.secretSlots.isEmpty)
    }

    func testSharedAndDetachedBranchesFollowTheRoot() {
        let leaf = Node(kind: .text, props: [Prop(.tooltip, .constant("help")), Prop(.onDisappear, .action(0))])
        var doc = Document(nodes: [leaf, Node(kind: .list, children: [0]), Node(kind: .group, children: [0]), Node(kind: .vstack, children: [1, 2])], root: 3)
        XCTAssertEqual(doc.tooltipNodes, [0, 1, 2, 3])
        XCTAssertFalse(doc.handlesAppearance(under: 0))
        doc.root = 1
        XCTAssertEqual(doc.tooltipNodes, [0, 1])
        XCTAssertTrue(doc.handlesAppearance(under: 2))
        XCTAssertFalse(doc.handlesAppearance(under: -1))
    }

    func testNoAnswerWaitsForAnother() throws {
        let questions: [(Document) -> Void] = [{ _ = $0.tooltipNodes }, { _ = $0.hasAppearanceHandlers }, { _ = $0.uses(.tooltip) }, { _ = $0.handlesAppearance(under: 0) }]
        for question in questions {
            let document = try LoomCompiler.compile(Self.handled), answered = expectation(description: "answered")
            DispatchQueue.global().async {
                question(document)
                answered.fulfill()
            }
            wait(for: [answered], timeout: 10)
        }
    }

    func testAppearanceAndTooltipAnswersAgreeOnSeveralThreads() throws {
        let expected = try LoomCompiler.compile(Self.handled), indices = expected.nodes.indices.map(Int32.init)
        let tooltips = expected.tooltipNodes, handled = indices.map(expected.handlesAppearance(under:))
        for _ in 0..<20 {
            let document = try LoomCompiler.compile(Self.handled), lock = NSLock()
            var wrong = 0
            DispatchQueue.concurrentPerform(iterations: 32) { _ in
                let right = document.tooltipNodes == tooltips && indices.map(document.handlesAppearance(under:)) == handled
                if !right { lock.lock(); wrong += 1; lock.unlock() }
            }
            XCTAssertEqual(wrong, 0)
            XCTAssertEqual(document.tooltipNodeScans, 1)
        }
    }

    func testAReloadedScreenUsesItsOwnModifiersAndHandlers() throws {
        func screen(_ row: String) throws -> Document {
            try LoomCompiler.compile("""
            state n = 1
            state shown = 0
            ScrollView { List { for r in [1, 2, 3] key r { \(row) } } }
            """)
        }
        func opened(_ document: Document, n: Int) -> (heights: [CGFloat], shown: Int?) {
            let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), trust: .app), size = CGSize(width: 100, height: 400)
            _ = session.layout(in: size)
            session.runtime.set("n", .int(n))
            let root = session.layout(in: size)
            _ = session.runAppearanceHandlers()
            var heights: [CGFloat] = []
            root.forEachDescendant { if $0.kind == .rect { heights.append($0.frame.height) } }
            return (heights, session.runtime.value(of: "shown")?.asInt)
        }
        let old = try screen("Rect().frame(height: 10 * n)"), new = try screen("Rect().frame(height: 7 * n + r).onAppear { shown = shown + 1 }")
        for _ in 0..<2 {
            XCTAssertEqual(opened(old, n: 2).heights, [20, 20, 20])
            XCTAssertEqual(opened(old, n: 2).shown, 0)
            XCTAssertEqual(opened(new, n: 2).heights, [15, 16, 17])
            XCTAssertEqual(opened(new, n: 2).shown, 3)
        }
        var edited = old
        (edited.exprs, edited.actions, edited.nodes, edited.root) = (new.exprs, new.actions, new.nodes, new.root)
        XCTAssertEqual(opened(edited, n: 3).heights, [22, 23, 24])
        XCTAssertEqual(opened(edited, n: 3).shown, 3)
        XCTAssertEqual(opened(old, n: 3).shown, 0)
    }
}

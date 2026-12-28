import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class GridCellMotionTests: LoomUITestCase {
    private static let faces = ["😀", "🐻", "🍔", "⚽️", "🚗", "💡", "🔣", "Ab", "жук", "👩‍👩‍👧"]
    private let size = CGSize(width: 367, height: 400)

    private func make(_ count: Int = 400, flattens: Bool = true, dark: Bool = false, boxed: Bool = false) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("""
        state items = []
        ScrollView {
            \(boxed ? "VStack {" : "")
            LazyGrid(columns: 7, spacing: 4, cellHeight: 44) {
                for it in items key it.id {
                    ZStack { Text(it.title).font(size: 28) }.fillWidth().fillHeight().background(it.marked ? "accent@0.1" : "clear").cornerRadius(10).transition("pop").id("c\\(it.id)")
                }
            }.padding(h: 8)
            \(boxed ? "}.background(.surface)" : "")
        }.id("grid")
        """), context: LoomUIContext(theme: dark ? .dark : .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        #if !LOOM_NO_SWIFT_ENGINE
        view.renderer.flattenDrawnBoxes = flattens
        #endif
        view.renderer.scale = 2
        view.structuralAnimation = 0.25
        try show(Array(0..<count), in: view, animated: false)
        return view
    }

    private func show(_ ids: [Int], in view: LoomView, animated: Bool? = true) throws {
        let items = ids.map { id -> Value in
            let fields: [String: Value] = ["id": .int(id), "title": .string(Self.faces[id % Self.faces.count]), "marked": .bool(id % 9 == 4)]
            return .record(fields)
        }
        if let animated { view.structuralAnimation = animated ? 0.25 : 0 }
        view.runtime.set("items", .list(items))
        view.updateNow()
    }

    private func layer(_ view: LoomView, _ id: Int) throws -> LoomLayer {
        try XCTUnwrap(view.element(id: "c\(id)")?.renderObject as? LoomLayer, "\(id)")
    }

    private func grid(_ view: LoomView) throws -> ScrollLayer {
        try XCTUnwrap(view.element(id: "grid")?.renderObject as? ScrollLayer)
    }

    private func leaving(_ view: LoomView) throws -> [LoomLayer] {
        (try grid(view).content.sublayers ?? []).compactMap { $0 as? LoomLayer }.filter { $0.owner == nil }
    }

    private func isSeen(_ layer: CALayer) -> Bool { layer.frame.intersects(CGRect(origin: .zero, size: size)) }

    private func wait(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    private func open(_ view: LoomView) {
        let window = makeWindow(view)
        window.orderFrontRegardless()
        windows.append(window)
        CATransaction.flush()
    }

    func testABareCellAndASolidOneAreOneLayer() throws {
        let view = try make()
        for id in [0, 4] {
            XCTAssertTrue(try layer(view, id) is FlatLayer)
            XCTAssertNil(try layer(view, id).sublayers)
        }
        XCTAssertFalse(try layer(try make(flattens: false), 0) is FlatLayer)
    }

    func testACellThatLightsUpUnderThePointerKeepsTwoLayers() throws {
        let old = (LoomView.buttonFeedback, LoomView.buttonHoverFallback)
        defer { (LoomView.buttonFeedback, LoomView.buttonHoverFallback) = old }
        (LoomView.buttonFeedback, LoomView.buttonHoverFallback) = (true, true)
        for (role, isOneLayer) in [("", true), (".accessibility(\"a\", role: \"button\")", false)] {
            let view = LoomView(document: try LoomCompiler.compile("""
            state taps = 0
            ScrollView {
                LazyGrid(columns: 7, cellHeight: 44) {
                    for n in [1] key n { ZStack { Text("a") }.fillWidth().fillHeight().transition("pop").onTap { taps += 1 }\(role).id("cell") }
                }
            }
            """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
            view.updateNow()
            XCTAssertEqual(try XCTUnwrap(view.element(id: "cell")?.renderObject) is FlatLayer, isOneLayer, role)
        }
    }

    func testOneLayerDrawsTheSamePixels() throws {
        for dark in [false, true] {
            let one = try make(flattens: true, dark: dark), two = try make(flattens: false, dark: dark)
            for ids in [Array(0..<400), stride(from: 0, to: 400, by: 3).map { $0 }, Array(100..<130)] {
                for view in [one, two] { try show(ids, in: view, animated: false) }
                let drawn = try pixels(one)
                XCTAssertGreaterThan(Set(drawn).count, 50)
                XCTAssertEqual(drawn, try pixels(two), "dark \(dark), \(ids.count) cells")
            }
        }
    }

    func testCellsOutsideTheScreenLeaveAtOnce() throws {
        let view = try make()
        let unseen = try (0..<400).filter { (view.element(id: "c\($0)")?.renderObject as? LoomLayer).map { !isSeen($0) } ?? false }
        XCTAssertGreaterThan(unseen.count, 7)
        try show(Array(200..<400), in: view)
        let left = try leaving(view)
        XCTAssertFalse(left.isEmpty)
        for layer in left {
            XCTAssertTrue(isSeen(layer), "\(layer.frame)")
            XCTAssertNotNil(layer.animation(forKey: "retire"))
        }
    }

    func testOnlyCellsOnTheScreenPopIn() throws {
        let view = try make(14)
        try show(Array(0..<400), in: view)
        var seen = 0, unseen = 0
        for id in 14..<400 {
            guard let layer = view.element(id: "c\(id)")?.renderObject as? LoomLayer else { continue }
            if isSeen(layer) {
                seen += 1
                XCTAssertNotNil(layer.animation(forKey: "appear"), "\(id)")
                XCTAssertNotNil(layer.animation(forKey: "appearOpacity"), "\(id)")
            } else {
                unseen += 1
                XCTAssertNil(layer.animationKeys(), "\(id)")
                for child in layer.sublayers ?? [] { XCTAssertNil(child.animationKeys(), "\(id)") }
            }
        }
        XCTAssertGreaterThan(seen, 40)
        XCTAssertGreaterThan(unseen, 7)
    }

    func testTheFadeOfOneLayerIsTheFadeOfTwo() throws {
        let one = try make(14), two = try make(14, flattens: false)
        for view in [one, two] { try show(Array(0..<60), in: view) }
        let joined = try XCTUnwrap(try layer(one, 20).animation(forKey: "appearOpacity") as? CAKeyframeAnimation)
        let cell = try XCTUnwrap(try layer(two, 20).animation(forKey: "appearOpacity") as? CABasicAnimation)
        let text = try XCTUnwrap(try layer(two, 20).sublayers?.first?.animation(forKey: "appear") as? CABasicAnimation)
        XCTAssertEqual(text.keyPath, "opacity")
        XCTAssertEqual(joined.duration, max(cell.duration, text.duration))
        XCTAssertEqual(joined.values?.count, 31)
        let scales = try [one, two].map { try XCTUnwrap(try layer($0, 20).animation(forKey: "appear") as? CASpringAnimation) }
        XCTAssertEqual(scales[0].duration, scales[1].duration)
        XCTAssertEqual(scales[0].fromValue as? CGFloat, scales[1].fromValue as? CGFloat)
    }

    func testALongerUpdateGetsALongerFade() throws {
        let view = try make(14)
        for (count, seconds) in [(28, 0.25), (42, 0.5)] {
            view.structuralAnimation = seconds
            try show(Array(0..<count), in: view, animated: nil)
            let fade = try XCTUnwrap(try layer(view, count - 8).animation(forKey: "appearOpacity") as? CAKeyframeAnimation)
            XCTAssertEqual(fade.duration, seconds)
        }
    }

    func testTextCloseToTheEdgeOfItsCellKeepsItsLayer() throws {
        for (width, height, isOne) in [(46, 38, true), (47, 38, false), (46, 39, false)] {
            let view = LoomView(document: try LoomCompiler.compile("""
            state ids = []
            ScrollView {
                LazyGrid(columns: 1, spacing: 0, cellHeight: 44) {
                    for it in ids key it { ZStack { Text("a").frame(width: \(width), height: \(height)) }.frame(width: 50, height: 44).transition("pop").id("c\\(it)") }
                }
            }
            """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 50, height: 200))
            view.runtime.set("ids", .list([.int(0)]))
            view.updateNow()
            XCTAssertEqual(try layer(view, 0) is FlatLayer, isOne, "\(width) × \(height)")
        }
    }

    func testEveryCellMovesFromItsOwnPlace() throws {
        for boxed in [false, true] {
            for seconds in [0.25, 0.5] {
                let view = try make(boxed: boxed)
                let ids = try (5..<30).filter { try layer(view, $0) is FlatLayer }
                XCTAssertGreaterThan(ids.count, 15)
                let before = try ids.map { try layer(view, $0).position }
                view.structuralAnimation = seconds
                try show(Array(3..<400), in: view, animated: nil)
                for (id, start) in zip(ids, before) {
                    let layer = try layer(view, id)
                    XCTAssertNotEqual(layer.position, start)
                    let move = try XCTUnwrap(layer.animation(forKey: "position") as? CABasicAnimation, "\(id)")
                    XCTAssertEqual((move.fromValue as? NSValue)?.pointValue, start, "\(id), boxed \(boxed)")
                    XCTAssertEqual(move.duration, seconds, accuracy: 0.001)
                }
            }
        }
    }

    func testTheTextOfOneLayerMovesLikeTheTextOfTwo() throws {
        let ids = [5, 6, 7, 9, 10, 11, 12, 14]
        for scale in [1, 2] as [CGFloat] {
            var paths: [[CGFloat]] = []
            for flattens in [true, false] {
                let view = try make(flattens: flattens)
                view.renderer.scale = scale
                try show(Array(0..<399), in: view, animated: false)
                open(view)
                func places() throws -> [CGFloat] {
                    try ids.map { id in
                        let cell = try layer(view, id), shown = cell.presentation() ?? cell
                        XCTAssertEqual(cell is FlatLayer, flattens)
                        let text = try XCTUnwrap(view.element(id: "c\(id)")?.children.first).frame.midX
                        let inner = try flattens ? text : XCTUnwrap(cell.sublayers?.first).frame.midX
                        return shown.frame.minX + inner - shown.position.x
                    }
                }
                let before = try places()
                try show(Array(3..<399), in: view)
                let first = try places()
                XCTAssertNotNil(try layer(view, 5).animation(forKey: "position"))
                try show(Array(3..<399), in: view, animated: false)
                wait(0.6)
                XCTAssertNil(try layer(view, 5).animation(forKey: "position"))
                paths.append(before + first + (try places()))
            }
            XCTAssertEqual(paths[0].count, ids.count * 3)
            for (one, two) in zip(paths[0], paths[1]) { XCTAssertEqual(one, two, accuracy: 0.02, "\(scale)") }
        }
    }

    func testACellThatIsStillShownFadesEvenIfItWasSentAway() throws {
        let view = try make()
        open(view)
        try show(Array(0..<7) + Array(200..<270) + Array(7..<200), in: view)
        let sent = try (7..<14).filter { !isSeen(try layer(view, $0)) }
        XCTAssertEqual(sent.count, 7)
        CATransaction.flush()
        let shown = try sent.map { try layer(view, $0) }
        for layer in shown { XCTAssertTrue(isSeen(try XCTUnwrap(layer.presentation()))) }
        try show(Array(0..<7) + Array(200..<270) + Array(14..<200), in: view)
        for layer in shown { XCTAssertNotNil(layer.animation(forKey: "retire")) }
    }

    func testACellThatLeftTheScreenStopsMoving() throws {
        let view = try make()
        open(view)
        func order(_ ahead: Int) -> [Int] { Array(0..<7) + Array(200..<(200 + ahead)) + Array(7..<200) }
        view.structuralAnimation = 2
        try show(order(98), in: view, animated: nil)
        CATransaction.flush()
        let sent = try layer(view, 7)
        XCTAssertNotNil(sent.animation(forKey: "position"))
        let deadline = Date(timeIntervalSinceNow: 4)
        while let shown = sent.presentation(), shown.frame.minY < 640, Date() < deadline { wait(0.02) }
        XCTAssertNotNil(sent.animation(forKey: "position"))
        try show(order(91), in: view, animated: nil)
        XCTAssertTrue(try layer(view, 7) === sent)
        XCTAssertNil(sent.animationKeys())
    }

    func testOneLayerMovesLikeTwo() throws {
        for animatesEverything in [false, true] {
            var moves: [[String]] = []
            for flattens in [true, false] {
                let view = try picker(flattens: flattens)
                if animatesEverything {
                    choose(-1, from: 2..<100, in: view)
                } else {
                    view.structuralAnimation = 0.25
                    view.runtime.set("ids", .list((2..<100).map { .int($0) }))
                    view.updateNow()
                }
                moves.append(try (2..<50).map { id in
                    let move = try XCTUnwrap(try layer(view, id).animation(forKey: "position") as? CABasicAnimation, "\(id)")
                    let from = try XCTUnwrap(move.fromValue as? NSValue).pointValue
                    return "\(id) \(type(of: move)) \(from) \(move.duration) \(String(describing: move.timingFunction)) \(move.isAdditive)"
                })
            }
            XCTAssertEqual(moves[0], moves[1])
        }
    }

    func testLayersOfCellsThatLeftAreUsedAgain() throws {
        let view = try make()
        try show(Array(0..<20), in: view)
        XCTAssertFalse(try leaving(view).isEmpty)
        let deadline = Date(timeIntervalSinceNow: 5)
        while try !leaving(view).isEmpty, Date() < deadline { wait(0.02) }
        XCTAssertTrue(try leaving(view).isEmpty)
        let created = view.renderer.createdLayers
        try show(Array(0..<60), in: view)
        XCTAssertEqual(view.renderer.createdLayers, created)
        for id in 0..<60 {
            let layer = try layer(view, id)
            XCTAssertEqual(layer.opacity, 1)
            XCTAssertNil(layer.animation(forKey: "retire"))
        }
        try show(Array(0..<60), in: view, animated: false)
        wait(1.5)
        let fresh = try make(60)
        XCTAssertEqual(try pixels(view), try pixels(fresh))
    }

    private func picker(flattens: Bool, pick: Int = -1) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("""
        state pick = \(pick)
        state ids = []
        on choose(to, shown) { withAnimation(0.25) { pick = to; ids = shown } }
        ScrollView {
            LazyGrid(columns: 7, spacing: 4, cellHeight: 44) {
                for it in ids key it {
                    ZStack { Text("\\(it)").font(size: 20) }.fillWidth().fillHeight().background(it == pick ? "accent" : "clear").cornerRadius(10).transition("pop").id("c\\(it)")
                }
            }
        }
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        #if !LOOM_NO_SWIFT_ENGINE
        view.renderer.flattenDrawnBoxes = flattens
        #endif
        view.runtime.set("ids", .list((0..<100).map { .int($0) }))
        view.updateNow()
        return view
    }

    private func choose(_ pick: Int, from ids: Range<Int> = 0..<100, in view: LoomView) {
        XCTAssertTrue(view.handle("choose", [.int(pick), .list(ids.map { .int($0) })]))
        view.updateNow()
    }

    func testAHighlightFadesInAndOutOfABareCell() throws {
        let one = try picker(flattens: true), two = try picker(flattens: false)
        XCTAssertTrue(try layer(one, 3) is FlatLayer)
        for pick in [3, -1, 3] {
            var keys: [[String]] = []
            for view in [one, two] {
                choose(pick, in: view)
                let cell = try layer(view, 3)
                XCTAssertFalse(cell is FlatLayer)
                XCTAssertEqual(cell.cornerRadius, 10)
                XCTAssertEqual(cell.backgroundColor != nil, pick == 3)
                XCTAssertNil(cell.sublayers?.first?.animationKeys())
                keys.append(cell.animationKeys() ?? [])
            }
            XCTAssertEqual(keys, [["backgroundColor"], ["backgroundColor"]], "\(pick)")
        }
    }

    func testAHighlightThatIsThereFromTheStartFadesOut() throws {
        let one = try picker(flattens: true, pick: 3), two = try picker(flattens: false, pick: 3)
        XCTAssertTrue(try layer(one, 3) is FlatLayer)
        let shown = try XCTUnwrap(try layer(one, 3).backgroundColor)
        var fades: [CABasicAnimation] = []
        for view in [one, two] {
            choose(5, in: view)
            let left = try layer(view, 3)
            XCTAssertNil(left.backgroundColor)
            XCTAssertEqual(left.cornerRadius, 10)
            XCTAssertNotNil(try layer(view, 5).animation(forKey: "backgroundColor"))
            fades.append(try XCTUnwrap(left.animation(forKey: "backgroundColor") as? CABasicAnimation))
        }
        for fade in fades { XCTAssertTrue(fade.fromValue as CFTypeRef? === shown || CFEqual(fade.fromValue as CFTypeRef?, shown)) }
        XCTAssertEqual(fades[0].duration, fades[1].duration)
    }

    func testABareCellThatIsHighlightedWhileItMovesStartsFromItsOldPlace() throws {
        let view = try picker(flattens: true)
        let start = try layer(view, 5).position
        choose(5, from: 2..<100, in: view)
        let cell = try layer(view, 5)
        XCTAssertNotEqual(cell.position, start)
        let move = try XCTUnwrap(cell.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual((move.fromValue as? NSValue)?.pointValue, start)
        XCTAssertNotNil(cell.animation(forKey: "backgroundColor"))
        XCTAssertNil(cell.animation(forKey: "appear"))
    }

    private func fading() throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("""
        state box = true
        state inner = true
        state rows = []
        VStack(spacing: 0) {
            if box {
                ZStack { if inner { Rect().fill("#00ff00").frame(width: 20, height: 20).transition("fade|fade/1.0") } }.frame(width: 200, height: 40).background("#ff0000").transition("fade|fade/0.1")
            }
            for r in rows key r { Rect().fill("#0000ff").frame(width: 30, height: 30).transition("none|fade/1.0") }
        }
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        open(view)
        view.updateNow()
        CATransaction.flush()
        view.structuralAnimation = 0.25
        return view
    }

    private func set(_ slot: String, _ value: Value, in view: LoomView) {
        view.runtime.set(slot, value)
        view.updateNow()
        CATransaction.flush()
    }

    private func rectangles(_ view: LoomView) -> [LoomLayer] {
        var layers: [LoomLayer] = []
        view.runtime.root.forEachDescendant { if $0.kind == .rect, let layer = $0.renderObject as? LoomLayer { layers.append(layer) } }
        return layers
    }

    func testAChildThatFadesLongerThanItsParentIsPooledOnce() throws {
        let view = try fading()
        set("inner", .bool(false), in: view)
        wait(0.05)
        set("box", .bool(false), in: view)
        wait(2)
        view.structuralAnimation = 0
        set("rows", .list((0..<4).map { .int($0) }), in: view)
        XCTAssertEqual(Set(rectangles(view).map(ObjectIdentifier.init)).count, 4)
    }

    func testALayerThatFadesAgainOutlivesItsFirstFade() throws {
        let view = try fading()
        let child = try XCTUnwrap(rectangles(view).first), parent = try XCTUnwrap(child.superlayer)
        set("inner", .bool(false), in: view)
        wait(0.05)
        set("box", .bool(false), in: view)
        let deadline = Date(timeIntervalSinceNow: 3)
        while parent.superlayer != nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001)) }
        XCTAssertNil(child.superlayer)
        view.structuralAnimation = 0
        set("rows", .list((0..<8).map { .int($0) }), in: view)
        XCTAssertTrue(rectangles(view).contains { $0 === child })
        view.structuralAnimation = 0.25
        set("rows", .list([]), in: view)
        wait(0.3)
        XCTAssertNotNil(child.superlayer)
        XCTAssertNotNil(child.animation(forKey: "retire"))
        wait(1.2)
        XCTAssertNil(child.superlayer)
    }
}

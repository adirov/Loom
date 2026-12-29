import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutWorkFuzzTests: XCTestCase {
    typealias Fuzz = RelayoutFuzzTests

    struct Side {
        let runtime: LoomRustSession
        let measurer = Fuzz.Measurer()
        let engine: LoomHostLayout

        init(_ document: Document) {
            runtime = LoomRustSession(document: document)
            engine = LoomHostLayout(measurer: measurer)
        }

        var scroll: Element? {
            var found: Element?
            func walk(_ e: Element) {
                if found == nil, e.kind == .scroll { found = e }
                for c in e.children where found == nil { walk(c) }
            }
            walk(runtime.root)
            return found
        }

        func layout(_ size: CGSize) {
            _ = runtime.flush()
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            settle(runtime.root)
        }

        func shot() -> Fuzz.Shot {
            var shot = Fuzz.Shot()
            Fuzz.shot(runtime.root, &shot, measurer)
            return shot
        }
    }

    static func column(_ tree: Fuzz.FNode, copies: Int) -> Fuzz.FNode {
        let row = Fuzz.FNode(.block, "VStack(spacing: 2)", mods: [".padding(4)"], kids: [tree])
        let each = Fuzz.FNode(.block, "for k in range(\(copies))", kids: [row])
        let column = Fuzz.FNode(.block, "VStack(spacing: 6)", kids: [Fuzz.FNode(.leaf, "Text(s0)"), each])
        return Fuzz.FNode(.block, "ScrollView", kids: [column])
    }

    static func firstDifference(_ x: Fuzz.Shot, _ y: Fuzz.Shot) -> String {
        var at = 0
        while at < min(x.frames.count, y.frames.count), x.frames[at] == y.frames[at] { at += 1 }
        return "element \(at) \(at < x.frames.count ? "\(x.frames[at])" : "-") vs \(at < y.frames.count ? "\(y.frames[at])" : "-"); content \(x.content) vs \(y.content)"
    }

    struct Totals {
        var trees = 0
        var resizes = 0
        var deferred = 0
        var anchored = 0
        var history = 0
        var dragMeasures = (live: 0, plain: 0)
        var endMeasures = 0
    }

    static func anchor(_ side: Side) -> (child: Element, screenY: CGFloat)? {
        guard let s = side.scroll, s.scrollOffset.y > 0.5, let column = s.layoutChildren.first else { return nil }
        for c in column.layoutChildren where !c.needsLayout && c.frame.maxY + column.frame.minY > s.scrollOffset.y {
            return (c, column.frame.minY + c.frame.minY - s.scrollOffset.y)
        }
        return nil
    }

    static func liveResize(seed: UInt64, rounds: Int, totals: inout Totals) -> String? {
        let text = Fuzz.source(column(Fuzz.tree(seed: seed), copies: 24))
        guard let document = try? LoomCompiler.compile(text) else { return nil }
        totals.trees += 1
        let live = Side(document)
        let plain = Side(document)
        let names = Fuzz.names()
        let widths: [CGFloat] = [90, 150, 233.5, 320, 333, 410, 500]
        var size = CGSize(width: 320, height: 500)
        var gen = Fuzz.Generator(state: 0x11fe_0000_7e51_0000 &+ seed &* 0x2545_f491_4f6c_dd1d)
        func syncScroll() {
            if let a = live.scroll, let b = plain.scroll { b.scrollOffset.y = a.scrollOffset.y }
        }
        live.layout(size)
        plain.layout(size)
        for round in 0..<rounds {
            if let a = live.scroll, gen.next(3) > 0 {
                a.scrollOffset.y = CGFloat(gen.next(Int(max(1, a.maxScrollOffset)) + 1))
                syncScroll()
            }
            let before = (live: live.engine.measureCount, plain: plain.engine.measureCount)
            live.engine.visibleResizeOnly = true
            for _ in 0..<(1 + gen.next(5)) {
                if gen.next(4) == 0 {
                    let name = gen.pick(names)
                    let v = Fuzz.randomValue(name, &gen)
                    live.runtime.set(name, v)
                    plain.runtime.set(name, v)
                } else if gen.next(5) == 0, let a = live.scroll {
                    a.scrollOffset.y = max(0, a.scrollOffset.y + CGFloat(gen.next(400)) - 200)
                    syncScroll()
                } else {
                    size.width = gen.pick(widths)
                    if gen.next(5) == 0 { size.height = gen.pick([300, 500, 800] as [CGFloat]) }
                }
                live.layout(size)
                plain.layout(size)
                syncScroll()
            }
            totals.dragMeasures.live += live.engine.measureCount - before.live
            totals.dragMeasures.plain += plain.engine.measureCount - before.plain
            if live.engine.hasDeferredResize { totals.deferred += 1 }
            let held = anchor(live)
            live.engine.visibleResizeOnly = false
            let end = live.engine.measureCount
            if live.engine.takeDeferredResize() { live.layout(size) }
            totals.endMeasures += live.engine.measureCount - end
            totals.resizes += 1
            let x = live.shot(), y = plain.shot()
            if x != y {
                plain.runtime.root.invalidateSubtreeLayout()
                plain.layout(size)
                if plain.shot() != y {
                    totals.history += 1
                    return nil
                }
                return "seed \(seed) round \(round) size \(size): \(firstDifference(x, y))\n\(text)"
            }
            if let (c, screenY) = held, let s = live.scroll, let column = s.layoutChildren.first, s.scrollOffset.y < s.maxScrollOffset, s.scrollOffset.y > 0 {
                let now = column.frame.minY + c.frame.minY - s.scrollOffset.y
                if now != screenY { return "seed \(seed) round \(round): anchor moved from \(screenY) to \(now)\n\(text)" }
                totals.anchored += 1
            }
            syncScroll()
            live.layout(size)
            plain.layout(size)
        }
        return nil
    }

    func testVisibleColumnKeepsVerticalAlignmentAfterLiveResize() throws {
        let document = try LoomCompiler.compile("""
            ScrollView {
                VStack {
                    Text("wrapping title")
                    Rectangle().frame(width: 128, height: 30)
                }
            }
            """)
        let live = Side(document)
        let full = Side(document)
        let original = CGSize(width: 160, height: 40)
        let resized = CGSize(width: 90, height: 40)
        live.layout(original)
        live.engine.visibleResizeOnly = true
        live.layout(resized)
        live.engine.visibleResizeOnly = false
        XCTAssertFalse(live.engine.takeDeferredResize())
        full.layout(resized)
        let liveTitle = try XCTUnwrap(live.scroll?.layoutChildren.first?.layoutChildren.first)
        let fullTitle = try XCTUnwrap(full.scroll?.layoutChildren.first?.layoutChildren.first)
        XCTAssertGreaterThan(fullTitle.frame.minY, 0)
        XCTAssertEqual(liveTitle.frame, fullTitle.frame)
    }

    func testVisibleOnlyLiveResizeOfColumnsEndsLikeFullLayout() {
        let env = ProcessInfo.processInfo.environment
        let seeds = Int(env["LAYOUT_WORK_FUZZ_SEEDS"] ?? "") ?? 150
        let rounds = Int(env["LAYOUT_WORK_FUZZ_ROUNDS"] ?? "") ?? 12
        var totals = Totals()
        var failures = 0
        for seed in 0..<seeds {
            if let failure = LayoutWorkFuzzTests.liveResize(seed: UInt64(seed), rounds: rounds, totals: &totals) {
                failures += 1
                if failures <= 3 { XCTFail(failure) }
            }
        }
        if env["LAYOUT_WORK_FUZZ_REPORT"] != nil {
            print("live resize: \(totals.trees) trees, \(totals.resizes) resizes, \(totals.deferred) deferred, \(totals.anchored) anchors held, \(totals.history) trees whose plain layout depends on history, drag measures \(totals.dragMeasures.live) vs \(totals.dragMeasures.plain), \(totals.endMeasures) at the ends")
        }
        XCTAssertGreaterThan(totals.trees, seeds * 9 / 10)
        XCTAssertLessThan(totals.history, totals.trees / 10)
        XCTAssertGreaterThan(totals.deferred, totals.resizes / 2)
        XCTAssertGreaterThan(totals.anchored, totals.resizes / 2)
        XCTAssertLessThan(totals.dragMeasures.live * 2, totals.dragMeasures.plain)
        XCTAssertEqual(failures, 0)
    }
}

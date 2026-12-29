import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class HostedDocumentCycleTests: XCTestCase {
    private typealias Cycle = LoomHostedDocumentCycle

    private func committed(size: CGSize = CGSize(width: 40, height: 20), measured: CGSize = CGSize(width: 40, height: 20)) -> Cycle {
        var cycle = Cycle()
        XCTAssertTrue(cycle.begin(force: false))
        XCTAssertTrue(cycle.measures(width: nil, changed: true))
        _ = pass(&cycle, force: true, size: size)
        _ = cycle.commit(measured: measured)
        cycle.end()
        return cycle
    }

    private func pass(_ cycle: inout Cycle, force: Bool = false, needsLayout: Bool = false, removes: Bool = false, size: CGSize = CGSize(width: 40, height: 20),
                      contentFrame: CGRect? = nil, animation: Double = 0, structural: Double = 0) -> Cycle.Pass {
        cycle.pass(force: force, needsLayout: needsLayout, removes: removes, size: size, contentFrame: contentFrame ?? CGRect(origin: .zero, size: size),
                   animation: animation, structuralAnimation: structural)
    }

    func testTheFirstUpdateIsComplete() {
        var cycle = Cycle()
        XCTAssertFalse(cycle.isCommitted)
        XCTAssertTrue(cycle.begin(force: false))
        XCTAssertTrue(cycle.isUpdating)
        XCTAssertTrue(cycle.commit(measured: CGSize(width: 3, height: 4)))
        cycle.end()
        XCTAssertFalse(cycle.isUpdating)
        XCTAssertTrue(cycle.isCommitted)
        XCTAssertEqual(cycle.intrinsicSize, CGSize(width: 3, height: 4))
        XCTAssertFalse(cycle.begin(force: false))
        XCTAssertTrue(cycle.begin(force: true))
        XCTAssertFalse(cycle.commit(measured: CGSize(width: 3, height: 4)))
        XCTAssertTrue(cycle.commit(measured: CGSize(width: 3, height: 5)))
    }

    func testChangesWaitForOneUpdate() {
        var cycle = Cycle()
        XCTAssertFalse(cycle.schedule())
        XCTAssertTrue(cycle.isScheduled)

        cycle = committed()
        XCTAssertFalse(cycle.isScheduled)
        XCTAssertTrue(cycle.schedule())
        XCTAssertFalse(cycle.schedule())
        _ = cycle.begin(force: false)
        XCTAssertFalse(cycle.isScheduled)
        XCTAssertFalse(cycle.schedule())
        _ = cycle.commit(measured: .zero)
        XCTAssertTrue(cycle.isScheduled)
    }

    func testALayerThatGotAnotherSizeNeedsAnUpdate() {
        let size = CGSize(width: 40, height: 20), other = CGSize(width: 41, height: 20)
        XCTAssertFalse(Cycle().needsUpdate(for: other, sizesToFit: false))
        var cycle = committed()
        XCTAssertFalse(cycle.needsUpdate(for: size, sizesToFit: false))
        XCTAssertTrue(cycle.needsUpdate(for: other, sizesToFit: false))
        XCTAssertFalse(cycle.needsUpdate(for: other, sizesToFit: true))
        _ = cycle.begin(force: false)
        XCTAssertFalse(cycle.needsUpdate(for: other, sizesToFit: false))
    }

    func testADocumentIsMeasuredForAnotherWidthOrAChange() {
        var cycle = committed()
        XCTAssertFalse(cycle.measures(width: nil, changed: false))
        XCTAssertTrue(cycle.measures(width: nil, changed: true))
        XCTAssertTrue(cycle.measures(width: 30, changed: false))
        XCTAssertFalse(cycle.measures(width: 30, changed: false))
        XCTAssertTrue(cycle.measures(width: nil, changed: false))
    }

    func testMeasuredSizesCoverWholePoints() {
        XCTAssertEqual(Cycle.fitted(CGSize(width: 10.2, height: 7)), CGSize(width: 11, height: 7))
        XCTAssertEqual(Cycle.fitted(CGSize(width: CGFloat.infinity, height: 0.1)), CGSize(width: 0, height: 1))
        XCTAssertEqual(Cycle.fitted(CGSize(width: 0, height: CGFloat.nan)), .zero)
    }

    func testOnlyWhatChangedIsLaidOutAndDrawn() {
        var cycle = committed()
        XCTAssertEqual(pass(&cycle), .init(resized: false, laysOut: false, renders: false, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, needsLayout: true), .init(resized: false, laysOut: true, renders: true, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, force: true), .init(resized: false, laysOut: true, renders: true, animation: 0, isExplicit: false))
        let size = CGSize(width: 50, height: 20)
        XCTAssertEqual(pass(&cycle, size: size), .init(resized: true, laysOut: true, renders: true, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, size: size), .init(resized: false, laysOut: false, renders: false, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, size: size, contentFrame: CGRect(x: 1, y: 0, width: 50, height: 20)),
                       .init(resized: true, laysOut: true, renders: true, animation: 0, isExplicit: false))
    }

    func testAnimationsComeFromTheChangeOrTheHost() {
        var cycle = committed()
        XCTAssertEqual(pass(&cycle, animation: 0.3), .init(resized: false, laysOut: false, renders: true, animation: 0.3, isExplicit: true))
        XCTAssertEqual(pass(&cycle, removes: true, animation: 0.3, structural: 0.2), .init(resized: false, laysOut: false, renders: true, animation: 0.3, isExplicit: true))
        XCTAssertEqual(pass(&cycle, removes: true, structural: 0.2), .init(resized: false, laysOut: false, renders: true, animation: 0.2, isExplicit: false))
        XCTAssertEqual(pass(&cycle, removes: true), .init(resized: false, laysOut: false, renders: true, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, structural: 0.2), .init(resized: false, laysOut: false, renders: false, animation: 0, isExplicit: false))
        XCTAssertEqual(pass(&cycle, force: true, removes: true, animation: 0.3, structural: 0.2), .init(resized: false, laysOut: true, renders: true, animation: 0, isExplicit: false))
    }

    private final class Host: LoomRuntimeDelegate, TextMeasurer {
        let runtime: LoomRuntime
        var cycle = Cycle()
        var queued = 0
        var layouts = 0
        var sizes: [CGSize] = []
        private lazy var engine = LoomHostLayout(measurer: self)

        init(_ source: String) throws {
            runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
            runtime.delegate = self
        }

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: CGFloat(element.style.text.count) * 6.5, height: 10) }
        func imageSize(_ element: Element) -> CGSize { .zero }
        func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) {}
        func loomRuntimeWillScheduleActions(_ runtime: LoomRuntime) {}
        func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) { if cycle.schedule() { queued += 1 } }

        func update() {
            let force = cycle.begin(force: false)
            defer { cycle.end() }
            let result = runtime.flush()
            let measures = cycle.measures(width: nil, changed: force || result.needsLayout)
            let measured = measures ? Cycle.fitted(engine.measurePage(runtime, CGSize(width: CGFloat.infinity, height: .infinity))) : cycle.intrinsicSize
            let pass = cycle.pass(force: force, needsLayout: result.needsLayout, removes: !result.removed.isEmpty, size: measured,
                                  contentFrame: runtime.root.frame, animation: result.animation, structuralAnimation: 0)
            if pass.laysOut {
                engine.placePage(runtime, in: measured)
                layouts += 1
            }
            if cycle.commit(measured: measured) { sizes.append(measured) }
        }
    }

    func testADocumentThatFitsItsTextFollowsItsState() throws {
        let host = try Host("state word = \"abc\"\nstate seen = 1\nText(word).opacity(seen)")
        host.update()
        XCTAssertEqual(host.sizes, [CGSize(width: 20, height: 10)])
        XCTAssertEqual(host.layouts, 1)
        host.runtime.set("word", .string("abcd"))
        host.runtime.set("seen", .double(0.5))
        XCTAssertEqual(host.queued, 1)
        host.update()
        XCTAssertEqual(host.sizes.last, CGSize(width: 26, height: 10))
        XCTAssertEqual(host.layouts, 2)
        host.runtime.set("seen", .int(1))
        XCTAssertEqual(host.queued, 2)
        host.update()
        XCTAssertEqual(host.sizes.count, 2)
        XCTAssertEqual(host.layouts, 2)
    }
}

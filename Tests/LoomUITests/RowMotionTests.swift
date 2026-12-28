import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimationCA
@testable import LoomUI

final class RowMotionTests: XCTestCase {
    static let behaviors = [
        "1. The policy comes from a document: meta duration, curve and resizeTolerance, and the entryDirectives (128) and clippingDirectives (32) state tables; a missing document gives 0.2 s easeOut and empty tables",
        "2. Rows that survive a keyed insert slide from their presented frame to the new one with an additive position animation on the policy's duration and curve",
        "3. A row the plan fades in gets an opacity animation from 0 when its entry directive asks for it",
        "4. A removed row in the plan's fadeOut leaves a snapshot ghost that fades out above the rows and is gone after the motion",
        "5. slideViewport slides the view's layer additively and copies the running slide onto every follower, with the same start, including followers added while it runs",
        "6. A view hosted in a row slides from the place it was shown at to its new one, along both axes, and fades in with its row",
        "7. The parts of a reshaping row that changes its size slide up or down from the places they were shown at, on the policy's duration and curve; a new part goes with its row, a part that moves itself is left alone",
        "8. A row that gets a new height is clipped from the height it was shown at; its running fade, clip and slides of parts go on through a change that does not ask for new ones",
    ]

    private func policy(clips: String = "false") throws -> LoomRowMotion.Policy {
        LoomRowMotion.Policy(document: try LoomCompiler.compile(Self.fixture("row-motion-policy").replacingOccurrences(of: "bits => false", with: "bits => \(clips)")))
    }

    private func makeView(_ fixture: String, state: [String: Value] = [:]) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(Self.fixture(fixture)), context: LoomUIContext(theme: .light, localize: { $0 }),
                            initialState: state, frame: NSRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    private func layer(_ id: String, in view: LoomView) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer, id)
    }

    private func change(_ state: [String: Int], in view: LoomView, _ motion: LoomRowMotion, _ plan: LoomRowMotionPlan, reshaping: Set<AnyHashable> = []) {
        motion.begin(view: view, reshaping: reshaping, rows: { self.rows(view) })
        for (name, value) in state { view.runtime.set(name, .int(value)) }
        view.updateNow()
        motion.end(plan, view: view, rows: { self.rows(view) })
    }

    private func makeList(_ rows: [Int]) throws -> LoomView {
        try makeView("row-motion-list", state: ["rows": .list(rows.map(Value.int))])
    }

    private func targets(_ view: LoomView, root: CALayer, presented: Bool) -> [AnyHashable: LoomRowMotion.Target] {
        rows(view).compactMapValues { LoomRowMotion.drawnTarget(of: $0, view: view, root: root, presented: presented) }
    }

    private func rows(_ view: LoomView) -> [AnyHashable: Element] {
        Dictionary(uniqueKeysWithValues: (0 ... 4).compactMap { id in view.element(id: "r\(id)").map { (AnyHashable(id), $0) } })
    }

    func testThePolicyIsReadFromTheDocument() throws {
        let policy = try policy()
        XCTAssertEqual(policy.duration, 0.3)
        XCTAssertEqual(policy.curve, .linear)
        XCTAssertEqual(policy.resizeTolerance, 0.5)
        XCTAssertEqual(policy.entryDirectives.count, 128)
        XCTAssertEqual(policy.entryDirectives[4], 1)
        XCTAssertEqual(policy.entryDirectives[32], 4)
        XCTAssertEqual(policy.entryDirectives[36], 5)
        XCTAssertEqual(policy.clippingDirectives, [Bool](repeating: false, count: 32))

        let fallback = LoomRowMotion.Policy(document: nil)
        XCTAssertEqual(fallback.duration, 0.2)
        XCTAssertEqual(fallback.curve, .easeOut)
        XCTAssertEqual(fallback.entryDirectives, [Int](repeating: 0, count: 128))
        let eased = LoomRowMotion.Policy(document: try LoomCompiler.compile("meta curve = \"easeInOut\"\nSpacer()"))
        XCTAssertEqual(eased.curve, .easeInEaseOut)
        XCTAssertEqual(eased.timing, CAMediaTimingFunction(name: .easeInEaseOut))
    }

    func testAKeyedInsertSlidesTheSurvivorsAndFadesTheNewRow() throws {
        let view = try makeList([1, 2, 3])
        let root = try XCTUnwrap(view.layer)
        let before = targets(view, root: root, presented: false)
        let motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        motion.begin(view: view, rows: { self.rows(view) })
        view.runtime.set("rows", .list([0, 1, 2, 3].map { .int($0) }))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, rows: { self.rows(view) })

        let after = targets(view, root: root, presented: false)
        for id in 1 ... 3 {
            let was = try XCTUnwrap(before[AnyHashable(id)])
            let now = try XCTUnwrap(after[AnyHashable(id)])
            XCTAssertEqual(now.frame.minY - was.frame.minY, 40, accuracy: 0.5)
            for layer in now.layers {
                let slide = try XCTUnwrap(layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation)
                XCTAssertTrue(slide.isAdditive)
                XCTAssertEqual(abs(try XCTUnwrap((slide.fromValue as? NSValue)?.pointValue.y)), 40, accuracy: 0.5)
                XCTAssertEqual(slide.duration, 0.3)
                XCTAssertEqual(slide.timingFunction, CAMediaTimingFunction(name: .linear))
            }
        }
        let inserted = try XCTUnwrap(after[AnyHashable(0)])
        XCTAssertFalse(inserted.layers.isEmpty)
        for layer in inserted.layers {
            let fade = try XCTUnwrap(layer.animation(forKey: "opacity") as? CABasicAnimation)
            XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 0)
            XCTAssertEqual(fade.duration, 0.3)
            XCTAssertNil(layer.animation(forKey: LoomRowMotion.positionKey))
        }
        XCTAssertFalse(motion.isActive)
    }

    func testAHostedViewSlidesFromItsPlaceAndFadesInWithItsRow() throws {
        let view = try makeList([]), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        let known = CALayer(), added = CALayer(), entering = CALayer()
        func row(at top: CGFloat, hosting hosted: [(layer: CALayer, left: CGFloat)]) -> LoomRowMotion.Target {
            LoomLayerTransaction.begin(animated: false)
            for (layer, left) in hosted {
                root.addSublayer(layer)
                layer.frame = CGRect(x: left, y: top, width: 40, height: 40)
            }
            LoomLayerTransaction.commit()
            return LoomRowMotion.Target(layers: [], frame: CGRect(x: 0, y: top, width: 200, height: 40), isLayerless: true, natives: hosted.map(\.layer))
        }
        motion.begin(view: view, targets: { _, _ in [1: row(at: 0, hosting: [(known, 10)])] })
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, targets: { _, _ in
            [0: row(at: 0, hosting: [(entering, 10)]), 1: row(at: 40, hosting: [(known, 30), (added, 80)])]
        })

        for (layer, start) in [(known, CGPoint(x: -20, y: -40)), (added, CGPoint(x: 0, y: -40))] {
            let slide = try XCTUnwrap(layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation)
            XCTAssertTrue(slide.isAdditive)
            XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue, start)
            XCTAssertNil(layer.animation(forKey: LoomRowMotion.fadeKey))
        }
        let fade = try XCTUnwrap(entering.animation(forKey: LoomRowMotion.fadeKey) as? CABasicAnimation)
        XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 0)
        XCTAssertEqual((fade.toValue as? NSNumber)?.floatValue, 1)
        XCTAssertNil(entering.animation(forKey: LoomRowMotion.positionKey))
    }

    func testAPartThatAppearsByItselfIsNotHeldAtItsFirstOpacity() throws {
        let view = try makeList([]), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy())
        let hidden = CALayer(), rising = CALayer()
        for (layer, opacity) in [(hidden, Float(0)), (rising, 0.3)] {
            (layer.frame, layer.opacity) = (CGRect(x: 0, y: 0, width: 40, height: 40), opacity)
            root.addSublayer(layer)
        }
        motion.begin(view: view, targets: { _, _ in [:] })
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, targets: { _, _ in
            [0: LoomRowMotion.Target(layers: [], frame: CGRect(x: 0, y: 0, width: 200, height: 40), isLayerless: true, natives: [hidden, rising])]
        })
        XCTAssertNil(hidden.animation(forKey: LoomRowMotion.fadeKey))
        XCTAssertNil(try XCTUnwrap(rising.animation(forKey: LoomRowMotion.fadeKey) as? CABasicAnimation).toValue)
    }

    func testThePartsOfARowThatChangesItsHeightSlideFromWhereTheyWere() throws {
        LoomLayerPresentation.evaluatesAnimations = true
        defer { LoomLayerPresentation.evaluatesAnimations = false }
        let view = try makeView("row-motion-message"), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy()), plan = LoomRowMotionPlan(slides: true, resizes: true)
        motion.scheduleRestore = { _, work in work() }
        func slide(_ id: String) throws -> CABasicAnimation? { try layer(id, in: view).animation(forKey: LoomRowMotion.innerKey) as? CABasicAnimation }
        func top(_ id: String, shown: Bool = true) throws -> CGFloat { try XCTUnwrap(LoomRowMotion.frame(of: try layer(id, in: view), presented: shown, in: root)).minY }
        let start = try top("time")

        change(["lines": 2], in: view, motion, plan, reshaping: [1])
        let time = try XCTUnwrap(slide("time"))
        XCTAssertTrue(time.isAdditive)
        XCTAssertEqual(time.duration, 0.3)
        XCTAssertEqual(time.timingFunction, CAMediaTimingFunction(name: .linear))
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertEqual(abs(try top("time", shown: false) - start), 30, accuracy: 0.5)
        XCTAssertNotNil(try layer("mark", in: view).animation(forKey: "position"))
        for id in ["text", "more", "mark"] { XCTAssertNil(try slide(id), id) }

        change(["head": 10], in: view, motion, plan, reshaping: [1])
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertIdentical(try slide("time"), time)
        change(["lines": 1], in: view, motion, plan, reshaping: [1])
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertNil(try slide("time"))
        change(["lines": 2], in: view, motion, plan)
        XCTAssertNil(try slide("time"))
    }

    func testARunningFadeAndClipOfARowGoOnInTheNextChange() throws {
        let view = try makeView("row-motion-message"), motion = LoomRowMotion(policy: try policy(clips: "true")), row = try layer("r1", in: view)
        motion.scheduleRestore = { _, work in work() }
        change(["width": 150], in: view, motion, LoomRowMotionPlan(slides: true, resizes: true))
        XCTAssertNil(row.mask)
        change(["lines": 2], in: view, motion, LoomRowMotionPlan(slides: true, resizes: true, fadeIn: [1]))
        let fade = try XCTUnwrap(row.animation(forKey: LoomRowMotion.fadeKey)), mask = try XCTUnwrap(row.mask), clip = try XCTUnwrap(mask.animation(forKey: LoomRowMotion.clipKey))
        let bounds = try XCTUnwrap((clip as? CAAnimationGroup)?.animations?.first as? CABasicAnimation)
        XCTAssertEqual([bounds.fromValue, bounds.toValue].map { ($0 as? NSValue)?.rectValue.height }, [40, 70])

        change(["head": 10], in: view, motion, LoomRowMotionPlan(slides: true))
        XCTAssertNotNil(row.animation(forKey: LoomRowMotion.positionKey))
        XCTAssertIdentical(row.animation(forKey: LoomRowMotion.fadeKey), fade)
        XCTAssertIdentical(row.mask, mask)
        XCTAssertIdentical(mask.animation(forKey: LoomRowMotion.clipKey), clip)
    }

    func testARemovedRowFadesOutAsAGhost() throws {
        let view = try makeList([1, 2, 3])
        let root = try XCTUnwrap(view.layer)
        let motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        let sublayers = root.sublayers?.count ?? 0
        motion.begin(view: view, removing: [2], rows: { self.rows(view) })
        view.runtime.set("rows", .list([1, 3].map { .int($0) }))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeOut: [2]), view: view, rows: { self.rows(view) })

        let ghost = try XCTUnwrap(root.sublayers?.last)
        XCTAssertEqual(root.sublayers?.count, sublayers + 1)
        XCTAssertNotNil(ghost.contents)
        XCTAssertEqual(ghost.zPosition, 1)
        XCTAssertEqual(ghost.opacity, 0)
        let fade = try XCTUnwrap(ghost.animation(forKey: "opacity") as? CABasicAnimation)
        XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 1)
        XCTAssertEqual((fade.toValue as? NSNumber)?.floatValue, 0)
        XCTAssertEqual(fade.duration, 0.3)
        fade.delegate?.animationDidStop?(fade, finished: true)
        XCTAssertNil(ghost.superlayer)
    }

    func testViewportSlidesReachEveryFollowerWithTheSameStart() throws {
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let document = try LoomCompiler.compile("Spacer()")
        let frame = NSRect(x: 0, y: 0, width: 100, height: 100)
        let history = LoomView(document: document, context: context, frame: frame, trust: .app)
        let early = LoomView(document: document, context: context, frame: frame, trust: .app)
        let late = LoomView(document: document, context: context, frame: frame, trust: .app)
        early.wantsLayer = true
        late.wantsLayer = true
        history.followViewportSlides(early)
        history.slideViewport(by: 0, duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut))
        XCTAssertNil(history.layer?.animationKeys())

        history.slideViewport(by: 24, duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut))
        let layer = try XCTUnwrap(history.layer)
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix(LoomView.viewportSlidePrefix) })
        let slide = try XCTUnwrap(layer.animation(forKey: key) as? CABasicAnimation)
        XCTAssertTrue(slide.isAdditive)
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue.y, 24)
        XCTAssertEqual(slide.duration, 0.25)
        let start = layer.convertTime(slide.beginTime, to: nil)

        history.followViewportSlides(late)
        for follower in [early, late] {
            let copy = try XCTUnwrap(follower.layer?.animation(forKey: key) as? CABasicAnimation)
            XCTAssertEqual((copy.fromValue as? NSValue)?.pointValue.y, 24)
            XCTAssertEqual(try XCTUnwrap(follower.layer).convertTime(copy.beginTime, to: nil), start, accuracy: 0.000_001)
        }

        history.stopFollowingViewportSlides(late)
        history.slideViewport(by: -10, duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut))
        XCTAssertEqual(early.layer?.animationKeys()?.count, 2)
        XCTAssertEqual(late.layer?.animationKeys()?.count, 1)
    }
}

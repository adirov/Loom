import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class MetalGlassCaptureTests: XCTestCase {
    private final class Layer: MetalGlassCaptureLayer {
        let name: String
        weak var superlayer: Layer?
        var mask: Layer?
        var sublayers: [Layer]?
        var isHidden = false
        var bounds: CGRect
        let frame: CGRect
        var masksToBounds = false
        var glassKind = MetalGlassLayerKind.plain
        var glassContents = MetalGlassLayerContents.none
        var fitsGlassContents = false
        var fillsGlass = false
        var filtersGlass = false
        var filtersGlassBackdrop = false
        var blendsGlass = false
        var animatesGlass = false
        var glassTransform = LoomTransform3D.identity
        var contentsScale: CGFloat = 2
        var borderWidth: CGFloat = 0
        var shadowOpacity: Float = 0
        var cornerRadius: CGFloat = 0
        var opacity: Float = 1
        var zPosition: CGFloat = 0
        var shouldRasterize = false

        init(_ name: String, _ frame: CGRect = CGRect(x: 0, y: 0, width: 400, height: 300), _ children: Layer...) {
            self.name = name
            self.frame = frame
            bounds = CGRect(origin: .zero, size: frame.size)
            for child in children { addSublayer(child) }
        }

        func addSublayer(_ layer: Layer) {
            layer.superlayer = self
            sublayers = (sublayers ?? []) + [layer]
        }

        func convert(_ rect: CGRect, from layer: Layer?) -> CGRect { rect }
    }

    private func box(_ x: CGFloat, _ y: CGFloat = 0, _ width: CGFloat = 40, _ height: CGFloat = 40) -> CGRect { CGRect(x: x, y: y, width: width, height: height) }

    private func fill(_ name: String, _ frame: CGRect) -> Layer {
        let layer = Layer(name, frame)
        layer.fillsGlass = true
        return layer
    }

    private func glass(_ name: String, _ frame: CGRect, _ children: Layer...) -> Layer {
        let layer = Layer(name, frame, Layer(name + ".output", frame))
        layer.sublayers?[0].glassKind = .measured
        for child in children { layer.addSublayer(child) }
        return layer
    }

    private func stacked(fade opacity: Float = 0.5, beside: Bool = false, shared: Float = 1) -> (root: Layer, lower: Layer, upper: Layer, page: Layer, branch: Layer, card: Layer) {
        let lower = Layer("lower"), upper = Layer("upper"), page = fill("page", box(0)), card = fill("card", box(40))
        let branch = Layer("fade", box(0), lower)
        if beside { branch.addSublayer(fill("beside", box(0))) }
        branch.opacity = opacity
        let body = Layer("body", box(0), page, branch, card, Layer("over", box(0), upper))
        body.opacity = shared
        return (Layer("root", box(0), body), lower, upper, page, branch, card)
    }

    func testALowerGlassFadedUnderStaticLayersIsDescribedForTheOneAboveIt() throws {
        let tree = stacked()
        let fade = try XCTUnwrap(tree.lower.fade(beneath: tree.upper, in: tree.root))
        XCTAssertEqual(fade.faded.map(\.name), ["lower", "fade"])
        XCTAssertEqual(fade.shared.map(\.name), ["body", "root"])
        XCTAssertEqual(fade.opacity, 0.5)
        XCTAssertEqual(fade.earlier, [ObjectIdentifier(tree.page), ObjectIdentifier(tree.branch)])
        XCTAssertFalse(fade.earlier.contains(ObjectIdentifier(tree.card)))
    }

    func testAFadeThatCannotBeComposedApartIsRefused() {
        let beside = stacked(beside: true)
        XCTAssertNil(beside.lower.fade(beneath: beside.upper, in: beside.root))
        let shared = stacked(shared: 0.9)
        XCTAssertNil(shared.lower.fade(beneath: shared.upper, in: shared.root))
        let reversed = stacked()
        XCTAssertNil(reversed.upper.fade(beneath: reversed.lower, in: reversed.root))
        XCTAssertNil(reversed.branch.fade(beneath: reversed.lower, in: reversed.root))
    }

    func testPaintOutsideAnAreaCountsUnlessAClipHoldsIt() {
        let area = box(0, 0, 100, 100), clip = Layer("clip", box(10, 10), fill("wide", box(-200, 0, 600, 40))), apart = fill("apart", box(500))
        clip.masksToBounds = true
        let owner = Layer("owner", box(0, 0, 400, 300), clip, apart)
        XCTAssertTrue(owner.paints(onlyWithin: area, apart: apart, frame: { $0.frame }))
        XCTAssertFalse(owner.paints(onlyWithin: area, apart: nil, frame: { $0.frame }))
        clip.masksToBounds = false
        XCTAssertFalse(owner.paints(onlyWithin: area, apart: apart, frame: { $0.frame }))
    }

    private func collect(_ root: Layer, glasses: [Layer], skipped: [Layer] = [], apart: Set<String> = [], unplanned: Set<String> = [],
                         measured: ((String) -> Void)? = nil) -> (names: [String], below: [[Int]], outputs: Int, clips: [[Int]?]) {
        var layout = MetalGlassBatchLayout<String>()
        let outputs = layout.collect(glasses.map { ($0, $0) }, in: root, skipped: Set(skipped.map { ObjectIdentifier($0) }), scale: 2, frame: {
            measured?($0.name)
            return $0.frame
        }, candidate: { layer -> MetalGlassCandidate<String>? in
            guard !unplanned.contains(layer.name), let output = layer.sublayers?.first else { return nil }
            return MetalGlassCandidate(glass: layer.name, output: ObjectIdentifier(output), canvas: layer.frame, origin: [Int(layer.frame.minX * 2), Int(layer.frame.minY * 2)],
                                       width: Int(layer.frame.width * 2), height: Int(layer.frame.height * 2), isApart: apart.contains(layer.name))
        })
        return (layout.members.map(\.glass), layout.members.map(\.below), outputs.count, layout.members.map(\.clip))
    }

    func testGlassesShareACaptureUntilSomethingIsPaintedBetweenThem() {
        let a = glass("a", box(0)), b = glass("b", box(100)), c = glass("c", box(130)), d = glass("d", box(0, 100))
        let shared = collect(Layer("root", box(0, 0, 400, 300), fill("page", box(0, 0, 400, 300)), a, b, c, d), glasses: [a, b, c, d])
        XCTAssertEqual(shared.names, ["a", "b", "c", "d"], "what lies under the first glass is in the capture")
        XCTAssertEqual(shared.below, [[], [], [1], []])
        XCTAssertEqual(shared.outputs, 4)
        let split = collect(Layer("root", box(0, 0, 400, 300), a, fill("card", box(110)), b, c, d), glasses: [a, b, c, d])
        XCTAssertEqual(split.names, ["a", "d"], "a glass above one that is drawn apart is drawn apart too")
        XCTAssertEqual(split.outputs, 2)
    }

    func testTheContentOfAGlassIsPaintedAboveIt() {
        let a = glass("a", box(0), fill("a.text", box(30, 0, 30, 10))), b = glass("b", box(55)), c = glass("c", box(100))
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), a, b, c), glasses: [a, b, c]).names, ["a", "c"])
        let filled = glass("a", box(0, 0, 60, 40))
        filled.fillsGlass = true
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), filled, b, c), glasses: [filled, b, c]).names, ["a", "c"])
    }

    func testTheOutputOfAGlassInTheCaptureIsNotContent() {
        let a = glass("a", box(0)), b = glass("b", box(30))
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), a, b), glasses: [a, b]).names, ["a", "b"])
        let c = glass("c", box(200)), apart = glass("apart", box(0)), above = glass("above", box(30))
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), c, apart, above), glasses: [c, apart, above], apart: ["apart"]).names, ["c"])
        let missing = collect(Layer("root", box(0, 0, 400, 300), c, apart, above), glasses: [c, apart, above], unplanned: ["apart"])
        XCTAssertEqual(missing.names, ["c"], "a glass without a plan still shows its old picture")
    }

    func testHiddenAndSkippedLayersLeaveTheCaptureAlone() {
        let a = glass("a", box(0)), b = glass("b", box(100)), cover = fill("cover", box(90, 0, 60, 40))
        let root = Layer("root", box(0, 0, 400, 300), a, cover, b)
        XCTAssertEqual(collect(root, glasses: [a, b]).names, ["a"])
        XCTAssertEqual(collect(root, glasses: [a, b], skipped: [cover]).names, ["a", "b"])
        cover.isHidden = true
        XCTAssertEqual(collect(root, glasses: [a, b]).names, ["a", "b"])
        b.isHidden = true
        XCTAssertEqual(collect(root, glasses: [a, b]).names, ["a"])
    }

    func testAClippedContainerCutsItsGlassAndItsContent() {
        let a = glass("a", box(0)), inner = glass("inner", box(100)), wide = fill("wide", box(150, 0, 200, 40)), b = glass("b", box(300))
        let clip = Layer("clip", box(90, 0, 80, 30), inner, wide)
        let root = Layer("root", box(0, 0, 400, 300), a, clip, b)
        XCTAssertEqual(collect(root, glasses: [a, inner, b]).names, ["a", "inner"])
        clip.masksToBounds = true
        let cut = collect(root, glasses: [a, inner, b])
        XCTAssertEqual(cut.names, ["a", "inner", "b"])
        XCTAssertEqual(cut.clips, [nil, [180, 0, 340, 60], nil])
        clip.cornerRadius = 8
        XCTAssertEqual(collect(root, glasses: [a, inner, b]).names, ["a", "b"], "round corners cannot be cut out of a shared capture")
    }

    func testAFilledFirstGlassWithoutAPlanStillCoversTheNextOne() {
        let first = glass("first", box(0)), b = glass("b", box(30)), c = glass("c", box(200))
        first.fillsGlass = true
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), first, b, c), glasses: [first, b, c], unplanned: ["first"]).names, ["c"])
    }

    func testAMaskedLayerCutsItsGlassButItsOwnPaintKeepsItsReach() {
        let a = glass("a", box(0)), card = fill("card", box(50, 0, 30, 40)), close = glass("close", box(80.5)), b = glass("b", box(100))
        card.masksToBounds = true
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), a, card, close), glasses: [a, close]).names, ["a"])
        b.masksToBounds = true
        XCTAssertEqual(collect(Layer("root", box(0, 0, 400, 300), a, b), glasses: [a, b]).clips, [nil, [200, 0, 280, 80]])
    }

    func testTheWalkEndsAfterTheLastGlassAndMeasuresOnlyWhatMatters() {
        let a = glass("a", box(0)), b = glass("b", box(100)), group = Layer("group", box(0, 0, 400, 300), b)
        let early = Layer("early", box(0), fill("early.fill", box(0))), between = fill("between", box(200))
        early.masksToBounds = true
        var measured: [String] = []
        let shared = collect(Layer("root", box(0, 0, 400, 300), early, Layer("empty"), a, between, group, fill("late", box(0))), glasses: [a, b], measured: { measured.append($0) })
        XCTAssertEqual(shared.names, ["a", "b"])
        XCTAssertEqual(measured, ["a", "between", "b"], "what lies below the first glass cannot be painted over it")
    }

    func testAnythingThatChangesAGlassKeepsItOutOfTheCapture() {
        let changes: [(String, (Layer) -> Void)] = [
            ("opacity", { $0.opacity = 0.5 }), ("mask", { $0.mask = Layer("mask") }), ("filters", { $0.filtersGlass = true }), ("blend", { $0.blendsGlass = true }),
            ("raster", { $0.shouldRasterize = true }), ("depth", { $0.zPosition = 1 }), ("animation", { $0.animatesGlass = true }),
            ("scale", { $0.glassTransform = LoomTransform3D.identity.scaledBy(x: 1.1, y: 1, z: 1) }), ("tilt", { $0.glassTransform.m34 = -0.001 }),
        ]
        for (name, change) in changes {
            for atParent in [true, false] {
                let own = glass("own", box(100)), parent = Layer("parent", box(90, 0, 60, 60), own), root = Layer("root", box(0, 0, 400, 300), parent)
                XCTAssertTrue(own.showsGlassAsItIs(in: root))
                change(atParent ? parent : own)
                XCTAssertFalse(own.showsGlassAsItIs(in: root), name)
            }
        }
        let own = glass("own", box(100)), parent = Layer("parent", box(90, 0, 60, 60), own), root = Layer("root", box(0, 0, 400, 300), parent)
        parent.glassTransform = LoomTransform3D.identity.translatedBy(x: 5, y: -3, z: 0)
        root.opacity = 0.5
        XCTAssertTrue(own.showsGlassAsItIs(in: root), "moved layers and the root itself change nothing")
        XCTAssertFalse(root.showsGlassAsItIs(in: own))
    }

    func testOnlyLayersThatShowSomethingPaint() {
        let layer = Layer("layer")
        layer.cornerRadius = 8
        XCTAssertFalse(layer.paintsUnderGlass)
        let changes: [(Layer) -> Void] = [
            { $0.fillsGlass = true }, { $0.borderWidth = 0.5 }, { $0.shadowOpacity = 0.1 }, { $0.filtersGlass = true }, { $0.filtersGlassBackdrop = true },
            { $0.blendsGlass = true }, { $0.glassContents = .unknown }, { $0.glassContents = .image(width: 1, height: 1) }, { $0.glassKind = .measured }, { $0.glassKind = .unknown },
        ]
        for (index, change) in changes.enumerated() {
            let layer = Layer("layer")
            change(layer)
            XCTAssertTrue(layer.paintsUnderGlass, "\(index)")
        }
    }

    func testAPictureReachesAsFarAsItIsLargerThanItsLayer() {
        let layer = Layer("layer", box(0, 0, 50, 20))
        XCTAssertEqual(layer.reachUnderGlass, 1)
        layer.glassContents = .image(width: 100, height: 60)
        XCTAssertEqual(layer.reachUnderGlass, 11)
        layer.glassContents = .image(width: 130, height: 60)
        XCTAssertEqual(layer.reachUnderGlass, 16)
        layer.glassContents = .image(width: 20, height: 10)
        XCTAssertEqual(layer.reachUnderGlass, 1)
        layer.glassContents = .image(width: 130, height: 60)
        layer.fitsGlassContents = true
        XCTAssertEqual(layer.reachUnderGlass, 1)
        layer.fitsGlassContents = false
        layer.contentsScale = 0
        XCTAssertEqual(layer.reachUnderGlass, LoomCaptureTraversal.reach)
        layer.glassContents = .unknown
        layer.contentsScale = 2
        XCTAssertEqual(layer.reachUnderGlass, LoomCaptureTraversal.reach)
        layer.masksToBounds = true
        XCTAssertEqual(layer.reachUnderGlass, 1)
        layer.shadowOpacity = 0.2
        XCTAssertEqual(layer.reachUnderGlass, LoomCaptureTraversal.reach)
        let other = Layer("other")
        other.glassKind = .measured
        XCTAssertEqual(other.reachUnderGlass, 1)
        other.filtersGlass = true
        XCTAssertEqual(other.reachUnderGlass, LoomCaptureTraversal.reach)
        other.filtersGlass = false
        other.glassKind = .unknown
        XCTAssertEqual(other.reachUnderGlass, LoomCaptureTraversal.reach)
    }

    func testACaptureIsStaleUntilTheGlassDrewIt() {
        func stale(active: Bool = false, isDirty: Bool = false, drawnKey: Int? = 7, hasOutput: Bool = true) -> Bool {
            MetalGlassContent(key: 7, active: active, isDirty: isDirty, drawnKey: drawnKey, hasOutput: hasOutput).stale
        }
        XCTAssertFalse(stale())
        XCTAssertTrue(stale(active: true))
        XCTAssertTrue(stale(isDirty: true))
        XCTAssertTrue(stale(drawnKey: 8))
        XCTAssertTrue(stale(drawnKey: nil))
        XCTAssertTrue(stale(hasOutput: false))
        XCTAssertEqual(MetalGlassSharedCapture.frame(of: [20, 30, 180, 80], scale: 2), CGRect(x: 10, y: 15, width: 90, height: 40))
    }
}

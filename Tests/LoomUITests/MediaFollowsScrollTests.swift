import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class FollowRow: LoomNativeControl {
    let view = NSView()
    private(set) var updateCount = 0

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        updateCount += 1
    }
}

private final class HostedFollowRow: LoomHostedLayer {
    let layer = CALayer()

    func update(_ element: Element, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
}

final class MediaFollowsScrollTests: LoomUITestCase {
    private func makeView(follow: Bool, native: Bool, wrapped: Bool = false, tallRow: Int? = nil, hosted: Bool = false,
                          rowModifier: String = "", loopModifier: String = "", states: String = "") throws -> LoomView {
        let height = tallRow.map { "r == \($0) ? 100 : rowHeight" } ?? "rowHeight"
        let media = #"Media("row:\(r)").frame(height: \#(height)).fillWidth().id("m\(r)")"# + rowModifier
        let row = wrapped ? "VStack { \(media) }.background(.background)" : media
        let view = try loomView("""
        state rows = []
        state rowHeight = 50
        \(states)
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r { \(row) }\(loopModifier)
            }
        }
        """, width: 300, height: 400, encoded: true)
        view.hostedViewsFollowScroll = native
        view.mediaFollowsScroll = follow
        view.media = { _, _ in FollowRow() }
        if hosted { view.hostedLayers = { _ in HostedFollowRow() } }
        if tallRow != nil { view.runtime.rowHeightHint = { _, _ in 50 } }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        view.runtime.set("rows", .list((1...40).map { .int($0) }))
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func rows(_ view: LoomView) -> [(Element, NSView)] {
        var found: [(Element, NSView)] = []
        view.runtime.root.forEachDescendant { e in
            if e.kind == .media, let v = view.nativeView(for: e) { found.append((e, v)) }
        }
        return found
    }

    func testLayerlessFramesMatchLayeredMediaAfterBottomAnchoredInsert() throws {
        let doc = try Document(data: LoomCompiler.compile(#"""
        state rows = [1, 2, 3]
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r { Media("row:\(r)").frame(height: 49.25).fillWidth().id("m\(r)") }
            }
        }
        """#).encoded())
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        for scale: CGFloat in [1, 2] {
            let followed = LoomView(document: doc, frame: frame)
            let layered = LoomView(document: doc, frame: frame)
            followed.mediaFollowsScroll = true
            for view in [followed, layered] {
                view.renderer.scale = scale
                view.layoutEngine.scale = scale
                view.structuralAnimation = 0.2
                view.media = { _, _ in FollowRow() }
                view.updateNow()
            }
            let followedScroll = try XCTUnwrap(followed.firstScroll())
            let layeredScroll = try XCTUnwrap(layered.firstScroll())
            let content = try XCTUnwrap((layeredScroll.renderObject as? ScrollLayer)?.content)

            func checkFrames(_ keys: [Int]) throws {
                XCTAssertGreaterThan(followedScroll.contentLead, 0)
                XCTAssertGreaterThan(layeredScroll.contentLead, 0)
                XCTAssertEqual(rows(followed).count, keys.count)
                XCTAssertEqual(rows(layered).count, keys.count)
                for key in keys {
                    let media = try XCTUnwrap(followed.element(id: "m\(key)"))
                    let peer = try XCTUnwrap(layered.element(id: "m\(key)"))
                    XCTAssertNil(media.renderObject)
                    let followedFrame = try XCTUnwrap(followed.renderer.contentFrame(media))
                    let layeredFrame = try XCTUnwrap(layered.renderer.layerFrame(peer, in: content))
                    XCTAssertEqual(followedFrame, layeredFrame, "row \(key) at scale \(scale)")
                }
            }

            try checkFrames([1, 2, 3])
            let inserted = [1, 4, 2, 3]
            for view in [followed, layered] {
                view.runtime.set("rows", .list(inserted.map { .int($0) }))
                view.updateNow()
                XCTAssertEqual(view.renderer.animation, 0.2)
            }
            try checkFrames(inserted)
        }
    }

    private func checkUncontainedMediaFrame(raised: Bool = false, shaded: Bool = false) throws -> LoomView {
        let scrollModifier = raised ? ".aboveNatives()" : ""
        let doc = try Document(data: LoomCompiler.compile(#"""
        state rows = [1, 2, 3]
        VStack(spacing: 0) {
            Spacer().frame(height: 43)
            VStack {
                ScrollView(anchor: .bottom) {
                    List(spacing: 0) {
                        for r in rows key r { Media("row:\(r)").frame(height: 23.25).fillWidth().id("m\(r)") }
                    }
                }.frame(width: 180, height: 120)\#(scrollModifier)
            }.offset(x: 13, y: 17).id("ancestor")
        }
        """#).encoded())
        let frame = CGRect(x: 0, y: 0, width: 300, height: 250)
        let layered = LoomView(document: doc, frame: frame)
        let followed = LoomView(document: doc, frame: frame)
        if raised {
            followed.mediaFollowsScroll = true
        } else {
            followed.renderer.followsMedia = true
        }
        for view in [layered, followed] {
            view.hostedViewsFollowScroll = false
            view.media = { _, _ in FollowRow() }
            view.updateNow()
            XCTAssertTrue(view.mediaContainers.isEmpty)
        }
        let media = try XCTUnwrap(followed.element(id: "m2"))
        let peer = try XCTUnwrap(layered.element(id: "m2"))
        let row = try XCTUnwrap(followed.nativeView(for: media))
        let expected = try XCTUnwrap(layered.renderer.layerFrameInRoot(peer))
        if shaded {
            for view in [layered, followed] {
                let owner = try XCTUnwrap(view.element(id: "ancestor")?.renderObject as? LoomLayer)
                _ = owner.beginShading()
            }
            XCTAssertEqual(layered.renderer.layerFrameInRoot(peer), expected)
        }
        XCTAssertNil(media.renderObject)
        XCTAssertNotNil(followed.renderer.contentFrame(media))
        XCTAssertNotEqual(followed.frameInRoot(media), expected)
        XCTAssertEqual(followed.renderer.contentFrameInRoot(media), expected)
        XCTAssertEqual(followed.rect(of: media), expected)
        XCTAssertEqual(row.convert(row.bounds, to: followed), expected)
        return followed
    }

    func testRectOfLayerlessMediaWithoutAContainerUsesItsContentFrame() throws {
        _ = try checkUncontainedMediaFrame()
    }

    func testRectOfLayerlessMediaWithoutAContainerUsesItsRaisedAnchor() throws {
        let view = try checkUncontainedMediaFrame(raised: true)
        let scroll = try XCTUnwrap(view.firstScroll())
        let anchor = try XCTUnwrap(view.renderer.raised[ObjectIdentifier(scroll)])
        let content = try XCTUnwrap((scroll.renderObject as? ScrollLayer)?.content)
        XCTAssertNotEqual(anchor.origin, .zero)
        XCTAssertTrue(LoomLayerOrder.reaches(content, anchor.layer))
    }

    func testRectOfLayerlessMediaWithoutAContainerUsesItsShaderSource() throws {
        let view = try checkUncontainedMediaFrame(shaded: true)
        let source = try XCTUnwrap((view.element(id: "ancestor")?.renderObject as? LoomLayer)?.shader?.source)
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        XCTAssertTrue(LoomLayerOrder.reaches(content, source))
        XCTAssertFalse(LoomLayerOrder.reaches(content, view.renderer.root))
    }

    func testFollowedMediaLiveInTheScrollContainerAtContentCoordinates() throws {
        for native in [false, true] {
            let view = try makeView(follow: false, native: native)
            let layeredCount = view.renderer.liveLayers
            let layered = rows(view)
            let layeredFrames = layered.map { view.rect(of: $0.0) }
            XCTAssertFalse(layered.isEmpty)
            XCTAssertTrue(layered.allSatisfy { $0.0.renderObject is LoomLayer })

            view.mediaFollowsScroll = true
            CATransaction.flush()

            let hosted = rows(view)
            XCTAssertEqual(hosted.count, layered.count)
            XCTAssertEqual(view.renderer.liveLayers, layeredCount - hosted.count)
            for ((e, v), before) in zip(hosted, layeredFrames) {
                XCTAssertNil(e.renderObject)
                XCTAssertEqual(view.renderer.contentFrame(e), v.frame)
                XCTAssertNil(view.renderer.layerFrameInRoot(e))
                XCTAssertTrue(v.superview is LoomMediaScrollContainer.Document)
                XCTAssertEqual(v.convert(v.bounds, to: view), view.rect(of: e))
                XCTAssertEqual(view.rect(of: e), before)
            }

            let sibling = NSView()
            view.addSubview(sibling)
            view.mediaFollowsScroll = false
            CATransaction.flush()

            XCTAssertEqual(view.renderer.liveLayers, layeredCount)
            for (e, v) in rows(view) {
                XCTAssertNotNil(e.renderObject)
                XCTAssertNil(view.renderer.contentFrame(e))
                if !native {
                    XCTAssertTrue(v.superview === view)
                    let rowIndex = try XCTUnwrap(view.subviews.firstIndex { $0 === v })
                    let siblingIndex = try XCTUnwrap(view.subviews.firstIndex { $0 === sibling })
                    XCTAssertGreaterThan(rowIndex, siblingIndex)
                }
                XCTAssertEqual(v.convert(v.bounds, to: view), view.rect(of: e))
            }
        }
    }

    func testScrollingMovesTheContainerNotTheRows() throws {
        for native in [false, true] {
            let view = try makeView(follow: true, native: native)
            let scroll = try XCTUnwrap(view.firstScroll())
            let before = Dictionary(uniqueKeysWithValues: rows(view).map { (ObjectIdentifier($0.1), $0.1.frame) })
            view.scroll(scroll, by: -120)
            CATransaction.flush()
            var kept = 0
            for (e, v) in rows(view) {
                if let frame = before[ObjectIdentifier(v)] {
                    XCTAssertEqual(v.frame, frame)
                    kept += 1
                }
                XCTAssertEqual(v.convert(v.bounds, to: view), view.rect(of: e))
            }
            XCTAssertGreaterThan(kept, 0)
        }
    }

    func testPureScrollSkipsUpdatesForFollowedMedia() throws {
        for native in [false, true] {
            let view = try makeView(follow: true, native: native)
            let scroll = try XCTUnwrap(view.firstScroll())
            view.scroll(scroll, by: -25)
            CATransaction.flush()

            let hosted = rows(view)
            let controls = try hosted.map { e, _ in try XCTUnwrap(view.nativeControl(for: e) as? FollowRow) }
            XCTAssertFalse(controls.isEmpty)
            XCTAssertTrue(hosted.allSatisfy { $0.0.renderObject == nil })
            XCTAssertEqual(view.followFast.count, controls.count)
            let counts = controls.map(\.updateCount)
            let start = scroll.scrollOffset.y

            view.scroll(scroll, by: -1)
            CATransaction.flush()

            XCTAssertEqual(scroll.scrollOffset.y, start - 1)
            XCTAssertEqual(rows(view).count, hosted.count)
            XCTAssertEqual(controls.map(\.updateCount), counts)
            for (e, row) in hosted {
                XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: e))
            }
        }
    }

    func testEmptyScrollSyncConsumesDiscardedWalksBeforeFullSync() throws {
        let view = try makeView(follow: true, native: false, hosted: true)
        let scroll = try XCTUnwrap(view.firstScroll())
        let hostedLayers = try XCTUnwrap(view.hostedLayers)
        XCTAssertTrue(view.renderer.controls.isEmpty)
        XCTAssertTrue(view.mediaContainers.isEmpty)

        for _ in 0..<3 {
            view.renderer.hostedLayers = nil
            view.renderer.detach(view.runtime.root)
            view.renderer.render(view.runtime.root, removed: [], animation: 0)
            XCTAssertFalse(view.renderer.walkedControls.isEmpty)
            view.renderer.hostedLayers = hostedLayers
            view.renderer.detach(view.runtime.root)

            let offset = scroll.scrollOffset.y
            view.scroll(scroll, by: -150)
            XCTAssertEqual(scroll.scrollOffset.y, offset - 150)
            XCTAssertTrue(view.renderer.controls.isEmpty)
            XCTAssertTrue(view.renderer.walkedControls.isEmpty)
        }

        view.hostedLayers = nil
        CATransaction.flush()

        let hosted = rows(view)
        XCTAssertFalse(hosted.isEmpty)
        XCTAssertTrue(view.renderer.walkedControls.isEmpty)
        let container = try XCTUnwrap(view.mediaContainers[ObjectIdentifier(scroll)])
        for (element, row) in hosted {
            let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
            XCTAssertEqual(control.updateCount, 1)
            XCTAssertTrue(row.superview === container.document)
            XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
        }
    }

    func testLiveResizeUpdatesFollowedNativesAfterScrollOnlySyncs() throws {
        let view = try makeView(follow: true, native: false)
        view.renderer.scale = 1
        view.layoutEngine.scale = 1
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: -25)
        let hosted = rows(view)
        let controls = try hosted.map { try XCTUnwrap(view.nativeControl(for: $0.0) as? FollowRow) }
        XCTAssertFalse(controls.isEmpty)
        XCTAssertEqual(view.followFast.count, controls.count)
        let counts = controls.map(\.updateCount)
        let stamps = view.nativeStamps

        for _ in 0..<3 { view.scroll(scroll, by: -1) }
        XCTAssertEqual(controls.map(\.updateCount), counts)
        XCTAssertEqual(view.nativeStamps, stamps)

        view.viewWillStartLiveResize()
        defer { view.viewDidEndLiveResize() }
        view.setFrameSize(NSSize(width: 330.25, height: 400))
        CATransaction.flush()

        XCTAssertEqual(controls.map(\.updateCount), counts.map { $0 + 1 })
        for (element, row) in hosted {
            XCTAssertNil(element.renderObject)
            XCTAssertTrue(view.nativeView(for: element) === row)
            XCTAssertEqual(row.frame.width, 330)
            XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
            let layerlessFrame = try XCTUnwrap(view.renderer.contentFrame(element))
            XCTAssertNotEqual(layerlessFrame.size, element.frame.size)
            XCTAssertEqual(view.nativeStamps[ObjectIdentifier(element)]?.size, layerlessFrame.size)
        }

        view.setFrameSize(NSSize(width: 330.125, height: 401))
        XCTAssertEqual(controls.map(\.updateCount), counts.map { $0 + 1 })

        view.scroll(scroll, by: -1)
        XCTAssertEqual(controls.map(\.updateCount), counts.map { $0 + 2 })
    }

    func testScrollAttachesNewRowsToTheFollowedDocument() throws {
        let view = try makeView(follow: true, native: false)
        let scroll = try XCTUnwrap(view.firstScroll())
        let scrollId = ObjectIdentifier(scroll)
        let container = try XCTUnwrap(view.mediaContainers[scrollId])
        let before = Set(rows(view).map { $0.0.style.image })

        view.scroll(scroll, by: -600)
        CATransaction.flush()

        let entered = rows(view).filter { !before.contains($0.0.style.image) }
        XCTAssertFalse(entered.isEmpty)
        for (e, row) in entered {
            let control = try XCTUnwrap(view.nativeControl(for: e) as? FollowRow)
            XCTAssertEqual(control.updateCount, 1)
            XCTAssertNil(e.renderObject)
            XCTAssertEqual(view.renderer.contentFrame(e), row.frame)
            XCTAssertTrue(row.superview === container.document)
            XCTAssertEqual(view.followFast[ObjectIdentifier(e)], scrollId)
            XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: e))
        }
    }

    func testLayerlessContentFrameAskedInAnotherLayerIsConverted() throws {
        let view = try makeView(follow: true, native: false)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        XCTAssertNil(element.renderObject)
        let root = view.renderer.root
        let converted = try XCTUnwrap(view.renderer.contentFrame(element, convertedTo: root))
        XCTAssertEqual(view.renderer.contentFrame(element, in: root), converted)
        XCTAssertEqual(view.renderer.contentFrame(element), row.frame)
    }

    func testHeightChangeUpdatesAnEligibleNative() throws {
        let view = try makeView(follow: true, native: false)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
        XCTAssertNotNil(view.followFast[ObjectIdentifier(element)])
        XCTAssertEqual(row.frame.height, 50)
        let count = control.updateCount

        view.runtime.set("rowHeight", .int(60))
        view.updateNow()
        CATransaction.flush()

        XCTAssertTrue(view.nativeView(for: element) === row)
        XCTAssertGreaterThan(control.updateCount, count)
        XCTAssertEqual(row.frame.height, 60)
        XCTAssertNil(element.renderObject)
        XCTAssertEqual(view.renderer.contentFrame(element), row.frame)
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
    }

    func testScrollSettleMovesAnEligibleNative() throws {
        try checkHintedRowSettle(duringIdlePrefetch: false)
    }

    func testIdlePrefetchSettleMovesAnEligibleNative() throws {
        try checkHintedRowSettle(duringIdlePrefetch: true)
    }

    private func checkHintedRowSettle(duringIdlePrefetch: Bool) throws {
        let tallRow = 29
        let view = try makeView(follow: true, native: false, tallRow: tallRow)
        let scroll = try XCTUnwrap(view.firstScroll())
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
        XCTAssertEqual(view.followFast[ObjectIdentifier(element)], ObjectIdentifier(scroll))
        XCTAssertNil(list.lazyRows?[tallRow - 1])
        XCTAssertEqual(list.rowHeights[tallRow - 1], 50)
        let before = row.frame
        let updates = control.updateCount
        let idleRenders = view.metrics.idleRenders

        view.scroll(scroll, by: duringIdlePrefetch ? -1 : -100)
        if duringIdlePrefetch {
            XCTAssertNil(list.lazyRows?[tallRow - 1])
            XCTAssertEqual(row.frame, before)
            XCTAssertEqual(control.updateCount, updates)
            runUntilIdleRender(view)
            XCTAssertGreaterThan(view.metrics.idleRenders, idleRenders)
        } else {
            XCTAssertEqual(view.metrics.idleRenders, idleRenders)
        }
        CATransaction.flush()

        XCTAssertNotNil(list.lazyRows?[tallRow - 1])
        XCTAssertEqual(list.rowHeights[tallRow - 1], 100)
        XCTAssertTrue(view.nativeView(for: element) === row)
        XCTAssertEqual(row.frame, before.offsetBy(dx: 0, dy: 50))
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
        XCTAssertGreaterThan(control.updateCount, updates)
    }

    func testIdlePrefetchSettleMovesMediaInsideALayeredRow() throws {
        let tallRow = 29
        let view = try makeView(follow: true, native: false, wrapped: true, tallRow: tallRow)
        let scroll = try XCTUnwrap(view.firstScroll())
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let wrapper = try XCTUnwrap(element.layoutParent)
        XCTAssertNotNil(wrapper.renderObject as? CALayer)
        XCTAssertNil(view.followFast[ObjectIdentifier(element)])
        XCTAssertNil(list.lazyRows?[tallRow - 1])
        let before = row.frame
        let idleRenders = view.metrics.idleRenders

        view.scroll(scroll, by: -1)
        XCTAssertNil(list.lazyRows?[tallRow - 1])
        XCTAssertEqual(row.frame, before)
        runUntilIdleRender(view)
        XCTAssertGreaterThan(view.metrics.idleRenders, idleRenders)
        CATransaction.flush()

        XCTAssertNotNil(list.lazyRows?[tallRow - 1])
        XCTAssertEqual(list.rowHeights[tallRow - 1], 100)
        XCTAssertTrue(view.nativeView(for: element) === row)
        XCTAssertNil(view.followFast[ObjectIdentifier(element)])
        XCTAssertEqual(row.frame, before.offsetBy(dx: 0, dy: 50))
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
    }

    func testIdlePrefetchSkipsUnchangedFollowedMedia() throws {
        let view = try makeView(follow: true, native: false)
        let scroll = try XCTUnwrap(view.firstScroll())
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
        XCTAssertNotNil(view.followFast[ObjectIdentifier(element)])
        view.scroll(scroll, by: -1)
        let updates = control.updateCount
        let idleRenders = view.metrics.idleRenders

        runUntilIdleRender(view)
        CATransaction.flush()

        XCTAssertGreaterThan(view.metrics.idleRenders, idleRenders)
        XCTAssertEqual(control.updateCount, updates)
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
    }

    private func runUntilIdleRender(_ view: LoomView) {
        let idleRenders = view.metrics.idleRenders
        let deadline = Date().addingTimeInterval(1)
        while view.metrics.idleRenders == idleRenders, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.001))
        }
    }

    func testPressOnLayerBackedMediaKeepsItOnTheFullPath() throws {
        let view = try makeView(follow: true, native: false, rowModifier: ".pressScale(0.95)")
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: -25)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
        let layer = try XCTUnwrap(element.renderObject as? LoomLayer)
        let id = ObjectIdentifier(element)
        XCTAssertNotNil(view.followFast[id])
        let before = row.frame
        let updates = control.updateCount

        LoomGlassTouch.apply(layer, LoomGlassTouch.transform(size: layer.bounds.size, tracking: true, stretch: .zero), spring: nil)
        view.scroll(scroll, by: -1)
        CATransaction.flush()

        XCTAssertNil(view.followFast[id])
        XCTAssertEqual(control.updateCount, updates + 1)
        XCTAssertNotEqual(row.frame, before)
        let actual = row.convert(row.bounds, to: view)
        let expected = view.rect(of: element)
        XCTAssertEqual(actual.minX, expected.minX, accuracy: 0.001)
        XCTAssertEqual(actual.minY, expected.minY, accuracy: 0.001)
        XCTAssertEqual(actual.width, expected.width, accuracy: 0.001)
        XCTAssertEqual(actual.height, expected.height, accuracy: 0.001)

        LoomGlassTouch.apply(layer, CATransform3DIdentity, spring: nil)
        view.scroll(scroll, by: -1)
        XCTAssertNil(view.followFast[id])
        XCTAssertEqual(control.updateCount, updates + 2)
    }

    func testHostedLayerFilterKeepsFollowedRowsLayerlessAndHostsOnlyAcceptedMedia() throws {
        let view = try loomView("""
        state rows = []
        ZStack(alignment: .topLeading) {
            ScrollView(anchor: .bottom) {
                List(spacing: 0) {
                    for r in rows key r { Media("row:\\(r)").frame(height: 50).fillWidth().id("m\\(r)") }
                }
            }
            Media("player:40").frame(width: 40, height: 40).id("p40")
        }
        """, width: 300, height: 400, encoded: true)
        view.mediaFollowsScroll = true
        view.media = { _, _ in FollowRow() }
        var made: [String: HostedFollowRow] = [:]
        var offered: [String] = []
        view.hostedLayerFilter = { $0.style.image.hasPrefix("player:") }
        view.hostedLayers = { element in
            offered.append(element.style.image)
            let layer = HostedFollowRow()
            made[element.style.image] = layer
            return layer
        }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        view.runtime.set("rows", .list((1...40).map { .int($0) }))
        view.updateNow()
        CATransaction.flush()

        XCTAssertTrue(offered.allSatisfy { $0.hasPrefix("player:") })
        let row = try XCTUnwrap(view.element(id: "m39"))
        XCTAssertNil(row.renderObject)
        XCTAssertNotNil(view.followFast[ObjectIdentifier(row)])
        XCTAssertNotNil(view.nativeView(for: row))
        let player = try XCTUnwrap(view.element(id: "p40"))
        let layer = try XCTUnwrap(player.renderObject as? LoomLayer)
        XCTAssertTrue(layer.hosted === made["player:40"])
        XCTAssertNil(view.nativeView(for: player))

        view.hostedLayerFilter = { _ in false }
        let unfiltered = try XCTUnwrap(view.element(id: "p40"))
        XCTAssertNil((unfiltered.renderObject as? LoomLayer)?.hosted)
        XCTAssertNotNil(view.nativeView(for: unfiltered))

        view.hostedLayerFilter = nil
        let row39 = try XCTUnwrap(view.element(id: "m39"))
        XCTAssertNotNil(row39.renderObject)
        XCTAssertNil(view.followFast[ObjectIdentifier(row39)])
        XCTAssertTrue(offered.contains("row:39"))
    }

    func testBecomingHostedClearsFollowedMediaEligibility() throws {
        let view = try makeView(follow: true, native: false)
        let (element, _) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let id = ObjectIdentifier(element)
        XCTAssertNotNil(view.followFast[id])
        XCTAssertNil(element.renderObject)
        let hosted = HostedFollowRow()
        view.hostedLayers = { $0.style.image == "row:40" ? hosted : nil }

        let layer = try XCTUnwrap(element.renderObject as? LoomLayer)
        XCTAssertTrue(layer.hosted === hosted)
        XCTAssertNil(view.renderer.contentFrame(element))
        XCTAssertNil(view.followFast[id])
        XCTAssertNil(view.nativeView(for: element))

        view.hostedLayers = nil

        XCTAssertNil(element.renderObject)
        XCTAssertNotNil(view.renderer.contentFrame(element))
        XCTAssertNotNil(view.followFast[id])
        XCTAssertNotNil(view.nativeView(for: element))
    }

    func testLayerBackedWrapperKeepsMediaOnTheFullPath() throws {
        let view = try makeView(follow: true, native: false, wrapped: true)
        let scroll = try XCTUnwrap(view.firstScroll())
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let wrapper = try XCTUnwrap(element.layoutParent)
        let control = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
        XCTAssertNotNil(wrapper.renderObject as? CALayer)
        XCTAssertNotNil(element.renderObject as? CALayer)
        XCTAssertTrue(view.followFast.isEmpty)
        let count = control.updateCount
        let before = row.convert(row.bounds, to: view)

        view.scroll(scroll, by: -1)
        CATransaction.flush()

        XCTAssertTrue(view.followFast.isEmpty)
        XCTAssertGreaterThan(control.updateCount, count)
        XCTAssertEqual(row.convert(row.bounds, to: view), before.offsetBy(dx: 0, dy: 1))
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
    }

    func testLeavingTheRenderedRangeRemovesEligibility() throws {
        let view = try makeView(follow: true, native: false)
        let scroll = try XCTUnwrap(view.firstScroll())
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let id = ObjectIdentifier(element)
        XCTAssertNotNil(view.followFast[id])

        view.scroll(scroll, by: -scroll.scrollOffset.y)
        CATransaction.flush()

        XCTAssertNil(view.nativeView(for: element))
        XCTAssertNil(view.followFast[id])
        XCTAssertNil(view.renderer.contentFrame(element))
        XCTAssertNil(view.renderer.controls[id])
        XCTAssertNil(row.superview)
    }

    func testRetiredFollowedNativeClearsBothMaps() throws {
        let view = try makeView(follow: true, native: false)
        view.retainsFollowedMedia = true
        let scroll = try XCTUnwrap(view.firstScroll())
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let id = ObjectIdentifier(element)
        XCTAssertNotNil(view.followFast[id])
        XCTAssertNotNil(view.nativeStamps[id])

        view.scroll(scroll, by: -scroll.scrollOffset.y)
        CATransaction.flush()

        XCTAssertNil(view.nativeView(for: element))
        XCTAssertNil(view.followFast[id])
        XCTAssertNil(view.nativeStamps[id])
        XCTAssertTrue(row.isHidden)
        XCTAssertTrue(row.superview is LoomMediaScrollContainer.Document)
    }

    func testRetiredFollowedNativeIsDetachedWhenTheHostDoesNotPoolIt() throws {
        weak var retired: NSView?
        weak var retiredControl: FollowRow?
        let (view, scroll, container, id): (LoomView, Element, LoomMediaScrollContainer, ObjectIdentifier) = try autoreleasepool {
            let view = try makeView(follow: true, native: false)
            view.retainsFollowedMedia = true
            view.retainsFollowedMediaControl = { _ in false }
            let scroll = try XCTUnwrap(view.firstScroll())
            let container = try XCTUnwrap(view.mediaContainers[ObjectIdentifier(scroll)])
            let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
            retired = row
            retiredControl = try XCTUnwrap(view.nativeControl(for: element) as? FollowRow)
            view.scroll(scroll, by: -scroll.scrollOffset.y)
            CATransaction.flush()
            XCTAssertNil(row.superview)
            return (view, scroll, container, ObjectIdentifier(element))
        }
        let deadline = Date().addingTimeInterval(5)
        while (retiredControl != nil || retired != nil) && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(retiredControl, "LoomView still holds the retired control")
        XCTAssertNil(retired, "the retired control's view outlived its control")
        XCTAssertNil(view.followFast[id])
        XCTAssertNil(view.nativeStamps[id])

        func lastRowIsHosted() -> Bool {
            rows(view).contains { $0.0.style.image == "row:40" }
        }
        view.scroll(scroll, by: scroll.maxScrollOffset - scroll.scrollOffset.y)
        CATransaction.flush()
        XCTAssertTrue(lastRowIsHosted())
        let settled = container.document.subviews.count
        for _ in 0 ..< 5 {
            view.scroll(scroll, by: -scroll.scrollOffset.y)
            CATransaction.flush()
            XCTAssertFalse(lastRowIsHosted())
            view.scroll(scroll, by: scroll.maxScrollOffset - scroll.scrollOffset.y)
            CATransaction.flush()
            XCTAssertTrue(lastRowIsHosted())
            XCTAssertEqual(container.document.subviews.count, settled)
        }
        XCTAssertFalse(container.document.subviews.contains { $0.isHidden && $0 !== container.document.raised && $0 !== container.document.overlay })
    }

    func testLayerDependentRowsKeepTheirLayers() throws {
        let reveal = ##".reveal(leading: [["id": "read", "title": "Read", "color": "#8e8e93"]]) { emit("reveal", action) }"##
        for modifier in [#".matchedGeometry("row:\(r)")"#, ".pressScale(0.95)", reveal, #".mask("row")"#, ".cornerRadius(10)"] {
            let view = try makeView(follow: true, native: false, rowModifier: modifier)
            let media = rows(view)
            XCTAssertFalse(media.isEmpty, modifier)
            for (e, _) in media {
                XCTAssertNotNil(e.renderObject as? LoomLayer, modifier)
                XCTAssertNil(view.renderer.contentFrame(e), modifier)
            }
        }
    }

    func testReorderableAndPinnedListsKeepMediaLayers() throws {
        let reorderable = try makeView(follow: true, native: false, loopModifier: #".onMove { emit("move", from, to) }"#)
        let sticky = try makeView(follow: true, native: false, rowModifier: ".sticky(r == 32)")
        XCTAssertNotNil(reorderable.runtime.lazyForEaches.first?.style.onMove)
        let pinned = try XCTUnwrap(sticky.runtime.lazyForEaches.first?.pinnedRow?.row.children.first)
        XCTAssertEqual(pinned.style.image, "row:32")

        for view in [reorderable, sticky] {
            let media = rows(view)
            XCTAssertFalse(media.isEmpty)
            for (e, _) in media {
                XCTAssertNotNil(e.renderObject as? LoomLayer)
                XCTAssertNil(view.renderer.contentFrame(e))
            }
        }
    }

    func testHidingLayerlessMediaDetachesTheNative() throws {
        let view = try makeView(follow: true, native: false, rowModifier: ".hidden(r == 40 && hideRow)", states: "state hideRow = false")
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        XCTAssertNil(element.renderObject)
        XCTAssertNotNil(view.renderer.contentFrame(element))

        view.runtime.set("hideRow", .bool(true))
        view.updateNow()

        XCTAssertTrue(element.style.hidden)
        XCTAssertFalse(element.rendered)
        XCTAssertNil(view.renderer.contentFrame(element))
        XCTAssertNil(view.nativeView(for: element))
        XCTAssertNil(row.superview)
    }

    func testAnimatedRetirementClearsLayerlessMediaEntries() throws {
        let view = try makeView(follow: true, native: false)
        view.structuralAnimation = 0.2
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let id = ObjectIdentifier(element)
        XCTAssertNil(element.renderObject)
        XCTAssertNotNil(view.renderer.contentFrame(element))

        view.runtime.set("rows", .list((1...39).map { .int($0) }))
        view.updateNow()

        XCTAssertEqual(view.renderer.animation, 0.2)
        XCTAssertFalse(element.rendered)
        XCTAssertNil(view.renderer.controls[id])
        XCTAssertNil(view.renderer.contentFrame(element))
        XCTAssertNil(view.followFast[id])
        XCTAssertNil(view.nativeView(for: element))
        XCTAssertNil(row.superview)
    }

    func testPressScaleChangesFlipLayerEligibilityInPlace() throws {
        let view = try makeView(follow: true, native: false, rowModifier: ".pressScale(r == 40 && scaled ? 0.95 : 1)", states: "state scaled = false")
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        XCTAssertNil(element.renderObject)
        XCTAssertNotNil(view.renderer.contentFrame(element))

        view.runtime.set("scaled", .bool(true))
        view.updateNow()

        let layer = try XCTUnwrap(element.renderObject as? LoomLayer)
        XCTAssertNil(view.renderer.contentFrame(element))
        XCTAssertTrue(view.nativeView(for: element) === row)
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))

        view.runtime.set("scaled", .bool(false))
        view.updateNow()

        XCTAssertNil(element.renderObject)
        XCTAssertNil(layer.superlayer)
        XCTAssertTrue(view.nativeView(for: element) === row)
        XCTAssertEqual(view.renderer.contentFrame(element), row.frame)
        XCTAssertEqual(row.convert(row.bounds, to: view), view.rect(of: element))
        XCTAssertFalse(element.touched)
        XCTAssertTrue(element.dirty.isEmpty)
    }

    func testLayerlessMediaInteractionLeavesTheNativeVisible() throws {
        let view = try makeView(follow: true, native: false)
        let (element, row) = try XCTUnwrap(rows(view).first { $0.0.style.image == "row:40" })
        let proxy = try XCTUnwrap(view.interactionView(id: "m40"))
        XCTAssertNil(element.renderObject)
        XCTAssertEqual(proxy.frame, view.rect(of: element))

        view.setInteractionHidden(true, id: "m40")
        XCTAssertFalse(row.isHidden)
        view.setInteractionHidden(false, id: "m40")

        let held = try XCTUnwrap(view.interactionView(id: "m40"))
        held.isHidden = true
        XCTAssertTrue(view.interactionHidden.contains("m40"))
        XCTAssertFalse(row.isHidden)
        held.isHidden = false
        XCTAssertFalse(view.interactionHidden.contains("m40"))
        XCTAssertTrue(view.nativeView(for: element) === row)
    }

    func testAccessibilityChildrenContainEachLayerlessNativeOnce() throws {
        let view = try makeView(follow: true, native: false)
        let media = rows(view)
        let children = view.accessibilityChildrenThroughScrollAreas()
        XCTAssertFalse(media.isEmpty)
        for (e, row) in media {
            XCTAssertNil(e.renderObject)
            XCTAssertEqual(children.filter { $0 as AnyObject === row }.count, 1)
        }
    }

    func testMountedMediaDocumentReusesTheExistingNativeScrollSpace() throws {
        let followed = try makeView(follow: true, native: true)
        let followScroll = try XCTUnwrap(followed.firstScroll())
        let row = try XCTUnwrap(rows(followed).first?.1)
        let container = try XCTUnwrap(row.superview)
        let count = container.subviews.count
        let document = try XCTUnwrap(followed.mountedMediaDocument(for: followScroll))
        XCTAssertTrue(document === container)
        XCTAssertTrue(document.isFlipped)
        XCTAssertFalse(document.isAccessibilityElement())
        XCTAssertEqual(document.subviews.count, count)
        let before = document.convert(NSPoint(x: 10, y: 10), to: followed)
        followed.scroll(followScroll, by: -600)
        XCTAssertTrue(followed.mountedMediaDocument(for: followScroll) === document)
        XCTAssertNotEqual(document.convert(NSPoint(x: 10, y: 10), to: followed).y, before.y)

        let unfollowed = try makeView(follow: false, native: false)
        let flatScroll = try XCTUnwrap(unfollowed.firstScroll())
        let subviewCount = unfollowed.subviews.count
        XCTAssertNil(unfollowed.mountedMediaDocument(for: flatScroll))
        XCTAssertEqual(unfollowed.subviews.count, subviewCount)
    }

    func testScrollOverlayStaysAboveFollowedMediaAndMovesWithTheContent() throws {
        for native in [false, true] {
            let view = try makeView(follow: true, native: native)
            let overlay = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 2000))
            view.mediaScrollOverlay = overlay
            let document = try XCTUnwrap(overlay.superview as? LoomMediaScrollContainer.Document)
            XCTAssertTrue(document.subviews.last === overlay)
            let before = overlay.convert(NSPoint(x: 10, y: 10), to: view)
            let scroll = try XCTUnwrap(view.firstScroll())
            view.scroll(scroll, by: -600)
            CATransaction.flush()
            XCTAssertTrue(document.subviews.last === overlay)
            XCTAssertTrue(rows(view).allSatisfy { $0.1.superview === document })
            let after = overlay.convert(NSPoint(x: 10, y: 10), to: view)
            XCTAssertEqual(after.x, before.x)
            XCTAssertNotEqual(after.y, before.y)
            view.mediaScrollOverlay = nil
            XCTAssertNil(overlay.superview)
        }
    }

    func testRenderMarginsCanWidenAfterStartingNarrow() throws {
        let narrowFirst = try makeView(follow: true, native: false)
        narrowFirst.renderMargins = (0, 0)
        narrowFirst.renderMargins = (0, 240)
        let direct = try makeView(follow: true, native: false)
        direct.renderMargins = (0, 240)
        XCTAssertEqual(narrowFirst.renderMargins.keep, 240)
        XCTAssertEqual(narrowFirst.renderer.prefetchSlack, direct.renderer.prefetchSlack)
        XCTAssertEqual(direct.renderer.prefetchSlack, Renderer.defaultPrefetchSlack)
    }

    func testWithoutTheOptionMediaStayDirectSubviews() throws {
        let view = try makeView(follow: false, native: false)
        for (e, v) in rows(view) {
            XCTAssertTrue(v.superview === view)
            XCTAssertEqual(v.frame, view.rect(of: e))
        }
    }
}

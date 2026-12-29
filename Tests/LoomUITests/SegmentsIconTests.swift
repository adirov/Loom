import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class IconSource: LoomImageSource {
    var loads: [FakeImageSource.Load] = []
    var cancelled: [String] = []
    var live = 0

    func handles(_ name: String) -> Bool { name.hasPrefix("icon:") }

    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        loads.append(.init(name: name, size: size, scale: scale, update: update))
        live += 1
        return LoomImageRequest { [weak self] in
            self?.cancelled.append(name)
            self?.live -= 1
        }
    }

    static func image() -> CGImage {
        let ctx = CGContext(data: nil, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)!
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: 4, height: 4))
        return ctx.makeImage()!
    }
}

final class SegmentsIconTests: XCTestCase {
    private func view(_ source: String, images: LoomImageSource? = nil, width: CGFloat = 600, rtl: Bool = false) throws -> LoomView {
        let doc = try LoomCompiler.compile(source)
        let frame = NSRect(x: 0, y: 0, width: width, height: 200)
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame,
                            images: images, trust: .app, rendersInitially: false)
        view.prefersSharedTextRasters = true
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        let window = makeWindow(view)
        addTeardownBlock { window.contentView = nil }
        update(view)
        let page = try XCTUnwrap(view.rustPage)
        XCTAssertTrue(page.isLive)
        page.reducesMotion = true
        page.flushPendingSync()
        return view
    }

    private func update(_ view: LoomView) {
        view.updateNow()
        view.rustPage?.flushPendingSync()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
    }

    private struct Parts {
        let slots: [CGRect]
        let titles: [(frame: CGRect, image: CGImage)]
        let icons: [(frame: CGRect, layer: ImageLayer)]

        var names: [String] { icons.compactMap { $0.layer.sourceKey?.name } }
    }

    private func parts(_ view: LoomView, count: Int) throws -> Parts {
        view.rustPage?.flushPendingSync()
        let root = try XCTUnwrap(view.rustPage?.shownContent)
        let slots = view.segmentFrames(id: "s")
        XCTAssertEqual(slots.count, count)
        let frame = view.rect(of: try XCTUnwrap(view.element(id: "s")))
        var titles: [(frame: CGRect, image: CGImage)] = []
        var icons: [(frame: CGRect, layer: ImageLayer)] = []
        func visit(_ layer: CALayer) {
            guard !layer.isHidden, layer.opacity > 0 else { return }
            let r = root.convert(layer.bounds, from: layer).offsetBy(dx: -frame.minX, dy: -frame.minY)
            if let icon = layer as? ImageLayer {
                icons.append((r, icon))
                return
            }
            if let contents = layer.contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID,
               slots.contains(where: { $0.contains(CGPoint(x: r.midX, y: r.midY)) && r.height < $0.height && r.width < $0.width }) {
                titles.append((r, contents as! CGImage))
            }
            layer.sublayers?.forEach(visit)
        }
        visit(root)
        XCTAssertEqual(titles.count, count)
        return try XCTUnwrap(slots.count == count && titles.count == count ? Parts(slots: slots, titles: titles, icons: icons) : nil)
    }

    func testTitlesOnlySegmentsKeepTheirPicturesAndWidths() throws {
        let images = IconSource()
        let v = try view("""
        VStack(alignment: .leading) { Segments(titles: ["All", "Missed", "Channels"], selected: 0).id("s") }
        """, images: images)
        let content = try parts(v, count: 3)
        XCTAssertTrue(content.titles.allSatisfy { $0.image.width > 0 && $0.image.height > 0 })
        XCTAssertTrue(content.icons.isEmpty)
        XCTAssertTrue(images.loads.isEmpty)
        let plain = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "All"], ["id": "b", "title": "Missed"], ["id": "c", "title": "Channels"]], selected: 0).id("s") }
        """, images: images)
        XCTAssertEqual(try parts(plain, count: 3).slots, content.slots)
        XCTAssertTrue(images.loads.isEmpty)
    }

    func testAnIconIsEighteenPointsAfterTheTitleAndWidensItsSlot() throws {
        let images = IconSource()
        let plain = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "My gifts"], ["id": "b", "title": "Plush Pepe"]], selected: 0).id("s") }
        """, images: images)
        let withIcon = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "My gifts"], ["id": "b", "title": "Plush Pepe", "icon": "icon:b"]], selected: 0).id("s") }
        """, images: images)
        let a = try parts(plain, count: 2), b = try parts(withIcon, count: 2)
        XCTAssertEqual(b.names, ["icon:b"])
        XCTAssertEqual(b.slots[0].width, a.slots[0].width)
        XCTAssertEqual(b.slots[1].width, a.slots[1].width + LoomSegmentsGeometry.iconsExtent(1))
        XCTAssertEqual(LoomSegmentsGeometry.iconsExtent(1), 20)
        let icon = try XCTUnwrap(b.icons.first).frame, text = b.titles[1].frame
        XCTAssertEqual(icon.size, CGSize(width: 18, height: 18))
        XCTAssertEqual(icon.minX, text.maxX + 2)
        XCTAssertEqual(text.width, a.titles[1].frame.width)
        XCTAssertEqual(icon.maxX - text.minX, a.titles[1].frame.width + 20)
        XCTAssertEqual(icon.midY, b.slots[1].midY, accuracy: 0.5)
        XCTAssertEqual(text.midY, icon.midY, accuracy: 0.5)
        XCTAssertTrue(b.slots[1].contains(icon))
        XCTAssertEqual(images.loads.map(\.name), ["icon:b"])
        XCTAssertEqual(images.loads.first?.size, CGSize(width: 18, height: 18))
    }

    func testIconSegmentsAreAsWideAsTheirContentWithoutTheTitlesOnlyFloor() throws {
        let images = IconSource()
        let v = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "A", "icon": "icon:a"], ["id": "b", "title": "B"]], selected: 0).id("s") }
        """, images: images)
        let e = try XCTUnwrap(v.element(id: "s"))
        let layout = try parts(v, count: 2)
        let content = layout.titles.reduce(CGFloat(6)) { $0 + ceil($1.frame.width) + 32 } + LoomSegmentsGeometry.iconsExtent(1)
        XCTAssertEqual(layout.names, ["icon:a"])
        XCTAssertEqual(v.rect(of: e).width, content)
        XCTAssertLessThan(v.rect(of: e).width, 2 * 68 + 6)
    }

    func testTheIconImageArrivesAndFollowsTheRequest() throws {
        let images = IconSource()
        let v = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "b", "title": "Plush", "icon": "icon:b"]], selected: 0).id("s") }
        """, images: images)
        let icon = try XCTUnwrap(parts(v, count: 1).icons.first).layer
        XCTAssertNil(icon.contents)
        let request = try XCTUnwrap(images.loads.first)
        let image = IconSource.image()
        request.update(image, false)
        XCTAssertTrue(icon.contents as AnyObject? === image)
        let second = IconSource.image()
        request.update(second, false)
        XCTAssertTrue(icon.contents as AnyObject? === second)
    }

    func testChangingOrRemovingAnIconCancelsItsRequest() throws {
        let images = IconSource()
        let v = try view("""
        state icon = "icon:one"
        state show = true
        VStack(alignment: .leading) {
            if show { Segments(titles: [["id": "b", "title": "Plush", "icon": icon]], selected: 0).id("s") }
        }
        """, images: images)
        XCTAssertEqual(images.loads.map(\.name), ["icon:one"])
        v.runtime.set("icon", .string("icon:two"))
        update(v)
        XCTAssertEqual(images.loads.map(\.name), ["icon:one", "icon:two"])
        XCTAssertEqual(images.cancelled, ["icon:one"])
        v.runtime.set("icon", .string(""))
        update(v)
        XCTAssertTrue(try parts(v, count: 1).icons.isEmpty)
        XCTAssertEqual(images.live, 0)
        XCTAssertGreaterThan(try parts(v, count: 1).titles[0].image.width, 0)
        v.runtime.set("icon", .string("icon:three"))
        update(v)
        XCTAssertEqual(images.live, 1)
        v.runtime.set("show", .bool(false))
        update(v)
        XCTAssertEqual(images.live, 0)
    }

    func testOverlappingSegmentsIncludeTheIconInTheirFrames() throws {
        let plain = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "One"], ["id": "b", "title": "Two"]], selected: 0, overlapping: true).id("s") }
        """)
        let icons = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "One", "icon": "icon:a"], ["id": "b", "title": "Two"]], selected: 0, overlapping: true).id("s") }
        """, images: IconSource())
        let a = plain.segmentFrames(id: "s"), b = icons.segmentFrames(id: "s")
        XCTAssertEqual(a.count, 2)
        XCTAssertEqual(b.count, 2)
        guard a.count == 2, b.count == 2 else { return }
        XCTAssertEqual(b[0].width, a[0].width + LoomSegmentsGeometry.iconsExtent(1))
        XCTAssertEqual(b[1].width, a[1].width)
    }

    func testSeveralIconsSitOnePointApartAndWidenTheSlotByNineteenEach() throws {
        let images = IconSource()
        let plain = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "Posts"], ["id": "g", "title": "Gifts"]], selected: 0, fit: true).id("s") }
        """, images: images)
        let three = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "Posts"], ["id": "g", "title": "Gifts", "icons": ["icon:1", "icon:2", "icon:3"]]], selected: 0).id("s") }
        """, images: images)
        let a = try parts(plain, count: 2), b = try parts(three, count: 2)
        XCTAssertEqual(LoomSegmentsGeometry.iconsExtent(3), 58)
        XCTAssertEqual(b.slots[1].width, a.slots[1].width + 58)
        let end = b.titles[1].frame.maxX
        XCTAssertEqual(b.icons.map { $0.frame.minX }, [end + 2, end + 21, end + 40])
        XCTAssertEqual(b.names, ["icon:1", "icon:2", "icon:3"])
        XCTAssertEqual(images.loads.map(\.name), ["icon:1", "icon:2", "icon:3"])
    }

    func testAnIconKeepsItsRequestWhileItsNameStaysInTheList() throws {
        let images = IconSource()
        let v = try view("""
        state icons = ["icon:1", "icon:2"]
        VStack(alignment: .leading) { Segments(titles: [["id": "g", "title": "Gifts", "icons": icons]], selected: 0).id("s") }
        """, images: images)
        XCTAssertEqual(try parts(v, count: 1).names, ["icon:1", "icon:2"])
        let keptLayer = try XCTUnwrap(parts(v, count: 1).icons.last).layer
        let kept = try XCTUnwrap(images.loads.first { $0.name == "icon:2" })
        v.runtime.set("icons", .list([.string("icon:2"), .string("icon:3")]))
        update(v)
        let after = try parts(v, count: 1)
        XCTAssertEqual(after.names, ["icon:2", "icon:3"])
        let image = IconSource.image()
        XCTAssertTrue(after.icons.first?.layer === keptLayer)
        kept.update(image, false)
        XCTAssertTrue(try XCTUnwrap(after.icons.first).layer.contents as AnyObject? === image)
        XCTAssertEqual(images.loads.map(\.name), ["icon:1", "icon:2", "icon:3"])
        XCTAssertEqual(images.cancelled, ["icon:1"])
        XCTAssertEqual(images.live, 2)
    }

    func testAnIconThatJoinsAShownControlPopsInWhenItsImageArrives() throws {
        let images = IconSource()
        let v = try view("""
        state icons = []
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "Posts"], ["id": "g", "title": "Gifts", "icons": icons]], selected: 0).id("s") }
        """, images: images)
        let page = try XCTUnwrap(v.rustPage)
        var now = Date().timeIntervalSince1970
        page.clock = { now }
        page.reducesMotion = false
        page.flushPendingSync()
        v.runtime.set("icons", .list([.string("icon:1")]))
        update(v)
        now += 0.1
        page.sync(.motion)
        let arriving = try XCTUnwrap(parts(v, count: 2).icons.first)
        XCTAssertEqual(arriving.frame.width, 18 * 0.505, accuracy: 0.001)
        let image = IconSource.image()
        try XCTUnwrap(images.loads.last).update(image, false)
        XCTAssertTrue(arriving.layer.contents as AnyObject? === image)
        now += 0.1
        page.sync(.motion)
        XCTAssertEqual(try XCTUnwrap(parts(v, count: 2).icons.first).frame.width, 18, accuracy: 0.001)
    }

    func testRightToLeftPutsTheIconsBeforeTheTitle() throws {
        let images = IconSource()
        let v = try view("""
        VStack(alignment: .leading) { Segments(titles: [["id": "g", "title": "Gifts", "icons": ["icon:1", "icon:2"]]], selected: 0).id("s") }
        """, images: images, width: 400, rtl: true)
        let layout = try parts(v, count: 1)
        XCTAssertEqual(layout.names, ["icon:1", "icon:2"])
        let first = try XCTUnwrap(layout.icons.first).frame, second = try XCTUnwrap(layout.icons.last).frame
        let text = layout.titles[0].frame
        XCTAssertEqual(first.maxX, text.minX - 2)
        XCTAssertEqual(second.maxX, first.minX - 1)
        XCTAssertEqual(text.maxX - second.minX, text.width + LoomSegmentsGeometry.iconsExtent(2))
    }

    private func assertLikeNew(_ kept: Parts, _ fresh: LoomView, line: UInt = #line) throws {
        let other = try parts(fresh, count: 3)
        XCTAssertEqual(kept.slots, other.slots, line: line)
        XCTAssertEqual(kept.names, other.names, line: line)
        XCTAssertEqual(kept.icons.map { $0.frame }, other.icons.map { $0.frame }, line: line)
        for index in other.titles.indices {
            let a = kept.titles[index], b = other.titles[index]
            XCTAssertEqual(a.frame, b.frame, line: line)
            XCTAssertEqual(bytes(a.image), bytes(b.image), "label \(index)", line: line)
        }
    }

    func testATitleThatChangesLeavesTheOtherTitlesDrawn() throws {
        func source(_ count: Int, icon: String) -> String {
            """
            state count = \(count)
            state icon = "\(icon)"
            VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "All"], ["id": "u", "title": "Unread \\(count)"], ["id": "w", "title": "Work", "icon": icon]], selected: 0).id("s") }
            """
        }
        let v = try view(source(9, icon: ""), images: IconSource())
        v.runtime.set("count", .int(8))
        update(v)
        var before = try parts(v, count: 3)
        for count in [10, 11, 128] {
            v.runtime.set("count", .int(count))
            update(v)
            let after = try parts(v, count: 3)
            XCTAssertTrue(after.titles[0].image === before.titles[0].image)
            XCTAssertFalse(after.titles[1].image === before.titles[1].image)
            XCTAssertTrue(after.titles[2].image === before.titles[2].image)
            try assertLikeNew(after, view(source(count, icon: ""), images: IconSource()))
            before = after
        }
        for icon in ["icon:w", "", "icon:v"] {
            v.runtime.set("icon", .string(icon))
            update(v)
            let after = try parts(v, count: 3)
            XCTAssertTrue(after.titles[0].image === before.titles[0].image)
            try assertLikeNew(after, view(source(128, icon: icon), images: IconSource()))
        }
    }

    func testVoiceOverReadsTheTitlesOfRecordSegments() throws {
        let v = try view("""
        state tab = 1
        VStack(alignment: .leading) { Segments(titles: [["id": "a", "title": "My gifts"], ["id": "b", "title": "Plush Pepe", "icon": "icon:b"]], binding: $tab).id("s") }
        """)
        let e = try XCTUnwrap(v.element(id: "s"))
        XCTAssertEqual(try segmentSelection(v, "s").index, 1)
        XCTAssertEqual(v.accessibilityInfo(for: e, prefix: "").value, .text("Plush Pepe"))
        let actions = v.segmentActions(for: e)
        XCTAssertEqual(actions.map(\.name), ["My gifts", "Plush Pepe"])
        XCTAssertEqual(actions.first?.handler(), true)
        update(v)
        XCTAssertEqual(v.runtime.value(of: "tab"), .int(0))
        XCTAssertEqual(try segmentSelection(v, "s").index, 0)
        XCTAssertTrue(v.element(id: "s") === e)
        XCTAssertEqual(v.accessibilityInfo(for: e, prefix: "").value, .text("My gifts"))
    }
}

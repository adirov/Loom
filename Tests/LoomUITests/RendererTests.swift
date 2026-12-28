import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class RendererTests: XCTestCase {
    let source = """
    state count = 3000
    state selected = -1
    ScrollView {
        List {
            for i in range(count) {
                HStack(spacing: 10) {
                    ZStack { Circle().frame(width: 36, height: 36).fill(.accent); Text("U").color(.white) }
                    VStack(spacing: 2, alignment: .leading) { Text("Row \\(i)").font(.headline); Text(i % 2 == 0 ? "online" : "offline").color(.secondary) }
                    Spacer()
                    if selected == i { Image("checkmark") }
                }.padding(8).onTap { selected = i }
            }
        }
    }
    """

    func makeView() throws -> LoomView {
        return try rendered(source, width: 400, height: 600, encoded: true)
    }

    func assertVisibleRowsComplete(_ view: LoomView, file: StaticString = #filePath, line: UInt = #line) {
        guard let scroll = view.firstScroll() else { return XCTFail("no scroll") }
        let visible = CGRect(origin: scroll.scrollOffset, size: scroll.frame.size)
        var checked = 0
        func visit(_ e: Element) {
            if e.kind == .hstack, e.layoutParent?.kind == .list, e.frame.intersects(visible) {
                checked += 1
                if let flat = e.renderObject as? CALayer, String(describing: type(of: flat)) == "FlatLayer" {
                    XCTAssertNotNil(flat.superlayer, file: file, line: line)
                    return
                }
                e.forEachDescendant { d in
                    guard !d.kind.isTransparent, d.kind != .spacer, d.kind != .vstack, d.kind != .zstack else { return }
                    let layer = d.renderObject as? CALayer
                    XCTAssertNotNil(layer?.superlayer, "\(d.kind) \(d.style.text) in a visible row \(e.frame) has no layer; visible \(visible) rendered=\(e.rendered) touched=\(e.touched)", file: file, line: line)
                }
            }
            e.children.forEach(visit)
        }
        visit(view.runtime.root)
        XCTAssertGreaterThan(checked, 8, file: file, line: line)
    }

    func testTitledButtonsHaveTheDefaultLookAndTheirOwnModifiersWin() throws {
        let view = try rendered("""
        state off = true
        HStack {
            Button("Default") { }.id("default")
            Button("Styled") { }.background(.secondary).cornerRadius(2).id("styled")
            Button("Off") { }.disabled(off).id("off")
            Button { Text("Label") }.onTap { }.id("label")
        }
        """, width: 600, height: 100)
        let plain = try XCTUnwrap(view.element(id: "default"))
        XCTAssertEqual(plain.style.background, .token("accent"))
        XCTAssertEqual(plain.style.foreground, .token("accentText"))
        XCTAssertEqual(plain.style.cornerRadius, 8)
        XCTAssertEqual(plain.frame.height, ceil(plain.children[0].frame.height) + 12, accuracy: 1)
        XCTAssertEqual(plain.children.first?.style.lineLimit, 1)
        XCTAssertEqual(plain.style.opacity, 1)
        let styled = try XCTUnwrap(view.element(id: "styled"))
        XCTAssertNotEqual(styled.style.background, plain.style.background)
        XCTAssertEqual(styled.style.cornerRadius, 2)
        XCTAssertEqual(view.element(id: "off")?.style.opacity, 0.5)
        set(view, "off", .bool(false))
        XCTAssertEqual(view.element(id: "off")?.style.opacity, 1)
        XCTAssertNil(view.element(id: "label")?.style.background, "the label form draws only its label")
    }

    func testScrollingKeepsVisibleRowsComplete() throws {
        let view = try makeView()
        assertVisibleRowsComplete(view)
        let scroll = view.firstScroll()!
        for step in [37.0, 400, 400, 1200, -900, 5000, -4800, 20000, 60000, -1000] {
            view.scroll(scroll, by: CGFloat(step))
            assertVisibleRowsComplete(view)
            pumpIdle(view)
            assertVisibleRowsComplete(view)
        }
    }

    func testSelectionTouchesOneRowAndKeepsMemoryBounded() throws {
        let view = try makeView()
        pumpIdle(view)
        let scroll = view.firstScroll()!
        for _ in 0..<60 {
            view.scroll(scroll, by: 300)
            pumpIdle(view)
        }
        XCTAssertLessThan(view.runtime.liveElements, 1200, "far rows are unrealized")
        let before = view.metrics.createdLayers
        set(view, "selected", .int(Int(scroll.scrollOffset.y / 52) + 2))
        assertVisibleRowsComplete(view)
        XCTAssertLessThanOrEqual(view.metrics.createdLayers - before, 12)
    }

    func testThemeSwitchRepaints() throws {
        let view = try makeView()
        view.theme = .dark
        assertVisibleRowsComplete(view)
        XCTAssertEqual(view.layer?.sublayers?.first?.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testHidingLayerlessLeavesDoesNotDetach() throws {
        let view = try loomView("""
        state hide = false
        VStack {
            Spacer().frame(height: 20).id("spacer").hidden(hide)
            VStack {}.frame(height: 20).id("stack").hidden(hide)
        }
        """, width: 100, height: 100)
        view.mediaFollowsScroll = true
        view.updateNow()
        let leaves = try ["spacer", "stack"].map { try XCTUnwrap(view.element(id: $0)) }
        for leaf in leaves {
            XCTAssertTrue(leaf.rendered)
            XCTAssertNil(leaf.renderObject)
            XCTAssertTrue(leaf.children.isEmpty)
        }
        let detaches = view.layerDetaches

        set(view, "hide", .bool(true))

        XCTAssertTrue(leaves.allSatisfy { $0.style.hidden })
        XCTAssertEqual(view.layerDetaches, detaches)
    }

    func testTapRunsAction() throws {
        let view = try makeView()
        var row: Element?
        view.runtime.root.forEachDescendant { if row == nil, $0.kind == .hstack, $0.style.onTap != nil { row = $0 } }
        view.activate(row!)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "selected"), .int(0))
    }
}

final class PreviewTests: XCTestCase {
    func demo(_ path: String) throws -> Data {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<2 { url.deleteLastPathComponent() }
        return try Data(contentsOf: url.appendingPathComponent("Fixtures/demos/" + path))
    }

    func testOnlySourceOpens() throws {
        LoomCompilation.useInProcessCompiler()
        for name in ["contacts", "dashboard", "premium", "settings", "showcase", "todo"] {
            let source = try demo("\(name).loom")
            let binary = try LoomCompiler.compile(String(decoding: source, as: UTF8.self)).encoded()
            XCTAssertTrue(LoomFile.canOpen(fileName: "\(name).LOOM"))
            XCTAssertFalse(LoomFile.canOpen(fileName: "\(name).loomb"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).LOOMB"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).loom"))
            let view = LoomView(document: try LoomFile.load(source, fileName: "\(name).loom"), theme: .light, frame: NSRect(x: 0, y: 0, width: 440, height: 720))
            view.updateNow()
            XCTAssertGreaterThan(view.metrics.liveLayers, 5, name)
        }
        XCTAssertFalse(LoomFile.canOpen(fileName: "a.html"))
    }
}

final class FocusTests: XCTestCase {
    func testTabCyclesControlsAndSpaceActivates() throws {
        let view = try loomView("""
        state on = false
        state n = 0
        VStack { Button("A") { n += 1 }; Toggle(isOn: $on); Text("x") }
        """, width: 300, height: 200)
        view.updateNow()
        func key(_ code: UInt16, shift: Bool = false) {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: 0, windowNumber: 0, context: nil, characters: " ", charactersIgnoringModifiers: " ", isARepeat: false, keyCode: code)!
            view.keyDown(with: e)
            view.updateNow()
        }
        key(48)
        XCTAssertEqual(view.focused?.kind, .button)
        key(49)
        XCTAssertEqual(view.runtime.value(of: "n"), .int(1))
        key(48)
        XCTAssertEqual(view.focused?.kind, .toggle)
        key(36)
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(true))
        key(48, shift: true)
        XCTAssertEqual(view.focused?.kind, .button)
        XCTAssertFalse(view.focusRing.isHidden)
    }
}

final class ResolverTests: LoomUITestCase {
    let bundled = """
    state on = false
    VStack { Text("bundled"); Toggle(value: on) }
    """

    func tempDir() -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("loom-resolver-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    func testBundledWithoutOverride() throws {
        let (doc, origin) = try LoomScreenResolver(directory: tempDir(), prelude: nil).resolve(id: "a", bundled: bundled)
        XCTAssertEqual(origin, .bundled)
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
    }

    func testOverrideKeepingTheContractWins() throws {
        let dir = tempDir()
        try "state on = true\nstate extra = 1\nHStack { Text(\"mine\"); Toggle(value: on) }".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (doc, origin) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        XCTAssertEqual(origin, .override(dir.appendingPathComponent("a.loom")))
        XCTAssertEqual(doc.nodes[Int(doc.root)].kind, .hstack)
    }

    func testOverrideBreakingTheContractOrNotCompilingFallsBack() throws {
        let dir = tempDir()
        try "VStack { Text(\"no state\") }".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (_, o1) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        guard case .rejectedOverride(_, let why) = o1 else { return XCTFail() }
        XCTAssertTrue(why.contains("on"))
        try "VStack {".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (doc, o2) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        guard case .rejectedOverride = o2 else { return XCTFail() }
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
    }

    func testBinaryOverrideIsRejectedAndExportStillWorks() throws {
        let dir = tempDir()
        try LoomCompiler.compile("state on = false\nText(\"bin\")").encoded().write(to: dir.appendingPathComponent("b.loomb"))
        let resolver = LoomScreenResolver(directory: dir, prelude: nil)
        let (doc, origin) = try resolver.resolve(id: "b", bundled: bundled)
        XCTAssertEqual(origin, .rejectedOverride(dir.appendingPathComponent("b.loomb"), "only .loom source files are accepted"))
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
        XCTAssertThrowsError(try resolver.writeOverride(id: "b", binary: Data()))
        resolver.exportDefault(id: "b", source: bundled)
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("b.default.loom"), encoding: .utf8), bundled)
    }
}

final class StructuralAnimationTests: XCTestCase {
    func testRemovedRowsFadeAndUnbind() throws {
        let view = try loomView("""
        state show = true
        VStack(spacing: 0) { Text("top"); if show { Rect().frame(width: 100, height: 40).fill(.accent); Text("gone") }; Text("bottom") }
        """, width: 300, height: 300)
        view.structuralAnimation = 0.2
        view.updateNow()
        let before = view.metrics.liveLayers
        set(view, "show", .bool(false))
        XCTAssertEqual(view.metrics.liveLayers, before - 2)
        let fading = (view.layer?.sublayers?.first?.sublayers ?? []).filter { $0.animation(forKey: "retire") != nil }
        XCTAssertEqual(fading.count, 2, "removed layers fade out instead of vanishing")
        set(view, "show", .bool(true))
        XCTAssertEqual(view.metrics.liveLayers, before)
    }

    private func structuralView(_ source: String) throws -> LoomView {
        let view = try loomView(source, width: 300, height: 300)
        view.structuralAnimation = 0.2
        view.updateNow()
        return view
    }

    private func layer(_ view: LoomView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer)
    }

    func testRowsBelowAnInsertionSlideLikeTableView() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40).fill(.accent) }; Rect().frame(width: 100, height: 40).fill(show ? .accent : .separator).id("below") }
        """)
        let l = try layer(view, "below")
        let start = l.position
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.2)
        XCTAssertEqual(a.timingFunction, CAMediaTimingFunction(name: .easeOut))
        XCTAssertEqual((a.fromValue as? NSValue)?.pointValue, start)
        XCTAssertNotEqual(l.position, start)
        XCTAssertNil(l.animation(forKey: "backgroundColor"), "structural updates move rows, they don't cross-fade colours")
    }

    func testCardGrowsWithItsRows() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) { VStack(spacing: 0) { Rect().frame(width: 100, height: 40); if show { Rect().frame(width: 100, height: 40) } }.background(.card).cornerRadius(10).clip().id("card") }
        """)
        let l = try layer(view, "card")
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "bounds") as? CABasicAnimation)
        XCTAssertEqual((a.fromValue as? NSValue)?.rectValue.height, 40)
        XCTAssertEqual(l.bounds.height, 80)
    }

    func testFlatRowEligibilityChecksNestedStylesEvenWithoutASeparateLayer() throws {
        let view = try structuralView("""
        VStack {
            HStack { Text("Title").font(.headline); Spacer(); Text("Date").color(.secondary) }.id("plain")
            HStack { Rect().frame(width: 12, height: 12).hardEdges() }.id("edges")
            HStack { Image("star").crossfade() }.id("fade")
            HStack { Text("Over").aboveNatives() }.id("over")
            HStack { Text("Under").belowNatives() }.id("under")
            HStack { VStack { Text("Nested").offset(x: 3) } }.id("offset")
            HStack { Text("Badge").padding(4).background(.accent).cornerRadius(8) }.id("badge")
        }
        """)
        for id in ["plain", "badge"] {
            XCTAssertTrue(Flattener.isFlattenable(try XCTUnwrap(view.element(id: id))), id)
        }
        for id in ["edges", "fade", "over", "under", "offset"] {
            XCTAssertFalse(Flattener.isFlattenable(try XCTUnwrap(view.element(id: id))), id)
        }
    }

    func testFlatteningKeepsShapedRowsAndNestedScrollViewsSeparate() throws {
        let view = try structuralView("""
        VStack {
            HStack { Text("Track"); Spacer(); Text("1:30") }
                .background(.surface).cornerRadius(topLeading: 10, topTrailing: 10, bottomLeading: 0, bottomTrailing: 0).clip().id("card")
            HStack { Text("Badge") }.background(.accent).cornerRadius(8, curve: "drawn").id("badge")
            VStack { Text("Title"); HStack { ScrollView { Text("Body") }.frame(width: 60, height: 30) } }.id("nested")
        }
        """)
        let card = try XCTUnwrap(view.element(id: "card"))
        let badge = try XCTUnwrap(view.element(id: "badge"))
        XCTAssertFalse(Flattener.isFlattenable(card))
        XCTAssertFalse(Flattener.isDrawnTextBox(card))
        XCTAssertFalse(Flattener.isFlattenable(badge))
        XCTAssertTrue(Flattener.isDrawnTextBox(badge))
        XCTAssertFalse(Flattener.isFlattenable(try XCTUnwrap(view.element(id: "nested"))))
    }

    func testFlatRowFadesEachLeafAsOneDrawing() throws {
        let icon = ##"<svg viewBox="0 0 24 24"><rect width="18" height="24" fill="#ff0000"/><rect x="6" width="18" height="24" fill="#1122ff"/></svg>"##
        let view = try loomView("""
        state alpha = 1.0
        ScrollView {
            List {
                for i in [1] key i {
                    HStack(spacing: 0) {
                        Svg(\"\"\"\(icon)\"\"\").frame(width: 24, height: 24).opacity(alpha)
                        Svg(\"\"\"\(icon)\"\"\").frame(width: 24, height: 24).tint(.accent).opacity(alpha)
                        Rect().frame(width: 24, height: 24).fill(.red).border(.blue, 4).opacity(alpha)
                        Rect().frame(width: 24, height: 24).fill(.red)
                        Text("[MMMMM](url)").markdown().font(size: 18, weight: .bold).opacity(alpha)
                        Spacer()
                    }.id("row")
                }
            }
        }
        """, width: 300, height: 80)
        view.updateNow()
        let row = try XCTUnwrap(view.element(id: "row")?.renderObject as? FlatLayer)
        for opacity in [0.0, 0.25, 0.5, 1.0] {
            set(view, "alpha", .double(opacity))
            XCTAssertTrue(view.element(id: "row")?.renderObject === row)
            let image = try XCTUnwrap(row.contents as! CGImage?)
            let pixels = NSBitmapImageRep(cgImage: image)
            func alpha(_ x: Int) throws -> CGFloat {
                try XCTUnwrap(pixels.colorAt(x: x, y: image.height / 2)).alphaComponent
            }
            for point: CGFloat in [3, 12, 27, 36, 50, 60] {
                XCTAssertEqual(try alpha(Int(point * row.contentsScale)), CGFloat(opacity), accuracy: 0.01, "x=\(point)")
            }
            XCTAssertEqual(try alpha(Int(84 * row.contentsScale)), 1, accuracy: 0.01)
            let ink = try (Int(97 * row.contentsScale)..<image.width).map(alpha).max()
            XCTAssertEqual(try XCTUnwrap(ink), CGFloat(opacity), accuracy: 0.01)
        }
    }

    func testFlatRowDrawsAnOversizedCornerRadiusAsACapsule() throws {
        let view = try rendered("""
        ScrollView {
            List {
                for i in [1] key i {
                    HStack(spacing: 0) {
                        Rect().frame(width: 100, height: 30).fill(.red).cornerRadius(999)
                        Rect().frame(width: 100, height: 30).border(.blue, 4).cornerRadius(999)
                        Spacer()
                    }.id("row")
                }
            }
        }
        """, width: 300, height: 80)
        let row = try XCTUnwrap(view.element(id: "row")?.renderObject as? FlatLayer)
        let pixels = NSBitmapImageRep(cgImage: try XCTUnwrap(row.contents as! CGImage?))
        func alpha(_ x: CGFloat, _ y: CGFloat) throws -> CGFloat {
            try XCTUnwrap(pixels.colorAt(x: Int(x * row.contentsScale), y: Int(y * row.contentsScale))).alphaComponent
        }
        XCTAssertEqual(try alpha(8, 4), 1, accuracy: 0.01)
        XCTAssertEqual(try alpha(118, 2), 1, accuracy: 0.01)
    }

    func testDimmedBadgeKeepsItsLocalOriginOverALiftedAvatar() throws {
        let images = FakeImageSource()
        let view = try rendered("""
        ScrollView {
            List {
                for i in [1] key i {
                    HStack(spacing: 0) {
                        Spacer().frame(width: 48)
                        ZStack {
                            Image("peer:1").frame(width: 36, height: 36)
                            Rect().frame(width: 16, height: 16).fill(.red).border(.blue, 4).opacity(0.5)
                        }
                        Spacer()
                    }.id("row")
                }
            }
        }
        """, width: 300, height: 80, images: images)
        let row = try XCTUnwrap(view.element(id: "row")?.renderObject as? FlatLayer)
        let badge = try XCTUnwrap(row.overlays.first ?? nil)
        XCTAssertGreaterThan(badge.frame.minX, badge.bounds.width)
        let image = try XCTUnwrap(badge.contents as! CGImage?)
        let pixels = NSBitmapImageRep(cgImage: image)
        for x in [image.width / 8, image.width / 2] {
            let color = try XCTUnwrap(pixels.colorAt(x: x, y: image.height / 2))
            XCTAssertEqual(color.alphaComponent, 0.5, accuracy: 0.01)
        }
    }

    func testFlatRowOpacityCoversItsBitmapAvatarAndOverlayWithoutRepainting() throws {
        let images = FakeImageSource()
        let view = try rendered("""
        state alpha = 0.5
        state name = "peer:1"
        ScrollView {
            List {
                for i in [1] key i {
                    ZStack(alignment: .topLeading) {
                        Image(name).frame(width: 36, height: 36).id("avatar")
                        Rect().fill(.accent).frame(width: 12, height: 12).opacity(0.75)
                        Text("Contact").padding(leading: 46)
                    }.frame(width: 240, height: 48).background(.surface).opacity(alpha).id("row")
                }
            }
        }
        """, width: 300, height: 100, images: images)
        let row = try XCTUnwrap(view.element(id: "row"))
        let flat = try XCTUnwrap(row.renderObject as? FlatLayer)
        let avatar = try layer(view, "avatar")
        let overlay = try XCTUnwrap(flat.overlays.first ?? nil)
        let bitmap = try XCTUnwrap(flat.contents)
        let badge = try XCTUnwrap(overlay.contents)
        let plan = Flattener.plan(row, theme: .light, scale: 2, lift: { $0.kind == .image })
        guard case let .fill(_, background, _, _) = plan.ops.first,
              case let .fill(_, accent, _, _) = plan.overlays.first?.first else { return XCTFail() }
        XCTAssertEqual(background.alpha, 1)
        XCTAssertEqual(accent.alpha, 0.75)
        XCTAssertEqual(flat.opacity, 0.5)
        for alpha in [0.0, 1.0, 0.25] {
            set(view, "alpha", .double(alpha))
            XCTAssertEqual(flat.opacity, Float(alpha))
            XCTAssertTrue(flat.contents as AnyObject? === bitmap as AnyObject)
            XCTAssertTrue(overlay.contents as AnyObject? === badge as AnyObject)
            XCTAssertTrue(avatar.superlayer === flat)
            XCTAssertTrue(overlay.superlayer === flat)
            XCTAssertEqual(avatar.opacity, 1)
        }
        XCTAssertEqual(images.loads.count, 1)
        view.runtime.set("alpha", .double(1))
        set(view, "name", .string("peer:2"))
        XCTAssertEqual(flat.opacity, 1)
        XCTAssertTrue(avatar.contents as AnyObject? === FakeImageSource.image("peer:2"))
    }

    func testAWideCircleIsACapsuleInAFlatRow() throws {
        let view = try rendered("VStack { Circle().fill(.accent).frame(width: 40, height: 10).id(\"c\") }", width: 200, height: 100)
        let circle = try XCTUnwrap(view.element(id: "c"))
        XCTAssertEqual(circle.frame.size, CGSize(width: 40, height: 10))
        guard case let .fill(_, _, radius, ellipse) = Flattener.ops(circle, theme: .light, scale: 2).first else { return XCTFail() }
        XCTAssertFalse(ellipse)
        XCTAssertEqual(radius, 5)
    }

    func testFlatRowOpacityFollowsExplicitAnimationOnly() throws {
        let view = try structuralView("""
        state dim = false
        List {
            Text("Row").opacity(dim ? 0.25 : 1).onTap { withAnimation(0.3) { dim = !dim } }.id("row")
        }
        """)
        let row = try XCTUnwrap(view.element(id: "row"))
        let flat = try XCTUnwrap(row.renderObject as? FlatLayer)
        set(view, "dim", .bool(true))
        XCTAssertNil(flat.animation(forKey: "opacity"))
        XCTAssertEqual(flat.opacity, 0.25)
        view.runtime.perform(action: try XCTUnwrap(row.style.onTap), on: row)
        view.updateNow()
        XCTAssertEqual(flat.opacity, 1)
        XCTAssertEqual((flat.animation(forKey: "opacity") as? CABasicAnimation)?.duration, 0.3)
    }

    func testNestedOpacityCompositesTheGroupSeparatelyFromItsSibling() throws {
        let view = try structuralView("""
        state dim = true
        List {
            HStack {
                ZStack {
                    Rect().frame(width: 32, height: 32).fill(.accent).id("back")
                    Text("A").id("front")
                }.opacity(dim ? 0.5 : 1).id("group")
                Text("Outside").id("sibling")
            }.id("row")
        }
        """)
        let group = try layer(view, "group")
        XCTAssertEqual(group.opacity, 0.5)
        XCTAssertTrue(try layer(view, "front").superlayer === group)
        XCTAssertTrue(try layer(view, "back").superlayer === group)
        XCTAssertFalse(try layer(view, "sibling").superlayer === group)
    }

    func testFlattenedListRowsSlide() throws {
        let view = try structuralView("""
        state show = false
        List(spacing: 0) { if show { Text("new").frame(height: 40) }; Text("row").frame(height: 40).fillWidth().id("row") }
        """)
        let l = try layer(view, "row")
        XCTAssertTrue(l is FlatLayer)
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.2)
    }

    func testNoAnimationWithoutStructuralAnimation() throws {
        let view = try rendered("""
        state show = false
        VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40) }; Rect().frame(width: 100, height: 40).fill(.accent).id("below") }
        """, width: 300, height: 300)
        let l = try layer(view, "below")
        set(view, "show", .bool(true))
        XCTAssertNil(l.animationKeys())
    }

    func testWithAnimationAnimatesEveryProperty() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 40).fill(.accent).onTap { withAnimation(0.3) { show = !show } }.id("button")
            if show { Rect().frame(width: 100, height: 40) }
            Rect().frame(width: 100, height: 40).opacity(show ? 0.5 : 1).fill(.accent).id("below")
        }
        """)
        let l = try layer(view, "below")
        let button = try XCTUnwrap(view.element(id: "button"))
        view.runtime.perform(action: try XCTUnwrap(button.style.onTap), on: button)
        view.updateNow()
        XCTAssertEqual((l.animation(forKey: "position") as? CABasicAnimation)?.duration, 0.3)
        XCTAssertEqual((l.animation(forKey: "opacity") as? CABasicAnimation)?.duration, 0.3)
    }
}

final class InsetTests: XCTestCase {
    func testScrollInsetsShiftContent() throws {
        let view = try rendered("ScrollView { VStack { Text(\"a\") } }", width: 200, height: 200)
        let stack = view.firstScroll()!.layoutChildren[0]
        XCTAssertEqual(stack.frame.minY, 0)
        view.setScrollInsets(top: 50, bottom: 10)
        XCTAssertEqual(stack.frame.minY, 50)
        XCTAssertEqual(view.firstScroll()!.contentSize.height, stack.frame.maxY + 10)
    }

    func testScrollInsetsReachANewRootScroll() throws {
        let view = try rendered("state loading = true\nif loading { ScrollView { Text(\"wait\") } } else { ScrollView { VStack { Text(\"a\") } } }", width: 200, height: 200)
        view.setScrollInsets(top: 50, bottom: 10)
        set(view, "loading", .bool(false))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(scroll.contentInsetTop, 50)
        XCTAssertEqual(scroll.layoutChildren[0].frame.minY, 50)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        view.updateNow()
        XCTAssertEqual(view.firstScroll()?.contentInsetTop, 50)
    }
}

final class DrawnTextBoxTests: XCTestCase {
    private func make(_ count: String = "12", animated: Bool = false) throws -> LoomView {
        let animation = animated ? ".animation(0.2)" : ""
        let source = """
        state count = "\(count)"
        VStack(spacing: 4) {
            HStack(spacing: 0) { Text(count).font(size: 12, weight: .medium).color("#ffffff").padding(h: 4) }.justify(.center).frame(minWidth: 20, height: 20).background(.accent).cornerRadius(10, curve: "drawn")\(animation).id("a")
            HStack(spacing: 0) { Text(count).font(size: 12, weight: .medium).color("#ffffff").padding(h: 4) }.justify(.center).frame(minWidth: 20, height: 20).background(.accent).cornerRadius(10, curve: "drawn")\(animation).id("b")
        }
        """
        return try rendered(source, width: 200, height: 100, encoded: true)
    }

    func testDrawnTextBoxIsOneSharedBitmap() throws {
        FlatImageKey.cache.removeAll()
        let view = try make()
        let a = try XCTUnwrap(view.element(id: "a")?.renderObject as? FlatLayer)
        let b = try XCTUnwrap(view.element(id: "b")?.renderObject as? FlatLayer)
        let image = try XCTUnwrap(a.contents)
        XCTAssertTrue(image as AnyObject === b.contents as AnyObject)
        XCTAssertNil(view.element(id: "a")?.children.first?.renderObject)
        XCTAssertEqual(FlatImageKey.cache.count, 1)
        set(view, "count", .string("128"))
        let wider = try XCTUnwrap(view.element(id: "a")?.renderObject as? FlatLayer)
        XCTAssertFalse(wider.contents as AnyObject === image as AnyObject)
        XCTAssertGreaterThan(wider.bounds.width, 20)
    }

    func testSharedBitmapFollowsTheSpanColorsOfItsTheme() throws {
        FlatImageKey.cache.removeAll()
        let source = """
        VStack {
            HStack(spacing: 0) { Text(spans: [["text": "new", "background": "accent"]]).color("#ffffff") }.frame(minWidth: 40, height: 20).background("#222222").cornerRadius(10, curve: "drawn").id("a")
        }
        """
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        func bitmap(_ accent: CGColor) throws -> AnyObject {
            var theme = LoomTheme.light
            theme.colors["accent"] = accent
            let view = LoomView(document: document, theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 100))
            view.updateNow()
            let row = try XCTUnwrap(view.element(id: "a")?.renderObject as? FlatLayer)
            return try XCTUnwrap(row.contents) as AnyObject
        }
        let red = try bitmap(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        let green = try bitmap(CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1))
        XCTAssertFalse(red === green)
    }

    func testAnimatedDrawnBoxKeepsItsLayers() throws {
        let view = try make(animated: true)
        let box = try XCTUnwrap(view.element(id: "a"))
        XCTAssertFalse(box.renderObject is FlatLayer)
        XCTAssertNotNil(box.children.first?.renderObject as? TextLayer)
    }

    func testSolidBackgroundGridTextCellUsesSingleFlatLayerWithNativeBackgroundAndRecolors() throws {
        LoomCaches.purge()
        let source = """
        state items = [
            ["id": 0, "title": "😀", "premium": true],
            ["id": 1, "title": "😀", "premium": false],
            ["id": 2, "title": "😀", "premium": true]
        ]
        ScrollView {
            LazyGrid(columns: 4, spacing: 4, cellHeight: 44) {
                for it in items key it.id {
                    ZStack { Text(it.title).font(size: 28) }.fillWidth().fillHeight().background(it.premium ? "accent@0.1" : "clear").cornerRadius(10).transition("pop").id("c\\(it.id)")
                }
            }
        }
        """
        let view = try rendered(source, width: 220, height: 120, encoded: true)
        let solidElement = try XCTUnwrap(view.element(id: "c0"))
        let bareElement = try XCTUnwrap(view.element(id: "c1"))
        let solidElement2 = try XCTUnwrap(view.element(id: "c2"))
        let solid = try XCTUnwrap(solidElement.renderObject as? FlatLayer)
        let bare = try XCTUnwrap(bareElement.renderObject as? FlatLayer)
        let solid2 = try XCTUnwrap(solidElement2.renderObject as? FlatLayer)
        XCTAssertTrue(solid.bareTextCell)
        XCTAssertTrue(solid.nativeBackground)
        XCTAssertEqual(solid.cornerRadius, 10)
        XCTAssertNotNil(solid.backgroundColor)
        XCTAssertNil(solidElement.children.first?.renderObject)
        XCTAssertTrue(bare.bareTextCell)
        XCTAssertFalse(bare.nativeBackground)
        XCTAssertNil(bare.backgroundColor)
        XCTAssertTrue(solid.shownContents === solid2.shownContents)
        XCTAssertNotNil(bare.shownContents)

        let lightBg = try XCTUnwrap(solid.backgroundColor)
        var dark = LoomTheme.dark
        dark.colors["accent"] = CGColor(srgbRed: 0.9, green: 0.2, blue: 0.3, alpha: 1)
        view.update(context: LoomUIContext(theme: dark, localize: { $0 }))
        view.updateNow()
        let darkBg = try XCTUnwrap(solid.backgroundColor)
        XCTAssertNotEqual(lightBg, darkBg)

        LoomCaches.purge()
        XCTAssertEqual(BareFlatTextKey.cache.count, 0)
    }

    func testShadowFollowsCornersSetWithLabelledArguments() throws {
        let source = """
        VStack(spacing: 4) {
            Rect().background("#ff0000").frame(width: 40, height: 40).cornerRadius(16, curve: "continuous").shadow(8).id("number")
            Rect().background("#ff0000").frame(width: 40, height: 40).cornerRadius(topLeading: 16, topTrailing: 16).shadow(radius: 8).id("record")
        }
        """
        let view = try rendered(source, width: 100, height: 100, encoded: true)
        for (id, roundsBottom) in [("number", true), ("record", false)] {
            let layer = try XCTUnwrap(view.element(id: id)?.renderObject as? LoomLayer)
            let path = try XCTUnwrap(layer.shadowPath)
            XCTAssertFalse(path.contains(CGPoint(x: 1, y: 1)), id)
            XCTAssertEqual(path.contains(CGPoint(x: 1, y: 39)), !roundsBottom, id)
        }
    }

    func testDrawnBoxKeepsItsCornersWhenItsColourArrivesOrChangesLater() throws {
        let rect = """
        state fill = ""
        VStack(spacing: 4) {
            Rect().background(fill).cornerRadius(topLeading: 4, topTrailing: 4, curve: "drawn").frame(width: 8, height: 8).id("shape")
        }
        """
        let box = """
        state fill = ""
        VStack(spacing: 4) {
            HStack(spacing: 0) { Spacer() }.frame(width: 10, height: 10).background(fill).cornerRadius(5, curve: "drawn").id("shape")
        }
        """
        for source in [rect, box] {
            let view = try rendered(source, width: 100, height: 100, encoded: true)
            func check(_ red: CGFloat, file: StaticString = #filePath, line: UInt = #line) throws {
                let layer = try XCTUnwrap(view.element(id: "shape")?.renderObject as? LoomLayer, file: file, line: line)
                XCTAssertNil(layer.backgroundColor, "the fill lives in the drawn bitmap, not a square layer colour", file: file, line: line)
                XCTAssertEqual(layer.cornerRadius, 0, file: file, line: line)
                let drawn = try XCTUnwrap(layer.drawnBox, file: file, line: line)
                XCTAssertEqual(drawn.color.components?.first ?? -1, red, accuracy: 0.01, file: file, line: line)
                let image = layer.contents.map { $0 as! CGImage }
                let rep = NSBitmapImageRep(cgImage: try XCTUnwrap(image, file: file, line: line))
                let inset = Int(drawn.contentsRect.minX * CGFloat(rep.pixelsWide))
                XCTAssertEqual(try XCTUnwrap(rep.colorAt(x: inset, y: inset), file: file, line: line).alphaComponent, 0, accuracy: 0.01, "the top leading corner stays cut", file: file, line: line)
            }
            set(view, "fill", .string("#ff0000"))
            try check(1)
            #if !LOOM_NO_SWIFT_ENGINE
            let recolors = view.renderer.recolorRenders
            #endif
            set(view, "fill", .string("#000000"))
            try check(0)
            #if !LOOM_NO_SWIFT_ENGINE
            if source == rect { XCTAssertGreaterThan(view.renderer.recolorRenders, recolors, "a lone rect takes the in-place recolour path") }
            #endif
            set(view, "fill", .string(""))
            let layer = try XCTUnwrap(view.element(id: "shape")?.renderObject as? LoomLayer)
            XCTAssertNil(layer.contents, "no colour draws nothing")
            XCTAssertNil(layer.backgroundColor)
        }
    }

    func testDrawnTextBoxCanBeSwitchedOff() throws {
        let view = try make()
        XCTAssertTrue(view.element(id: "a")?.renderObject is FlatLayer)
        #if !LOOM_NO_SWIFT_ENGINE
        view.renderer.flattenDrawnBoxes = false
        #endif
        set(view, "count", .string("7"))
        let box = try XCTUnwrap(view.element(id: "a"))
        XCTAssertFalse(box.renderObject is FlatLayer)
        XCTAssertNotNil(box.children.first?.renderObject as? TextLayer)
    }
    func testAPlateAppearingInALazyRowGoesUnderTheRowsContent() throws {
        let view = try rendered("""
        state selected = ""
        ScrollView {
            List(spacing: 0) {
                for id in ["a", "b", "c"] key id {
                    ZStack(alignment: .topLeading) {
                        if selected == id { HStack(spacing: 0) { Spacer() }.frame(height: 64).fillWidth().background("accent").cornerRadius(14).id("plate-" + id) }
                        Circle().frame(width: 50, height: 50).fill(.separator).id("avatar-" + id)
                        Text("Row " + id).margin(leading: 70, top: 10).animation(duration: 0.2).id("title-" + id)
                    }.frame(height: 70).fillWidth().onTap { selected = id }
                }
            }
        }
        """, width: 300, height: 400)
        set(view, "selected", .string("b"))
        func layer(_ view: LoomView, _ id: String) throws -> CALayer {
            try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer, id)
        }
        let plate = try layer(view, "plate-b")
        let host = try XCTUnwrap(plate.superlayer)
        let order = host.sublayers ?? []
        let plateIndex = try XCTUnwrap(order.firstIndex { $0 === plate })
        for id in ["avatar-b", "title-b"] {
            let content = try layer(view, id)
            var top = content
            while let parent = top.superlayer, parent !== host { top = parent }
            let index = try XCTUnwrap(order.firstIndex { $0 === top }, id)
            XCTAssertLessThan(plateIndex, index, "\(id) must stay above the plate that appeared under it")
        }
        let next = try layer(view, "avatar-c")
        var nextTop = next
        while let parent = nextTop.superlayer, parent !== host { nextTop = parent }
        if let nextIndex = order.firstIndex(where: { $0 === nextTop }) {
            XCTAssertLessThan(plateIndex, nextIndex)
        }
    }
}

final class ExtremeNumberTests: XCTestCase {
    private static let fields = """
    alpha amount angle at begin birthRate blur bounce brightness cap clearance cornerRadius damping delay duration edge end enter first from gap grow head height hold \
    intensity keep length lifetime limit line lineWidth margin mass max maxAngle min mode offset opacity origin overlap padding peak period perspective phase progress \
    radius reach repeat response rotation sampleAt samples saturation scale seenWidth size spacing speed spring springDuration start stiffness step strength stroke \
    target threshold tick tintAlpha to top travel turns unseen upload value velocity width x xAcceleration y yAcceleration z
    """.split(separator: " ").map(String.init)

    private static let words: [String: Value] = [
        "axis": "x", "color": "accent", "colors": ["accent", "red"], "curve": "linear", "fill": "accent", "image": "plus", "shape": "circle", "text": "abc", "type": "linear"
    ]

    func testNoNumberInAnyPropertyStopsTheRenderer() {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
        let handled: Set<PropKey> = [.onTap, .onChange, .binding, .condition, .items, .key, .onMenu, .onLink, .onDrag, .onMove, .onLongPress, .onAccessibilityAction, .onReveal, .onSwipe, .onHover, .onRemove, .onScrub, .onDrop, .onDropHover, .onPage]
        let numbers: [Double] = [.nan, .infinity, -1e300, 1e300]
        for key in PropKey.allCases where !handled.contains(key) {
            for kind in [NodeKind.vstack, .text, .rect, .slider] {
                autoreleasepool {
                    let fixed: [Prop] = [Prop(.width, .constant(80)), Prop(.height, .constant(40)), Prop(.background, .constant("accent")), Prop(.text, .constant("abc"))]
                    let node = Node(kind: kind, props: fixed.filter { $0.key != key } + [Prop(key, .expr(0))], children: [1])
                    let child = Node(kind: .rect, props: [Prop(.background, .constant("red"))])
                    let document = Document(state: [StateSlot(name: "v", initial: .null)], exprs: [Expr(code: [.slot(0)])], nodes: [node, child])
                    let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 200, height: 120))
                    window.contentView = view
                    for number in numbers {
                        let record = Value.record(LoomRecord(Dictionary(uniqueKeysWithValues: Self.fields.map { ($0, Value.double(number)) }).merging(Self.words) { $1 }))
                        for value in [Value.double(number), [.double(number), .double(number), .double(number), .double(number)], record] {
                            set(view, "v", value)
                            CATransaction.flush()
                        }
                    }
                }
            }
        }
        window.contentView = nil
    }

    func testNoNumberInADocumentStopsTheRenderer() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let pattern = try XCTUnwrap(context.makeImage())
        var theme = LoomTheme.light
        theme.images = { $0 == "pattern" ? pattern : nil }
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
        for source in [
            #"Rect().frame(width: 80, height: 12).gradient(type: "shimmer", colors: ["black", "white"], band: 40, at: ["nan", 0])"#,
            #"ZStack { Slider(0.5, lineWidth: 4).linear(["ranges": [["-inf", "inf"]]]).padding(40).frame(width: 80, height: 20) }"#,
            #"Rect().frame(width: 80, height: 80).gradient(type: "wallpaper", colors: ["red", "blue"], pattern: "pattern", patternSize: ["inf", "inf"])"#,
            #"Rect().frame(width: 80, height: 80).gradient(type: "wallpaper", colors: ["red"], pattern: "pattern", patternSize: ["inf", 10])"#,
            #"Particles(engine: "spritekit", size: "nan").frame(width: 80, height: 80)"#,
            #"Particles(engine: "spritekit", size: "inf").frame(width: 80, height: 80)"#
        ] {
            let view = LoomView(document: try LoomCompiler.compile(source, trust: .untrusted), theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 120))
            window.contentView = view
            view.updateNow()
            CATransaction.flush()
        }
        window.contentView = nil
    }
}

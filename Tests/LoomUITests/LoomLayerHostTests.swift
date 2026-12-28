import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class BadgePlayer: LoomHostedLayer {
    let layer = CALayer()
    var playable: [Bool] = []
    func update(_ element: Element, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    var playsMedia: Bool { true }
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}

private final class VisibilityPlayer: LoomHostedLayer {
    let layer = CALayer()
    var owners: [NSView?] = []
    func update(_ element: Element, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    func hosted(in view: NSView?) { owners.append(view) }
}

final class LoomLayerHostTests: XCTestCase {
    private func layerTree(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layerTree) }

    func testAWorkerCanMeasureAndHandThePreparedLayerToTheMainThread() throws {
        let doc = try document("Rect().fill(.accent).frame(width: 24, height: 18).id(\"badge\")")
        let shown = expectation(description: "mounted")
        DispatchQueue.global().async {
            let host = LoomLayerHost(document: doc, size: CGSize(width: 24, height: 18), rendersInitially: false)
            host.onUpdate = { XCTAssertTrue(Thread.isMainThread) }
            XCTAssertEqual(host.fittingSize(), host.size)
            host.updateNow()
            DispatchQueue.main.async {
                XCTAssertNotNil(host.element(id: "badge")?.renderObject)
                XCTAssertEqual(host.renderPasses, 1)
                shown.fulfill()
            }
        }
        wait(for: [shown], timeout: 2)
    }

    func testRendersTheDocumentIntoAPlainLayerTree() throws {
        let host = LoomLayerHost(document: try document("""
        HStack(spacing: 4) {
            Rect().frame(width: 20, height: 10).fill("red").id("a")
            Rect().frame(width: 30, height: 16).fill("blue").id("b")
        }
        """), size: CGSize(width: 100, height: 40), scale: 2)
        XCTAssertFalse(host.layer is NSView)
        let a = try XCTUnwrap(host.element(id: "a"))
        let b = try XCTUnwrap(host.element(id: "b"))
        XCTAssertEqual(host.frame(of: a).size, CGSize(width: 20, height: 10))
        XCTAssertEqual(host.frame(of: b).size, CGSize(width: 30, height: 16))
        XCTAssertEqual(host.frame(of: b).minX - host.frame(of: a).maxX, 4)
        for item in [a, b] {
            let layer = try XCTUnwrap(item.renderObject as? CALayer)
            XCTAssertTrue(layerTree(host.layer).contains { $0 === layer })
            XCTAssertEqual(host.layer.convert(layer.bounds, from: layer), host.frame(of: item))
        }
        XCTAssertGreaterThan(host.renderPasses, 0)
    }

    func testClicksFollowOffsetViews() throws {
        let host = LoomLayerHost(document: try document("""
        state n = 0
        HStack {
            Rect().frame(width: 20, height: 20).fill("red").offset(x: 40).onTap { n += 1 }.id("r")
        }
        """), size: CGSize(width: 100, height: 20))
        let r = try XCTUnwrap(host.element(id: "r"))
        let frame = host.frame(of: r)
        XCTAssertFalse(host.takesClick(at: CGPoint(x: frame.midX, y: frame.midY)))
        XCTAssertTrue(host.click(at: CGPoint(x: frame.midX + 40, y: frame.midY)))
        XCTAssertTrue(host.element(at: CGPoint(x: frame.midX + 40, y: frame.midY)) === r)
        XCTAssertEqual(host.value(of: "n")?.asDouble, 1)
    }

    func testDrawsTheShadersOfItsDocument() throws {
        try XCTSkipUnless(LoomShaders.isAvailable, "no Metal device")
        let allowed = LoomShaders.allowsDocumentPrograms
        defer { LoomShaders.allowsDocumentPrograms = allowed }
        for (name, programs) in [("hostedSolid", true), ("hostedSolidPortable", false)] {
            LoomShaders.allowsDocumentPrograms = programs
            let source = "shader \(name) \"\"\"\nLOOM_FILL(\(name)) { return loom_color(u.args[0]); }\n\"\"\"\nMetalView(\"\(name)\", \"red\").frame(width: 10, height: 10)"
            let host = LoomLayerHost(document: try document(source), size: CGSize(width: 10, height: 10), trust: .app, scale: 1)
            let deadline = Date().addingTimeInterval(10)
            let drawn = { self.layerTree(host.layer).contains { ($0 as? LoomLayer)?.shader.map { $0.shown > 0 } ?? false } }
            while !drawn(), Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            XCTAssertTrue(drawn(), name)
        }
    }

    func testShaderNumbersAreReadyInTheDrawThatNeedsThem() throws {
        try XCTSkipUnless(LoomShaders.isAvailable, "no Metal device")
        let source = """
        state level = 0.25
        shader hostedNumbers \"""
        LOOM_FILL(hostedNumbers) { return half4(half(inputs.sample0(float2(0.5)).r), half(inputs.sample1(position).r), 0.0, 1.0); }
        \"""
        MetalView("hostedNumbers", textures: [["values": [level], "width": 1, "height": 1], ["noise": 7, "width": 4, "height": 4]]).frame(width: 10, height: 10)
        """
        let host = LoomLayerHost(document: try document(source), size: CGSize(width: 10, height: 10), trust: .app, scale: 1)
        let shader = { self.layerTree(host.layer).compactMap { ($0 as? LoomLayer)?.shader }.first }
        let deadline = Date().addingTimeInterval(10)
        while shader()?.inputs?.binding(1) == nil, Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        let state = try XCTUnwrap(shader()), noise = try XCTUnwrap(state.inputs?.binding(1))
        let drawn = state.draws
        for (step, level) in [0.5, 0.75].enumerated() {
            host.set("level", .double(level))
            host.updateNow()
            let numbers = try XCTUnwrap(state.inputs?.binding(0)?.texture)
            var value: Float = 0
            numbers.getBytes(&value, bytesPerRow: 4, from: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0)
            XCTAssertEqual(value, Float(level))
            XCTAssertTrue(state.inputs?.binding(1) === noise)
            XCTAssertEqual(state.draws, drawn + step + 1)
        }
    }

    func testStateChangesRenderAgain() throws {
        let host = LoomLayerHost(document: try document("""
        state wide = false
        HStack { Rect().frame(width: wide ? 60 : 20, height: 10).fill("red").id("r") }
        """), size: CGSize(width: 100, height: 40))
        let r = try XCTUnwrap(host.element(id: "r"))
        XCTAssertEqual(r.frame.width, 20)
        let passes = host.renderPasses
        host.set("wide", .bool(true))
        XCTAssertTrue(host.hasPendingUpdate)
        host.updateNow()
        XCTAssertEqual(r.frame.width, 60)
        XCTAssertGreaterThan(host.renderPasses, passes)
        let layer = try XCTUnwrap(r.renderObject as? CALayer)
        XCTAssertEqual(host.layer.convert(layer.bounds, from: layer).width, 60)
    }

    func testScheduledFlushRunsWithoutTheOwner() throws {
        let host = LoomLayerHost(document: try document("""
        state n = 1
        HStack { Rect().frame(width: 10 * n, height: 10).fill("red").id("r") }
        """), size: CGSize(width: 100, height: 40))
        let rendered = expectation(description: "update")
        host.onUpdate = { rendered.fulfill() }
        host.set("n", .int(3))
        wait(for: [rendered], timeout: 2)
        XCTAssertEqual(host.element(id: "r")?.frame.width, 30)
    }

    func testReportsIntrinsicSizeAndFitsItsLayer() throws {
        let host = LoomLayerHost(document: try document("""
        state count = 1
        HStack(spacing: 2) {
            for i in range(count) { Rect().frame(width: 10, height: 12).fill("red") }
        }.padding(3)
        """), rendersInitially: false)
        var reported: [CGSize] = []
        host.onIntrinsicSizeChange = { reported.append($0) }
        host.sizesToFit = true
        host.updateNow()
        XCTAssertEqual(host.intrinsicSize, CGSize(width: 16, height: 18))
        XCTAssertEqual(host.layer.bounds.size, CGSize(width: 16, height: 18))
        host.set("count", .int(3))
        host.updateNow()
        XCTAssertEqual(host.intrinsicSize, CGSize(width: 40, height: 18))
        XCTAssertEqual(host.layer.bounds.size, CGSize(width: 40, height: 18))
        XCTAssertEqual(reported, [CGSize(width: 16, height: 18), CGSize(width: 40, height: 18)])
        XCTAssertEqual(host.fittingSize(), CGSize(width: 40, height: 18))
    }

    func testFollowsTheLayerSizeTheOwnerSets() throws {
        let host = LoomLayerHost(document: try document("Rect().fill(\"red\").id(\"r\")"), size: CGSize(width: 20, height: 20))
        XCTAssertEqual(host.element(id: "r")?.frame.size, CGSize(width: 20, height: 20))
        host.layer.bounds = CGRect(x: 0, y: 0, width: 50, height: 30)
        host.layer.layoutIfNeeded()
        XCTAssertEqual(host.element(id: "r")?.frame.size, CGSize(width: 50, height: 30))
        host.size = CGSize(width: 12, height: 8)
        XCTAssertEqual(host.element(id: "r")?.frame.size, CGSize(width: 12, height: 8))
    }

    func testEventsAndForwardedClicks() throws {
        let host = LoomLayerHost(document: try document("""
        state taps = 0
        on reset() { taps = 0 }
        HStack(spacing: 0) {
            Rect().frame(width: 20, height: 20).fill("red").onTap { taps += 1; emit("tapped", taps) }.id("button")
            Rect().frame(width: 20, height: 20).fill("blue")
        }
        """), size: CGSize(width: 40, height: 20))
        var events: [(String, [Value])] = []
        host.onEmit = { events.append(($0, $1)) }
        XCTAssertTrue(host.takesClick(at: CGPoint(x: 5, y: 5)))
        XCTAssertFalse(host.takesClick(at: CGPoint(x: 30, y: 5)))
        XCTAssertFalse(host.click(at: CGPoint(x: 30, y: 5)))
        XCTAssertTrue(host.click(at: CGPoint(x: 5, y: 5)))
        XCTAssertTrue(host.click(at: CGPoint(x: 15, y: 15)))
        XCTAssertEqual(host.value(of: "taps"), .int(2))
        XCTAssertEqual(events.map(\.0), ["tapped", "tapped"])
        XCTAssertEqual(events.last?.1, [.int(2)])
        XCTAssertTrue(host.handle("reset"))
        XCTAssertEqual(host.value(of: "taps"), .int(0))
        XCTAssertEqual(host.element(at: CGPoint(x: 5, y: 5))?.style.id, "button")
    }

    func testHostsMediaLayersAndPlaysThemWhenAsked() throws {
        let player = BadgePlayer()
        var requests = 0
        let host = LoomLayerHost(document: try document("""
        HStack(spacing: 0) { Media("status:1").frame(width: 16, height: 16).id("m") }
        """), size: CGSize(width: 16, height: 16), layers: { _ in requests += 1; return player })
        XCTAssertEqual(requests, 1)
        XCTAssertTrue(layerTree(host.layer).contains { $0 === player.layer })
        XCTAssertEqual(player.layer.frame.size, CGSize(width: 16, height: 16))
        XCTAssertEqual(player.playable, [])
        host.playsMedia = true
        XCTAssertEqual(player.playable, [true])
        host.playsMedia = false
        XCTAssertEqual(player.playable, [true, false])
    }

    func testHostedLayersGetTheOwnersVisibilityView() throws {
        var made: [VisibilityPlayer] = []
        let host = LoomLayerHost(document: try document("""
        state count = 1
        HStack(spacing: 0) { for i in range(count) key i { Media("status:\\(i)").frame(width: 16, height: 16) } }
        """), size: CGSize(width: 64, height: 16), layers: { _ in
            let player = VisibilityPlayer()
            made.append(player)
            return player
        })
        let first = try XCTUnwrap(made.first)
        XCTAssertEqual(first.owners.count, 1)
        XCTAssertNil(first.owners.last ?? nil)
        let row = NSView()
        host.mediaVisibilityView = row
        XCTAssertTrue(first.owners.last ?? nil === row)
        host.set("count", .int(2))
        host.updateNow()
        let second = try XCTUnwrap(made.last)
        XCTAssertFalse(second === first)
        XCTAssertEqual(second.owners.count, 1)
        XCTAssertTrue(second.owners.last ?? nil === row)
        host.mediaVisibilityView = nil
        XCTAssertNil(first.owners.last ?? nil)
        XCTAssertNil(second.owners.last ?? nil)
    }

    func testThemeChangesRecolorTheLayers() throws {
        var dark = LoomTheme.light
        dark.colors["accent"] = CGColor(red: 0, green: 1, blue: 0, alpha: 1)
        var light = LoomTheme.light
        light.colors["accent"] = CGColor(red: 1, green: 0, blue: 0, alpha: 1)
        let host = LoomLayerHost(document: try document("Rect().frame(width: 10, height: 10).fill(.accent).id(\"r\")"), theme: light, size: CGSize(width: 10, height: 10))
        let element = try XCTUnwrap(host.element(id: "r"))
        func color() -> CGColor? {
            guard let layer = element.renderObject as? CALayer else { return nil }
            return layerTree(layer).compactMap { $0.backgroundColor ?? ($0 as? CAShapeLayer)?.fillColor }.first
        }
        XCTAssertEqual(color()?.components?.prefix(3).map { Double($0) }, [1, 0, 0])
        host.theme = dark
        host.updateNow()
        XCTAssertEqual(color()?.components?.prefix(3).map { Double($0) }, [0, 1, 0])
    }

    func testADeferredHostRendersOnlyWhenAskedAndWithTheLatestTheme() throws {
        var green = LoomTheme.light
        green.colors["accent"] = CGColor(red: 0, green: 1, blue: 0, alpha: 1)
        let host = LoomLayerHost(document: try document("HStack { Rect().frame(width: 10, height: 10).fill(.accent).id(\"r\") }"), rendersInitially: false)
        host.size = CGSize(width: 20, height: 20)
        host.sizesToFit = true
        host.fittingWidth = 100
        host.theme = green
        host.set("unused", .int(1))
        XCTAssertEqual(host.renderPasses, 0)
        XCTAssertNil(host.element(id: "r")?.renderObject)
        host.updateNow()
        XCTAssertEqual(host.renderPasses, 1)
        let layer = try XCTUnwrap(host.element(id: "r")?.renderObject as? CALayer)
        let color = layerTree(layer).compactMap { $0.backgroundColor ?? ($0 as? CAShapeLayer)?.fillColor }.first
        XCTAssertEqual(color?.components?.prefix(3).map { Double($0) }, [0, 1, 0])
    }

    func testAnimatedStateChangesRunCoreAnimationOnTheLayers() throws {
        let host = LoomLayerHost(document: try document("""
        state wide = false
        HStack { Rect().frame(width: wide ? 60 : 20, height: 10).fill("red").animation(duration: 0.3).id("r") }
        """), size: CGSize(width: 100, height: 40))
        let layer = try XCTUnwrap(host.element(id: "r")?.renderObject as? CALayer)
        XCTAssertNil(layer.animationKeys())
        host.set("wide", .bool(true))
        host.updateNow()
        XCTAssertFalse(layer.animationKeys()?.isEmpty ?? true)
        XCTAssertEqual(layer.bounds.width, 60)
    }

    func testShimmerRunsInALayerHost() throws {
        let host = LoomLayerHost(document: try document("""
        HStack { Rect().frame(width: 80, height: 12).gradient(type: "shimmer", colors: ["#00000020", "#FFFFFF80"], band: 40, duration: 1.2).id("s") }
        """), size: CGSize(width: 100, height: 20))
        let layer = try XCTUnwrap(host.element(id: "s")?.renderObject as? CALayer)
        let animated = layerTree(layer).filter { !($0.animationKeys()?.isEmpty ?? true) }
        XCTAssertFalse(animated.isEmpty)
    }

    func testAHostedLayerMovesBetweenTwoHostsInEitherUpdateOrder() throws {
        let doc = try document("""
        state shows = false
        ZStack {
            if shows { Media("orbit:gift").frame(width: 20, height: 20).id("gift") }
        }
        """)
        let shared = BadgePlayer()
        let layers: LoomHostedLayerFactory = { $0.style.image == "orbit:gift" ? shared : nil }
        let back = LoomLayerHost(document: doc, initialState: ["shows": .bool(true)], size: CGSize(width: 40, height: 40), layers: layers, scale: 2)
        let front = LoomLayerHost(document: doc, size: CGSize(width: 40, height: 40), layers: layers, scale: 2)
        let backSlot = try XCTUnwrap(back.element(id: "gift")?.renderObject as? CALayer)
        XCTAssertTrue(shared.layer.superlayer === backSlot)
        for (shown, hidden) in [(front, back), (back, front)] {
            shown.set("shows", .bool(true))
            hidden.set("shows", .bool(false))
            front.updateNow()
            back.updateNow()
            let slot = try XCTUnwrap(shown.element(id: "gift")?.renderObject as? CALayer)
            XCTAssertTrue(shared.layer.superlayer === slot, "the host that lets go after the other adopted it leaves the layer where it is")
        }
    }

    func testClickingAToggleRunsItsHandlers() throws {
        let host = LoomLayerHost(document: try document("""
        state on = false
        state seen = false
        state taps = 0
        VStack(spacing: 0) {
            Toggle(value: on).onChange { seen = newValue }.id("plain")
            Toggle(isOn: $on).onTap { taps += 1 }.id("bound")
        }
        """), size: CGSize(width: 100, height: 100))
        func click(_ id: String) throws -> Bool {
            let frame = host.frame(of: try XCTUnwrap(host.element(id: id)))
            return host.click(at: CGPoint(x: frame.midX, y: frame.midY))
        }
        XCTAssertTrue(try click("plain"))
        XCTAssertEqual(host.value(of: "seen"), .bool(true))
        XCTAssertTrue(try click("bound"))
        XCTAssertEqual(host.value(of: "on"), .bool(true))
        XCTAssertEqual(host.value(of: "taps")?.asDouble, 1)
    }
}

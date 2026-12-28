@testable import LoomDesktop
@testable @_spi(PixelProof) import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class LayerStageTests: LayerWindowTestCase {
    override func setUp() {
        super.setUp()
        HeldClock.catchUp()
    }

    private func show(_ view: LoomHostView) throws {
        try openWindow("Layers", with: view)
        draw()
    }

    private func draw() { stageFrames(size, 2, step: 0.5) }

    func testALayerUnderTheViewsInsideIsDrawnUnderThem() throws {
        let host = LoomHostView(frame: CGRect(origin: .zero, size: size)), photo = LoomHostView(frame: CGRect(x: 100, y: 50, width: 80, height: 60))
        photo.backgroundColor = .loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)
        host.addSubview(photo)
        let ground = SimpleLayer(frame: host.bounds), badge = SimpleLayer(frame: CGRect(x: 110, y: 60, width: 10, height: 10))
        ground.backgroundColor = .loomSRGB(red: 0, green: 0, blue: 0, alpha: 0.9)
        badge.backgroundColor = .loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
        host.layer?.insertSublayer(ground, at: 0)
        host.layer?.addSublayer(badge)
        try show(host)
        let widths = shown("width").compactMap { $0["width"]?.asDouble }.filter { [400, 80, 10].contains($0) }
        XCTAssertEqual(widths.suffix(3), [400, 80, 10])
    }

    private func hosted(_ layer: SimpleLayer) throws {
        let view = LoomLayerView(layer)
        view.frame = CGRect(x: 100, y: 50, width: layer.bounds.width, height: layer.bounds.height)
        try show(view)
    }

    private func page(_ source: String, layers: @escaping LoomHostedLayerFactory) throws -> LoomView {
        let page = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        page.hostedLayers = layers
        return page
    }

    private let red = LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)

    func testArtworkImageDrawsOneNamedElementOnItsOwn() throws {
        let source = ##"VStack(spacing: 0) { VStack { Rect().fill("#ff0000").frame(width: 20, height: 10).id("hidden") }.opacity(0); Rect().fill("#ff0000").frame(width: 20, height: 10).offset(x: 6, y: 3).id("moved") }"##
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 40, height: 40), trust: .app)
        try show(view)
        for id in ["hidden", "moved"] {
            let image = try XCTUnwrap(view.artworkImage(source: id, scale: 2))
            XCTAssertEqual([image.width, image.height], [40, 20], id)
            for start in [0, image.pixels.count - 4] {
                XCTAssertEqual(Array(image.pixels[start ..< start + 4]), [0, 0, 255, 255], id)
            }
        }
        XCTAssertNil(view.artworkImage(source: "missing", scale: 2))
        XCTAssertNil(view.artworkImage(source: "hidden", scale: 0))
    }

    func testAGradientAndAShapeAreDrawnAsPictures() throws {
        let parent = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        let gradient = LoomEffects.gradientLayer(scale: 1), shape = LoomEffects.shapeLayer(scale: 1)
        gradient.frame = CGRect(x: 0, y: 0, width: 50, height: 20)
        gradient.colors = [red, .white]
        shape.frame = CGRect(x: 10, y: 30, width: 40, height: 40)
        shape.path = LoomEffects.ellipsesPath([CGRect(x: 0, y: 0, width: 40, height: 40)])
        parent.addSublayer(gradient)
        parent.addSublayer(shape)
        try hosted(parent)
        XCTAssertEqual(shown("picture").map { $0["pictureWidth"] }, [.double(50), .double(40)])
        XCTAssertEqual(shown("picture").map { $0["x"] }, [.double(100), .double(110)])
        shape.path = nil
        draw()
        XCTAssertEqual(shown("picture").count, 1)
    }

    func testAMaskedLayerIsDrawnAsOnePictureOfWhatTheMaskLeaves() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 80, height: 80)), child = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 80, height: 80)), mask = LoomEffects.shapeLayer(scale: 1)
        child.backgroundColor = red
        layer.addSublayer(child)
        mask.path = LoomEffects.ellipsesPath([CGRect(x: 20, y: 30, width: 40, height: 20)])
        layer.mask = mask
        try hosted(layer)
        let drawn = shown("picture")
        XCTAssertEqual(drawn.count, 1)
        XCTAssertEqual(drawn.first?["x"], .double(120))
        XCTAssertEqual(drawn.first?["y"], .double(80))
        XCTAssertEqual(drawn.first?["pictureWidth"], .double(40))
        XCTAssertTrue(shown("fill").isEmpty)
    }

    func testABorderIsDrawnOverTheLayer() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 60, height: 40))
        layer.backgroundColor = red
        layer.borderWidth = 2
        layer.borderColor = .white
        try hosted(layer)
        XCTAssertEqual(shown("fill").count, 1)
        XCTAssertEqual(shown("picture").map { $0["pictureWidth"] }, [.double(60)])
        layer.borderWidth = 0
        draw()
        XCTAssertTrue(shown("picture").isEmpty)
    }

    func testAMenuPanelIsDrawnWithItsShadowAndItsRim() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        func colors(rim: Bool, shadow: LoomMenuPanel.Shadow?) throws -> [[UInt8]] {
            let content = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
            content.backgroundColor = red
            let panel = LoomMenuPanel(content: content, backdrop: .veil, dark: false, fill: .white, cornerRadius: 12, rim: rim, shadow: shadow)
            panel.frame.origin = CGPoint(x: 60, y: 60)
            try show(panel)
            let image = try XCTUnwrap(stage.screen.picture(of: try XCTUnwrap(stage.screen.runtime.root), scale: 1))
            return [(160, 110), (160, 60), (160, 164), (60, 60), (20, 20)].map { x, y in Array(image.pixels[(y * image.bytesPerRow + x * 4)...].prefix(4)) }
        }
        let clear: [UInt8] = [0, 0, 0, 0], fill: [UInt8] = [0, 0, 255, 255]
        XCTAssertEqual(try colors(rim: false, shadow: nil), [fill, fill, clear, clear, clear])
        let drawn = try colors(rim: true, shadow: .menu)
        XCTAssertEqual([drawn[0], drawn[4]], [fill, clear])
        XCTAssertGreaterThan(drawn[1][0], 90, "the rim lightens the edge")
        XCTAssertGreaterThan(drawn[2][3], 10, "the shadow lies below the panel")
        XCTAssertGreaterThan(drawn[3][3], 0, "the corner shows the shadow")
        XCTAssertEqual(drawn[3][2], 0, "the corner doesn't show the content")
    }

    func testAGrowingMenuPanelIsDrawnSmallerWithRounderCorners() throws {
        let content = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 100)), clock = LoomHostMotion.now, start = LoomHostClock.now
        var time = 0.0
        LoomHostMotion.now = { start + time }
        defer { LoomHostMotion.now = clock }
        content.backgroundColor = red
        let panel = LoomMenuPanel(content: content, backdrop: .veil, dark: false, fill: .white, cornerRadius: 9)
        panel.frame.origin = CGPoint(x: 60, y: 60)
        try show(panel)
        panel.animateShow(anchor: .zero)
        for next in [0.03, 0.1, 0.2, 0.4] {
            time = next
            draw()
            let shape = LoomMenuBubble.frame(at: start + time - start, restingRadius: 9, size: panel.bounds.size), scale = Double(shape?.scale ?? 1), radius = Double(shape?.radius ?? 9)
            let top = 160 - 100 * scale, pictures = shown("picture")
            let expected: [[String: Double]] = [["x": 60, "y": top, "clipWidth": 200 * scale, "clipHeight": 100 * scale, "scaleX": scale, "scaleY": scale, "radius": radius * scale, "opacity": panel.shownOpacity],
                                                ["x": 60 - 0.5 * scale, "y": top - 0.5 * scale, "pictureWidth": 201 * scale, "pictureHeight": 101 * scale]]
            for (record, numbers) in zip([shown("fill").last, pictures.last], expected) {
                for (key, number) in numbers { XCTAssertEqual(try XCTUnwrap(record?[key]?.asDouble), number, accuracy: 1e-6, "\(key) at \(time)") }
            }
            let shadow = try [pictures[0]["x"], pictures[2]["x"], pictures[2]["pictureWidth"]].map { try XCTUnwrap($0?.asDouble) }
            XCTAssertEqual(shadow.reduce(0, +), 120 + 200 * scale, accuracy: 1, "the shadow at \(time)")
        }
    }

    func testThePiecesOfAMenuShadowMeetWithoutALine() throws {
        let screen = SimpleLayer.screenScale
        defer { SimpleLayer.screenScale = screen }
        for (scale, zoom) in [1, 1.25, 1.5, 2, 3.75].flatMap({ scale in [1, 0.985].map { (scale, $0) } }) as [(CGFloat, CGFloat)] {
            SimpleLayer.screenScale = scale
            let shadow = LoomMenuShadowLayer(radius: 8, opacity: 0.32), host = LoomHostView(frame: CGRect(origin: .zero, size: size))
            shadow.update(roundedRect: CGRect(x: 90.3, y: 89.4, width: 220, height: 120), cornerRadius: 12)
            shadow.setAffineTransform(LoomTransform(scaleX: zoom, y: zoom))
            host.backgroundColor = .white
            host.layer?.addSublayer(shadow)
            try show(host)
            frame(Float(size.width), Float(size.height), Float(scale), LoomHostClock.now)
            let painted = try XCTUnwrap(stage.screen.picture(of: try XCTUnwrap(stage.screen.runtime.root), scale: scale)), card = try captured(at: Double(scale)), pieces = shown("picture")
            for (pixels, name) in [(card.rgba, "graphics card"), (painted.pixels, "painter")] {
                func line(_ key: String, _ near: Int, _ far: Int, _ at: (Int) -> Int) throws -> Set<UInt8> {
                    let ends = try [near, far].map { Int(try XCTUnwrap(pieces[$0][key]?.asDouble) * Double(scale)) }
                    return Set((ends[0] - 1...ends[1] + 1).map { pixels[at($0) * 4] })
                }
                let across = try line("x", 1, 2) { Int(85 * scale) * card.width + $0 }, down = try line("y", 3, 5) { $0 * card.width + Int(86 * scale) }
                for shades in [across, down] { XCTAssertTrue(shades.count == 1 && !shades.contains(255), "\(name): \(shades.sorted()) at \(scale)x, \(zoom) of the size") }
            }
        }
    }

    func testHardEdgesLieWhereGpuiPutsTheEdgesOfOtherLayers() throws {
        let screen = SimpleLayer.screenScale
        defer { SimpleLayer.screenScale = screen }
        for scale in [1, 1.25, 1.5, 2, 3.75] as [CGFloat] {
            SimpleLayer.screenScale = scale
            let place = CGRect(x: 40.5 / scale, y: 30.5 / scale, width: 60 / scale, height: 50 / scale), host = LoomHostView(frame: CGRect(origin: .zero, size: size))
            let covered = SimpleLayer(frame: place), hard = SimpleLayer(frame: place)
            (host.backgroundColor, covered.backgroundColor, hard.backgroundColor, hard.edgeAntialiasingMask) = (.white, red, .white, [])
            for layer in [covered, hard] { host.layer?.addSublayer(layer) }
            try show(host)
            XCTAssertEqual(Set(try captured(at: Double(scale)).rgba), [255], "\(scale)x")
        }
    }

    func testAFlippedLayerPlacesItsSublayersFromTheBottom() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 60, height: 60)), child = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 60, height: 10))
        child.backgroundColor = red
        layer.addSublayer(child)
        try hosted(layer)
        XCTAssertEqual(shown("fill").last?["y"], .double(50))
        layer.isGeometryFlipped = true
        draw()
        XCTAssertEqual(shown("fill").last?["y"], .double(100))
    }

    func testAPressAndADragMoveAZoomedPicture() throws {
        let content = LoomHostView(frame: .zero), zoom = LoomMagnifyView(content, contentSize: CGSize(width: 100, height: 100))
        var released = 0
        zoom.onRelease = { _ in released += 1 }
        zoom.maxMagnify = 8
        zoom.frame = CGRect(x: 100, y: 50, width: 200, height: 200)
        try show(zoom)
        zoom.add(magnify: 3, for: CGPoint(x: 100, y: 100))
        let before = content.frame.origin
        XCTAssertTrue(stage.takesMouse(1, CGPoint(x: 200, y: 150), button: 0))
        XCTAssertTrue(stage.takesMouse(0, CGPoint(x: 230, y: 140), button: 1))
        XCTAssertTrue(stage.takesMouse(2, CGPoint(x: 230, y: 140), button: 0))
        XCTAssertEqual(content.frame.minX, before.x + 30, accuracy: 1)
        XCTAssertEqual(content.frame.minY, before.y - 10, accuracy: 1)
        XCTAssertEqual(released, 1)
    }

    private func picture() throws -> (zoom: LoomMagnifyView, content: LoomHostView) {
        let content = LoomHostView(frame: .zero), zoom = LoomMagnifyView(content, contentSize: CGSize(width: 100, height: 100))
        zoom.frame = CGRect(x: 100, y: 50, width: 200, height: 200)
        try show(zoom)
        return (zoom, content)
    }

    func testTwoFingersMoveAZoomedPictureTheWayTheyMoveAPage() throws {
        let page = LoomView(document: try LoomCompiler.compile("ScrollView { Rect().frame(height: 900) }.fillWidth().fillHeight().id(\"page\")"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        try show(page)
        scroll(200, 150, 0, -20, true)
        XCTAssertEqual(page.element(id: "page")?.scrollOffset.y, 20)
        let (zoom, content) = try picture()
        zoom.add(magnify: 3, for: CGPoint(x: 100, y: 100))
        let before = content.frame.origin
        scroll(200, 150, 0, -20, true)
        XCTAssertEqual(content.frame.origin, CGPoint(x: before.x, y: before.y - 20))
        scroll(200, 150, 15, 30, true)
        XCTAssertEqual(content.frame.origin, CGPoint(x: before.x + 15, y: before.y + 10))
    }

    func testCtrlAndTheWheelZoomAPictureAroundThePointer() throws {
        let (zoom, content) = try picture(), notch = Float(Screen.wheelNotchLines * Screen.wheelLineHeight)
        scroll(200, 150, 0, notch, false, modifiers: 18)
        XCTAssertEqual(zoom.magnify, exp(0.15), accuracy: 1e-6)
        scroll(200, 150, 0, -notch, false, modifiers: 18)
        XCTAssertEqual(zoom.magnify, 1)
        for _ in 0..<8 { scroll(200, 150, 0, notch / 8, false, modifiers: 18) }
        XCTAssertEqual(zoom.magnify, exp(0.15), accuracy: 1e-6)
        scroll(200, 150, 0, -notch, false, modifiers: 18)
        XCTAssertEqual(zoom.magnify, 1)
        scroll(200, 150, 0, 800, false, modifiers: 18)
        XCTAssertEqual(zoom.magnify, exp(0.15), accuracy: 1e-6)
        scroll(200, 150, 0, -800, false, modifiers: 18)
        XCTAssertEqual(zoom.magnify, 1)
        scroll(200, 150, 0, -10, true, modifiers: 18)
        XCTAssertEqual(zoom.magnify, exp(0.1), accuracy: 1e-6)
        zoom.add(magnify: 3, for: CGPoint(x: 100, y: 100))
        let before = content.frame
        scroll(240, 110, 0, notch, false, modifiers: 18)
        XCTAssertGreaterThan(content.frame.width, before.width)
        XCTAssertEqual((140 - content.frame.minX) / content.frame.width, (140 - before.minX) / before.width, accuracy: 0.01)
        XCTAssertEqual((60 - content.frame.minY) / content.frame.height, (60 - before.minY) / before.height, accuracy: 0.01)
    }

    func testTheWheelMovesOnlyAZoomedPicture() throws {
        let (zoom, content) = try picture(), rest = content.frame
        scroll(200, 150, 0, -20, false, modifiers: 0)
        XCTAssertEqual(content.frame, rest)
        zoom.add(magnify: 3, for: CGPoint(x: 100, y: 100))
        let before = content.frame.origin
        scroll(200, 150, 0, -20, false, modifiers: 0)
        XCTAssertEqual(content.frame.origin, CGPoint(x: before.x, y: before.y - 20))
        scroll(20, 20, 0, -20, false, modifiers: 0)
        XCTAssertEqual(content.frame.origin, CGPoint(x: before.x, y: before.y - 20))
    }

    func testAPictureInAPageTakesTheWheelOnlyWithCtrl() throws {
        let content = LoomHostView(frame: .zero), zoom = LoomMagnifyView(content, contentSize: CGSize(width: 100, height: 100))
        let source = "ScrollView { VStack(spacing: 0) { Media(\"picture\").fillWidth().frame(height: 200); Rect().frame(height: 900) } }.fillWidth().fillHeight().id(\"page\")"
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        view.media = { _, _ in LoomViewSlot(zoom) }
        try show(view)
        let page = try XCTUnwrap(view.element(id: "page")), notch = Float(Screen.wheelNotchLines * Screen.wheelLineHeight)
        scroll(200, 100, 0, -notch, false, modifiers: 0)
        XCTAssertEqual(page.scrollOffset.y, 120)
        XCTAssertEqual(zoom.magnify, 1)
        scroll(200, 100, 0, notch, false, modifiers: 18)
        XCTAssertEqual(page.scrollOffset.y, 120)
        XCTAssertEqual(zoom.magnify, exp(0.15), accuracy: 1e-6)
    }

    func testAnOpenMenuKeepsTheWheelFromAPicture() throws {
        let (zoom, _) = try picture()
        let menu = try makeMenu([LoomMenuEntry(title: "One")])
        defer { menu.close() }
        menu.show(event: stage.pointerEvent(at: CGPoint(x: 10, y: 10), like: nil), from: zoom)
        XCTAssertFalse(menu.isClosed)
        for precise in [false, true] { scroll(200, 150, 0, 40, precise, modifiers: 18) }
        XCTAssertEqual(zoom.magnify, 1)
    }

    func testAMonitorHearsTheKeysHeldWithAStepAndANotch() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        try show(view)
        window.makeFirstResponder(view)
        var heard: [LoomModifierFlags] = [], inverted: [Bool] = []
        let monitor = LoomPortableInput.shared.monitor([.scroll]) {
            heard.append($0.eventModifiers)
            inverted.append($0.isDirectionInvertedFromDevice)
            return true
        }
        defer { monitor.cancel() }
        scroll(200, 150, 0, -40, false, modifiers: 5)
        scroll(200, 150, 0, -3, true, modifiers: 18)
        XCTAssertEqual(heard, [[.shift, .option], Screen.flags(18)])
        XCTAssertEqual(inverted, [false, true])
    }

    private func captured(at scale: Double = 1, frame: ((Double) -> Void)? = nil) throws -> TestPNG.Picture { try XCTUnwrap(TestPNG.decode(captureData(size, scale, frame: frame))) }

    private func colors(_ points: [(Int, Int)], at scale: Double = 1, frame: ((Double) -> Void)? = nil) throws -> [String] {
        let picture = try captured(at: scale, frame: frame)
        return points.map { x, y in
            let color = picture.rgb(Int(Double(x) * scale), Int(Double(y) * scale))
            return ["255 255 255": "clear", "255 0 0": "red", "0 255 0": "green", "0 0 255": "blue"]["\(color.r) \(color.g) \(color.b)"] ?? "\(color)"
        }
    }

    private let under = [0.2, 0.6, 0.8], over = [0.6, 0.4, 0.2]

    private var mixes: [String] { shown("blend").compactMap { $0["blend"]?.asString } }

    private func solid(_ channels: [Double]) -> LoomColor { LoomColor.loomSRGB(red: channels[0], green: channels[1], blue: channels[2], alpha: 1) }

    private func mixed(_ under: [Double], _ over: [Double], _ filter: String?, _ alpha: Double = 1) -> [Double] {
        zip(under, over).map { b, s in
            switch filter {
            case "overlayBlendMode": return b + ((b <= 0.5 ? 2 * b * s : 1 - 2 * (1 - b) * (1 - s)) - b) * alpha
            case "softLightBlendMode": return b + ((1 - 2 * s) * b * b + 2 * b * s - b) * alpha
            case "plusL": return min(1, b + alpha * s)
            default: return b + (s - b) * alpha
            }
        }
    }

    private func check(_ picture: TestPNG.Picture, _ point: (Int, Int), is expected: [Double], _ message: String, file: StaticString = #filePath, line: UInt = #line) {
        let color = picture.rgb(point.0, point.1)
        for (drawn, channel) in zip([color.r, color.g, color.b], expected) {
            XCTAssertEqual(Double(drawn), channel * 255, accuracy: 1.5, "\(message): \(color) for \(expected.map { Int(($0 * 255).rounded()) })", file: file, line: line)
        }
    }

    private func backed(_ layer: SimpleLayer) throws {
        let back = LoomHostView(frame: CGRect(origin: .zero, size: size)), view = LoomLayerView(layer)
        back.backgroundColor = solid(under)
        view.frame = CGRect(x: 100, y: 50, width: layer.bounds.width, height: layer.bounds.height)
        back.addSubview(view)
        try show(back)
    }

    private func swatch(_ x: CGFloat, _ filter: String?, opacity: Float = 1) -> SimpleLayer {
        let layer = SimpleLayer(frame: CGRect(x: x, y: 0, width: 20, height: 20))
        layer.backgroundColor = solid(over)
        layer.opacity = opacity
        layer.compositingFilter = filter
        return layer
    }

    func testAHostedLayerIsMixedByItsCompositingFilter() throws {
        let filters = ["overlayBlendMode", "softLightBlendMode", "plusL", nil, "nonsenseBlendMode", "overlay"]
        let root = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 200, height: 60))
        let layers = filters.enumerated().map { swatch(CGFloat($0.offset) * 30, $0.element) }
        let faded = filters.enumerated().map { swatch(CGFloat($0.offset) * 30, $0.element, opacity: 0.5) }
        for layer in faded { layer.frame.origin.y = 30 }
        (layers + faded).forEach { root.addSublayer($0) }
        try backed(root)
        var picture = try captured()
        for (index, filter) in filters.enumerated() {
            let drawnAs = index < 3 ? filter : nil
            check(picture, (110 + index * 30, 60), is: mixed(under, over, drawnAs), filter ?? "no filter")
            check(picture, (110 + index * 30, 90), is: mixed(under, over, drawnAs, 0.5), "\(filter ?? "no filter") at half opacity")
        }
        XCTAssertEqual(mixes, ["overlayBlendMode", "softLightBlendMode", "plusL", "overlayBlendMode", "softLightBlendMode", "plusL"])
        layers.first?.compositingFilter = nil
        draw()
        picture = try captured()
        check(picture, (110, 60), is: over, "the filter is gone")
        XCTAssertEqual(mixes.count, 5)
    }

    func testAPatternInADocumentIsMixedWithWhatTheDocumentDrewUnderIt() throws {
        let black = try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: (0 ..< 4).flatMap { _ in [0, 0, 0, 255] as [UInt8] }))
        let film = LoomHostedArtwork(), pattern = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 80))
        let spots = ["overlayBlendMode", nil].enumerated().map { index, filter in
            let spot = SimpleLayer(frame: CGRect(x: 10 + index * 40, y: 20, width: 20, height: 20))
            spot.contents = black
            spot.contentsTint = LoomColor.loomSRGB(red: 0, green: 0, blue: 0, alpha: 1)
            spot.compositingFilter = filter
            spot.opacity = 0.6
            pattern.addSublayer(spot)
            return spot
        }
        pattern.masksToBounds = false
        film.layer.addSublayer(pattern)
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#3399cc").frame(width: 400, height: 300)
            Media("film").frame(width: 100, height: 80).margin(leading: 100, top: 50)
        }
        """
        let page = try page(source) { _ in film }
        try show(page)
        XCTAssertTrue(mixes.isEmpty, "the document draws its hosted layer itself")
        let ink = [0.0, 0, 0], picture = try captured()
        check(picture, (120, 80), is: mixed(under, ink, "overlayBlendMode", 0.6), "overlay")
        check(picture, (160, 80), is: mixed(under, ink, nil, 0.6), "no filter")
        check(picture, (135, 80), is: under, "between the spots")
    }

    func testAMixedLayerStaysInsideItsClipAndItsRoundedCorners() throws {
        let root = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 200, height: 80))
        let clip = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 60, height: 60))
        clip.masksToBounds = true
        let inside = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 80, height: 80))
        inside.backgroundColor = solid(over)
        inside.compositingFilter = "plusL"
        clip.addSublayer(inside)
        let round = swatch(100, "plusL")
        round.frame = CGRect(x: 100, y: 0, width: 60, height: 60)
        round.cornerRadius = 30
        let holder = SimpleLayer(frame: CGRect(x: 170, y: 0, width: 30, height: 30))
        (holder.masksToBounds, holder.cornerRadius) = (true, 15)
        holder.addSublayer(swatch(0, "plusL"))
        holder.sublayers?.first?.frame = CGRect(x: 0, y: 0, width: 30, height: 30)
        root.addSublayer(clip)
        root.addSublayer(round)
        root.addSublayer(holder)
        try backed(root)
        let picture = try captured()
        check(picture, (130, 80), is: mixed(under, over, "plusL"), "inside the clip")
        check(picture, (170, 80), is: under, "beside the clip")
        check(picture, (130, 120), is: under, "below the clip")
        check(picture, (230, 80), is: mixed(under, over, "plusL"), "inside the corners")
        check(picture, (202, 52), is: under, "a rounded corner")
        check(picture, (285, 65), is: mixed(under, over, "plusL"), "inside a rounded parent")
        check(picture, (271, 51), is: under, "a corner of the parent")
    }

    func testALayerThatDrawsInPiecesIsMixedAsOnePicture() throws {
        let second = [0.2, 0.2, 0.6], root = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 200, height: 40))
        let parent = swatch(0, "plusL"), child = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 20))
        child.backgroundColor = solid(second)
        parent.addSublayer(child)
        let framed = swatch(40, "plusL")
        (framed.borderWidth, framed.borderColor) = (4, solid(second))
        let painted = swatch(80, "plusL")
        painted.magnificationFilter = .nearest
        painted.contents = try XCTUnwrap(LoomPixelImage(width: 2, height: 1, bytesPerRow: 8, pixels: [153, 51, 51, 255, 0, 0, 0, 0]))
        let cut = swatch(120, "plusL"), mask = LoomEffects.shapeLayer(scale: 1)
        mask.path = LoomEffects.ellipsesPath([CGRect(x: 0, y: 0, width: 20, height: 20)])
        cut.mask = mask
        let revealed = swatch(160, "plusL"), window = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 20))
        (window.name, window.backgroundColor, window.cornerRadius) = (LoomKeyframeMirrorSampling.maskName, .black, 5)
        revealed.mask = window
        for layer in [parent, framed, painted, cut, revealed] { root.addSublayer(layer) }
        try backed(root)
        let picture = try captured()
        check(picture, (105, 60), is: mixed(under, second, "plusL"), "a sublayer")
        check(picture, (115, 60), is: mixed(under, over, "plusL"), "the layer beside its sublayer")
        check(picture, (142, 60), is: mixed(under, second, "plusL"), "a border")
        check(picture, (150, 60), is: mixed(under, over, "plusL"), "inside the border")
        check(picture, (184, 60), is: mixed(under, second, "plusL"), "a picture over a fill")
        check(picture, (196, 60), is: mixed(under, over, "plusL"), "the fill beside the picture")
        check(picture, (230, 60), is: mixed(under, over, "plusL"), "a masked layer")
        check(picture, (221, 51), is: under, "outside the mask")
        check(picture, (265, 60), is: mixed(under, over, "plusL"), "a revealed layer")
        check(picture, (260, 50), is: under, "outside the corner of the reveal")
        check(picture, (275, 60), is: under, "outside the reveal")
    }

    func testAHostedPatternUnderARoundedCardStillSeesWhatIsBelowTheCard() throws {
        let film = LoomHostedArtwork(), tile = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 80))
        (tile.backgroundColor, tile.compositingFilter) = (solid(over), "plusL")
        film.layer.addSublayer(tile)
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#3399cc").frame(width: 400, height: 300)
            ZStack { Media("film").frame(width: 100, height: 80) }.cornerRadius(30).clip().margin(leading: 100, top: 50)
        }
        """
        let page = try page(source) { _ in film }
        try show(page)
        let picture = try captured()
        check(picture, (150, 90), is: mixed(under, over, "plusL"), "inside the card")
        check(picture, (102, 52), is: under, "a rounded corner of the card")
    }

    func testAMixedLayerOverNothingKeepsItsOwnColor() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let back = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 100)), layer = swatch(0, "overlayBlendMode", opacity: 0.5)
        layer.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        let half = LoomHostView(frame: CGRect(x: 100, y: 50, width: 40, height: 40)), view = LoomLayerView(layer)
        half.backgroundColor = solid(under)
        view.frame = CGRect(x: 100, y: 50, width: 80, height: 40)
        back.addSubview(half)
        back.addSubview(view)
        try show(back)
        let image = try XCTUnwrap(stage.screen.picture(of: try XCTUnwrap(stage.screen.runtime.root), scale: 1))
        func check(_ x: Int, _ expected: [Double], _ alpha: Double, _ message: String) {
            let drawn = image.pixels[(70 * image.bytesPerRow + x * 4)...].prefix(4).map(Double.init)
            for (value, channel) in zip(drawn, [expected[2], expected[1], expected[0], 1]) {
                XCTAssertEqual(value, channel * alpha * 255, accuracy: 1.5, "\(message): \(drawn)")
            }
        }
        check(120, mixed(under, over, "overlayBlendMode", 0.5), 1, "over a color")
        check(160, over, 0.5, "over nothing")
    }

    private func playing(_ target: LoomHostView, _ frames: LoomKeyframes, _ check: (_ pass: (Double) -> Void) throws -> Void) throws {
        try staged { back, pass in
            back.addSubview(target)
            target.applyKeyframes(frames, LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
            try check(pass)
            target.removeKeyframes()
        }
    }

    private func staged(_ check: (_ back: LoomHostView, _ pass: @escaping (Double) -> Void) throws -> Void) throws {
        let drew = Desktop.drawsFrames, clock = LoomHostMotion.now
        var now = max(clock(), LoomHostMotion.latest)
        LoomHostMotion.now = { now }
        Desktop.drawsFrames = true
        defer { (Desktop.drawsFrames, LoomHostMotion.now) = (drew, clock) }
        let back = LoomHostView(frame: CGRect(origin: .zero, size: size))
        back.backgroundColor = .white
        try show(back)
        try check(back) { seconds in
            now += seconds
            self.draw()
        }
    }

    private func still(_ values: [String: Double], inverted: Bool = false) -> LoomKeyframes {
        var frames = LoomKeyframes(values: values.mapValues { [$0, $0] }, duration: 1, repeatCount: 0, autoreverse: false, delay: 0, timing: .named("linear"))
        frames.maskInverted = inverted
        return frames
    }

    private func page() throws -> LoomHostView {
        let page = LoomHostView(frame: CGRect(x: 100, y: 50, width: 200, height: 160))
        page.backgroundColor = red
        page.addSubview(LoomView(document: try LoomCompiler.compile("meta background = \"clear\"\nRect().fill(\"#0000ff\").frame(width: 100, height: 160).id(\"half\")"), context: LoomUIContext(theme: .light, localize: { $0 }),
                                 frame: CGRect(x: 0, y: 0, width: 100, height: 160), trust: .app))
        return page
    }

    func testAnAnimationEndsOnTimeInItsWindowWithoutFrames() throws {
        let own = Desktop.window, layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), start = LoomHostClock.now
        try hosted(layer)
        var ended: (window: HostWindow, finished: Bool, after: Double)?
        let done = expectation(description: "ended")
        layer.apply(.named("linear", 0.1), keyPath: "opacity", from: 0, to: 1) {
            ended = (Desktop.window, $0, LoomHostClock.now - start)
            done.fulfill()
        }
        Desktop.window = HostWindow(id: 7)
        defer { Desktop.window = own }
        wait(for: [done], timeout: 10)
        XCTAssertTrue(ended?.window === own)
        XCTAssertEqual(ended?.finished, true)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(ended).after, 0.099)
    }

    func testAWindowPopsFromItsFirstFrameInItsStage() throws {
        let clock = LoomHostMotion.now, call = LoomPresentedWindow(size: size), content = LoomHostView(frame: .zero)
        var now = max(clock(), LoomHostMotion.latest)
        LoomHostMotion.now = { now }
        defer { LoomHostMotion.now = clock }
        content.backgroundColor = red
        call.fill(with: content)
        (window, stage) = (call, try DesktopStage(call, title: "Call"))
        stage.show()
        func drawn(after seconds: Double) -> [Double]? {
            now += seconds
            frame(Float(size.width), Float(size.height), 1, LoomHostClock.now)
            return shown("fill").first.map { view in ["opacity", "width", "height", "left", "top"].compactMap { view[$0]?.asDouble } }
        }
        func assertDrawn(after seconds: Double, opacity: Double, scale: Double, line: UInt = #line) {
            let view = drawn(after: seconds) ?? []
            XCTAssertEqual(view.count, 5, line: line)
            for (value, expected) in zip(view, [opacity, 400 * scale, 300 * scale, 200 - 200 * scale, 150 - 150 * scale]) { XCTAssertEqual(value, expected, accuracy: 0.01, line: line) }
        }
        LoomWindowPop.show(call, content: content)
        XCTAssertNil(drawn(after: 5), "the first frame shows the start of the motion, however long the window took to open")
        assertDrawn(after: 0.1, opacity: 0.8024, scale: 1 + 0.04 * 0.76823)
        assertDrawn(after: 0.201, opacity: 1, scale: 1)
        LoomWindowPop.hide(call, content: content)
        assertDrawn(after: 0.15, opacity: 1 - 0.8024, scale: 1.02)
        XCTAssertNil(drawn(after: 0.151))
    }

    func testAHostedLayerLiesAtThePlaceOfItsElement() throws {
        let source = """
        state shift = 0
        ZStack(alignment: .topLeading) {
            Rect().fill("#ffffff").frame(width: 400, height: 300)
            ZStack(alignment: .topLeading) {
                Media("film").frame(width: 100, height: 80)
                Rect().fill("#00ff00").frame(width: 20, height: 20).margin(leading: 40, top: 30)
            }.cornerRadius(30).clip().margin(leading: 100 + shift, top: 50)
        }
        """
        let film = LoomHostedArtwork(), page = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        film.layer.backgroundColor = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
        page.hostedLayers = { $0.kind == .media ? film : nil }
        try show(page)
        XCTAssertEqual(try colors([(125, 65), (150, 90), (102, 52), (198, 128)]), ["blue", "green", "clear", "clear"])
        film.layer.backgroundColor = red
        draw()
        XCTAssertEqual(try colors([(125, 65), (150, 90)]), ["red", "green"])
        page.runtime.set("shift", .int(150))
        page.updateNow()
        draw()
        XCTAssertEqual(try colors([(125, 65), (275, 65), (300, 90)]), ["clear", "red", "green"])
        page.hostedLayers = nil
        draw()
        XCTAssertEqual(try colors([(300, 90)]), ["green"])
    }

    func testAFilmIsCutByTheCornersOfItsPlayer() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ffffff").frame(width: 400, height: 300)
            Media("film").frame(width: 100, height: 80).margin(leading: 100, top: 50)
            Rect().fill("#00ff00").frame(width: 20, height: 20).margin(leading: 140, top: 80)
        }
        """
        let film = LoomHostedArtwork(), page = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        let player = SimpleLayer(), picture = SimpleLayer(), bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
        (player.frame, picture.frame) = (bounds, bounds)
        picture.backgroundColor = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
        player.addSublayer(picture)
        film.layer.addSublayer(player)
        page.hostedLayers = { $0.kind == .media ? film : nil }
        try show(page)
        let corners = [(102, 52), (197, 52), (102, 127), (197, 127)], inside = [(150, 90), (125, 65)]
        XCTAssertEqual(try colors(corners + inside), ["blue", "blue", "blue", "blue", "green", "blue"])
        let mask = LoomEffects.shapeLayer(scale: 1)
        mask.frame = bounds
        mask.path = LoomImageOptions(topLeft: 30, topRight: 0, bottomLeft: 12, bottomRight: 30).cornerPath(in: bounds)
        player.mask = mask
        draw()
        XCTAssertEqual(try colors(corners + inside), ["clear", "blue", "clear", "clear", "green", "blue"])
        XCTAssertEqual(try colors([(106, 56), (108, 121)]), ["clear", "blue"])
        (player.mask, player.cornerRadius, player.masksToBounds) = (nil, 30, true)
        draw()
        XCTAssertEqual(try colors(corners + inside), ["clear", "clear", "clear", "clear", "green", "blue"])
        player.masksToBounds = false
        draw()
        XCTAssertEqual(try colors(corners), ["blue", "blue", "blue", "blue"])
    }

    private func wrong(_ center: (x: Int, y: Int)) throws -> [String] {
        let picture = try captured()
        return stride(from: 2, to: Int(size.width), by: 4).flatMap { x in
            stride(from: 2, to: Int(size.height), by: 4).compactMap { y in
                let distance = hypot(Double(x - center.x) + 0.5, Double(y - center.y) + 0.5), color = picture.rgb(x, y), drawn = color.g < 128
                return abs(distance - 50) < 2 || drawn == (distance < 50) ? nil : "\(x),\(y)"
            }
        }
    }

    private let edges = [(-20, 150), (15, 150), (40, 150), (420, 150), (385, 150), (360, 150), (200, -20), (200, 15), (200, 40), (200, 320), (200, 285), (200, 260), (20, 20), (385, 285)]

    private func stays(_ view: LoomHostView, _ name: String, isPicture: Bool = false, move: (CGPoint) -> Void) throws {
        move(CGPoint(x: 150, y: 100))
        try show(view)
        XCTAssertEqual(try wrong((200, 150)), [], name)
        for (x, y) in edges {
            move(CGPoint(x: x - 50, y: y - 50))
            if isPicture { try show(view) } else { draw() }
            XCTAssertEqual(try wrong((x, y)), [], "\(name) at \(x),\(y)")
        }
    }

    private func redPicture() throws -> LoomPixelImage {
        try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: (0 ..< 4).flatMap { _ in [255, 0, 0, 255] as [UInt8] }))
    }

    func testACircleOfLayersStaysRoundAtTheEdgeOfTheWindow() throws {
        for (masks, isPicture) in [(true, false), (false, false), (true, true)] {
            let root = SimpleLayer(frame: CGRect(origin: .zero, size: size)), circle = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), picture = SimpleLayer(frame: circle.bounds)
            (circle.cornerRadius, circle.masksToBounds) = (50, masks)
            if isPicture { picture.contents = try redPicture() } else { (masks ? picture : circle).backgroundColor = red }
            circle.addSublayer(picture)
            root.addSublayer(circle)
            let view = LoomLayerView(root)
            view.frame = CGRect(origin: .zero, size: size)
            try stays(view, isPicture ? "picture" : masks ? "clip" : "fill", isPicture: isPicture) { circle.frame.origin = $0 }
        }
    }

    func testACircleOfViewsStaysRoundAtTheEdgeOfTheWindow() throws {
        for masks in [true, false] {
            let page = LoomHostView(frame: CGRect(origin: .zero, size: size)), circle = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), child = LoomHostView(frame: circle.bounds)
            (circle.cornerRadius, circle.masksToBounds) = (50, masks)
            (masks ? child : circle).backgroundColor = red
            circle.addSubview(child)
            page.addSubview(circle)
            try stays(page, masks ? "clip" : "fill") { circle.frame.origin = $0 }
        }
    }

    func testAFilmInADocumentStaysRoundAtTheEdgeOfTheWindow() throws {
        for (clip, name, isPicture) in [(".cornerRadius(50).clip()", "clip of the document", false), ("", "clip of the player", false), (".cornerRadius(50).clip()", "picture in the document", true), ("", "picture in the player", true)] {
            let source = """
            state x = 150
            state y = 100
            on move(left, top) { x = left y = top }
            ZStack(alignment: .topLeading) { ZStack { Media("film").frame(width: 100, height: 100) }.frame(width: 100, height: 100)\(clip).offset(x: x, y: y) }.frame(width: 400, height: 300, alignment: .topLeading)
            """
            let film = LoomHostedArtwork(), page = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
            let player = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), picture = SimpleLayer(frame: player.bounds)
            if isPicture { picture.contents = try redPicture() } else { picture.backgroundColor = red }
            player.addSublayer(picture)
            if clip.isEmpty { (player.cornerRadius, player.masksToBounds) = (50, true) }
            film.layer.addSublayer(player)
            page.hostedLayers = { $0.kind == .media ? film : nil }
            try stays(page, name, isPicture: isPicture) { page.handle("move", [.double(Double($0.x)), .double(Double($0.y))]) }
        }
    }

    private final class Sized: LoomLayerProvider {
        let layer = SimpleLayer()
        var sizes: [CGSize] = []
        var nativeContent: LoomHostLayer { layer }
        init() { layer.backgroundColor = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1) }
        func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) { sizes.append(size) }
    }

    func testAPageShowsEveryNewPictureOfALayerThatComesAndGoes() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        func picture(_ color: [UInt8]) throws -> LoomPixelImage { try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: (0 ..< 4).flatMap { _ in color })) }
        let (red, blue) = try (picture([0, 0, 255, 255]), picture([255, 0, 0, 255]))
        let turn = { (page: LoomView, _: SimpleLayer) in _ = page.handle("turn", []) }
        let steps: [(name: String, color: String, act: (LoomView, SimpleLayer) -> Void)] = [
            ("before it comes", "green", { _, _ in }), ("it comes", "red", turn), ("a new picture", "blue", { $1.contents = blue }),
            ("the first again", "red", { $1.contents = red }), ("it goes", "green", turn), ("it comes back", "red", turn),
        ]
        for media in ["Media(\"film\")", "Tinted(name: \"film\")"] { for end in steps.indices {
            let film = LoomHostedArtwork(), source = """
            state on = false
            on turn { on = !on }
            ZStack(alignment: .topLeading) {
                Rect().fill("#00ff00").frame(width: 400, height: 300)
                if on { \(media).frame(width: 100, height: 80).margin(leading: 100, top: 50) }
            }.fillWidth().fillHeight()
            """
            let page = LoomView(document: try LoomCompiler.compile(source, prelude: "component Tinted(name) { Media(name) }"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
            film.layer.contents = red
            page.hostedLayers = { $0.kind == .media ? film : nil }
            try show(page)
            var left = steps[...end]
            let shown = try colors([(150, 90), (50, 90)]) { _ in
                while let step = left.popFirst() {
                    step.act(page, film.layer)
                    self.draw()
                }
                self.draw()
            }
            XCTAssertEqual(shown, [steps[end].color, "green"], "\(media), \(steps[end].name)")
        } }
    }

    func testAHostedLayerTakesTheTransformsAroundItOnce() throws {
        let points = [(200, 150), (152, 150), (174, 150), (178, 150), (222, 150), (228, 150), (200, 112), (200, 128), (200, 132), (200, 168), (200, 172)]
        let halved = [true, false, false, true, true, false, false, false, true, true, false]
        let cases: [(own: String, outer: String, shown: [Bool])] = [
            ("", "", points.map { _ in true }),
            (".scale(0.5)", "", halved),
            ("", ".scale(0.5)", halved),
            (".rotation(90)", "", [true, false] + points.dropFirst(2).map { _ in true }),
            (".scale(x: 0.5, y: 1)", ".scale(x: 1, y: 0.5)", halved),
        ]
        for (own, outer, shown) in cases { for isBelow in [false, true] {
            let film = Sized(), source = """
            ZStack(alignment: .topLeading) {
                ZStack { Media("film").frame(width: 100, height: 80)\(own) }.frame(width: 100, height: 80)\(outer).margin(leading: 150, top: 110)
            }.fillWidth().fillHeight()
            """
            let page = try page(source) { _ in film }
            page.updateNow()
            let place = try XCTUnwrap(film.layer.superlayer)
            if isBelow { place.zPosition = -1 }
            try show(page)
            XCTAssertEqual(try colors(points).map { $0 == "blue" }, shown, "\(own)\(outer) \(isBelow)")
            XCTAssertEqual(Set(film.sizes.map { "\($0.width) \($0.height)" }), ["100.0 80.0"], own + outer)
        } }
    }

    func testAScaledHostedLayerIsDrawnWholeAtTheEdgeOfTheWindow() throws {
        let film = Sized(), source = """
        ZStack(alignment: .topLeading) { Media("film").frame(width: 1000, height: 80).scale(0.3).anchor(.topLeading) }.fillWidth().fillHeight()
        """
        let page = try page(source) { _ in film }
        try show(page)
        XCTAssertEqual(try colors([(10, 10), (290, 10), (290, 20), (310, 10), (10, 30)]).map { $0 == "blue" }, [true, true, true, false, false])
    }

    func testARustPageDrawsAPictureLayerOfTheAppAsSwift() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        for (second, isRound, isWhole) in [("film:b", false, true), ("film:b", true, false), ("film:a:tint", false, false)] {
            let source = "component Tinted(name) { Media(name).color(\"text\") }\nZStack(alignment: .topLeading) { Tinted(\"film:a:tint\").frame(width: 48, height: 48).margin(leading: 30, top: 20); Tinted(\"\(second)\").frame(width: 60, height: 40).margin(leading: 120, top: 70); Rect().fill(\"#00ff00\").frame(width: 20, height: 20).margin(leading: 40, top: 30) }.fillWidth().fillHeight()"
            let shown = try [true, false].map { rust in
                RustHostedPage.isOn = rust
                let films = [LoomHostedArtwork(), LoomHostedArtwork()], page = try page(source) { films[$0.frame.width == 48 ? 0 : 1] }
                for film in films {
                    film.layer.contents = try XCTUnwrap(LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [255, 255, 0, 255]))
                    if isRound { (film.layer.cornerRadius, film.layer.masksToBounds) = (12, true) }
                }
                try show(page)
                let initialArtwork: Set<UInt32>
                if isWhole, let screen = page.surface as? Screen { initialArtwork = Set(screen.painter.artworks.values) } else { initialArtwork = [] }
                let red = try redPicture()
                let data = try captureData(size, 1) { step in
                    XCTAssertEqual((page.surface as? Screen)?.drawsRustPage, rust, "\(second) \(isRound) \(step)")
                    if step == 1 { films.forEach { $0.layer.contents = red } }
                    return step < 3
                }
                if rust, isWhole {
                    XCTAssertFalse(initialArtwork.isEmpty, "\(second) \(isRound)")
                    if let screen = page.surface as? Screen { XCTAssertEqual(initialArtwork, Set(screen.painter.artworks.values), "\(second) \(isRound)") }
                }
                return data
            }
            XCTAssertEqual(shown[0], shown[1], "\(second) \(isRound)")
            let picture = try XCTUnwrap(TestPNG.decode(shown[1]))
            XCTAssertEqual([(32, 22), (50, 40), (76, 66), (122, 72), (178, 108), (90, 40)].map { picture.rgb($0, $1).g == 0 }, [!isRound, false, !isRound, !isRound, !isRound, false])
        }
    }

    func testADeclinedPageDrawsInSwiftWithItsHostedViewInPlace() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustPage, { _, _, _, _ in throw CancellationError() }) { Screen.rustPage = $0 }
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#00ff00").fillWidth().fillHeight()
            Media("card").frame(width: 80, height: 60).margin(leading: 20, top: 20).id("card")
            Rect().fill("#ff0000").frame(width: 80, height: 20).margin(leading: 20, top: 20).aboveNatives()
        }.fillWidth().fillHeight()
        """
        let card = LoomHostView(frame: .zero)
        card.backgroundColor = .loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
        let parent = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), media: { _, _ in LoomViewSlot(card) }, trust: .app)
        try show(parent)
        XCTAssertEqual((parent.surface as? Screen)?.fallbackReason, "host could not prepare page")
        XCTAssertEqual(card.frame, CGRect(x: 20, y: 20, width: 80, height: 60))
        XCTAssertEqual(try colors([(60, 25), (60, 60), (200, 100)]), ["red", "blue", "green"])
    }

    func testAPointerRestingOverARustPageAsksForNoFurtherFrame() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let source = ##"Rect().fill("#00ff00").onHover { }.fillWidth().fillHeight()"##
        let view = try page(source) { _ in nil }
        try show(view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.hover(CGPoint(x: 100, y: 100))
        draw()
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertFalse(screen.awaitsFrame)
    }

    func testARustPageDrawsEveryLayerOfTheApp() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let red = LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 255, 255]), beside = "Rect().fill(\"#00ff00\").frame(width: 40, height: 40)"
        func icon(_ width: Int, _ height: Int) -> LoomPixelImage? { LoomPixelImage(width: width, height: height, bytesPerRow: 4 * width, pixels: (0 ..< width * height).flatMap { _ in [0, 0, 255, 255] as [UInt8] }) }
        func film(_ change: @escaping (LoomHostedArtwork, SimpleLayer) -> Void) -> LoomHostedLayerFactory {
            { _ in
                let film = LoomHostedArtwork(), badge = SimpleLayer(frame: CGRect(x: 24, y: 24, width: 12, height: 12))
                (film.layer.contents, badge.backgroundColor) = (red, .loomSRGB(red: 0, green: 0, blue: 1, alpha: 1))
                change(film, badge)
                return film
            }
        }
        let one = "ZStack(alignment: .topLeading) { \(beside).margin(leading: 80); Media(\"film\").frame(width: 40, height: 40) }.fillWidth().fillHeight()"
        let list = "ScrollView { LazyVStack(alignment: .leading, spacing: 0) { for i in range(200) key i { HStack(spacing: 40) { Media(\"film\").frame(width: 40, height: 40); \(beside); Spacer() } } } }.scrollIndicators(false).fillWidth().fillHeight()"
        let cases: [(name: String, source: String, layers: LoomHostedLayerFactory, wheel: [Float], expected: [[UInt8]])] = [
            ("one picture", one, film { _, _ in }, [], [[255, 0, 0], [255, 0, 0], [255, 0, 0]]),
            ("round", one, film { film, _ in (film.layer.cornerRadius, film.layer.masksToBounds) = (20, true) }, [], [[255, 255, 255], [255, 0, 0], [255, 0, 0]]),
            ("badge", one, film { $0.layer.addSublayer($1) }, [], [[255, 0, 0], [255, 0, 0], [0, 0, 255]]),
            ("plate", one, film { film, badge in film.layer.contents = nil; film.layer.addSublayer(badge) }, [], [[255, 255, 255], [255, 255, 255], [0, 0, 255]]),
            ("faded", one, film { film, _ in film.layer.opacity = 0.2 }, [], [[255, 204, 204], [255, 204, 204], [255, 204, 204]]),
            ("turned", one, film { film, _ in film.layer.setAffineTransform(LoomTransform(rotationAngle: .pi / 4)) }, [], [[255, 255, 255], [255, 0, 0], [255, 0, 0]]),
            ("empty", one, film { film, _ in film.layer.contents = nil }, [], [[0, 255, 255], [0, 255, 255], [0, 255, 255]]),
            ("archive", one, film { film, art in
                (film.layer.contents, film.layer.backgroundColor, film.layer.cornerRadius, film.layer.masksToBounds) = (nil, art.backgroundColor, 20, true)
                (art.frame, art.backgroundColor, art.contents) = (CGRect(x: 10, y: 10, width: 20, height: 20), nil, red)
                film.layer.addSublayer(art)
            }, [], [[255, 255, 255], [255, 0, 0], [0, 0, 255]]),
            ("tab icon", one, film { film, _ in (film.layer.contents, film.layer.contentsGravity) = (icon(40, 20), .resizeAspect) }, [], [[255, 255, 255], [255, 0, 0], [255, 255, 255]]),
            ("still tab icon", one, film { film, _ in (film.layer.contents, film.layer.contentsGravity) = (icon(20, 20), .center) }, [], [[255, 255, 255], [255, 0, 0], [255, 255, 255]]),
            ("half out", list, film { _, _ in }, [-20], [[255, 0, 0], [255, 0, 0], [255, 0, 0]]),
            ("away and back", list, film { _, _ in }, Array(repeating: -400, count: 12) + Array(repeating: 400, count: 12), [[255, 0, 0], [255, 0, 0], [255, 0, 0]]),
        ]
        for (name, source, layers, wheel, expected) in cases {
            let page = try page(source, layers: layers), picture = loom_image_create()
            defer { page.removeFromSuperview(); loom_image_close(picture) }
            try show(page)
            XCTAssertTrue(loom_image_show(picture, 2, 2, (0 ..< 4).flatMap { _ in [0, 255, 255, 255] as [UInt8] }, 16))
            (page.surface as? Screen)?.images.supplementalMedia = { _, _ in HostPicture(id: picture) }
            for _ in 0 ..< 4 { draw() }
            for way in wheel { scroll(60, 60, 0, way, true); draw() }
            let shot = try XCTUnwrap(TestPNG.decode(try captureData(size, 1) { $0 < 2 }))
            let points: [(Int, Int)] = [(2, 2), (18, 18), (30, 30), (100, 10)], pixels = points.map { shot.rgb($0.0, $0.1) }
            let shown = pixels.map { [UInt8($0.r), UInt8($0.g), UInt8($0.b)] }
            XCTAssertEqual(shown, expected + [[0, 255, 0]], name)
            XCTAssertEqual((page.surface as? Screen)?.drawsRustPage, true, name)
        }
    }

    func testAScrollStepGivesTheRustPageNoLayerAgain() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let red = LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 255, 255])
        for overflows in [false, true] {
            let page = try page("ScrollView { LazyVStack(alignment: .leading, spacing: 0) { for i in range(200) key i { Media(\"film\").frame(width: 40, height: 40) } } }.scrollIndicators(false).fillWidth().fillHeight()") { _ in
                let film = LoomHostedArtwork(), badge = SimpleLayer(frame: overflows ? CGRect(x: 30, y: 10, width: 20, height: 20) : CGRect(x: 24, y: 24, width: 12, height: 12))
                (film.layer.contents, badge.backgroundColor) = (red, .loomSRGB(red: 0, green: 0, blue: 1, alpha: 1))
                film.layer.addSublayer(badge)
                return film
            }
            defer { page.removeFromSuperview() }
            try show(page)
            for _ in 0 ..< 4 { draw() }
            scroll(60, 60, 0, -410, true)
            for _ in 0 ..< 3 { draw() }
            let held = try XCTUnwrap((page.surface as? Screen)?.hostedPage), layers = try XCTUnwrap(held.given["hostLayers"])
            XCTAssertGreaterThan(layers.count, 2)
            for _ in 0 ..< 6 {
                scroll(60, 60, 0, -1, true)
                draw()
                XCTAssertEqual(held.given["hostLayers"], layers)
            }
            XCTAssertEqual((page.surface as? Screen)?.drawsRustPage, true)
        }
    }

    func testAMirroredRevealClipsAViewAndItsDocument() throws {
        let frames = LoomKeyframes(values: ["maskWidth": [40, 200], "maskHeight": [40, 160], "maskRadius": [20, 0]], duration: 1, repeatCount: 0, autoreverse: false, delay: 0, timing: .named("linear"))
        let points = [(190, 130), (210, 130), (181, 111), (150, 130), (145, 85), (105, 55)]
        let page = try page()
        try playing(page, frames) { pass in
            pass(0)
            XCTAssertEqual(try colors(points), ["blue", "red", "clear", "clear", "clear", "clear"])
            pass(0.5)
            XCTAssertEqual(try colors(points), ["blue", "red", "blue", "blue", "blue", "clear"])
            XCTAssertEqual(try colors([(141, 81), (258, 178)]), ["clear", "clear"], "the corners are round")
            pass(1)
            XCTAssertEqual(try colors(points), ["blue", "red", "blue", "blue", "blue", "blue"])
            page.removeKeyframes()
            pass(0)
            XCTAssertEqual(try colors([(101, 51), (299, 209)]), ["blue", "red"])
            XCTAssertTrue(shown("members").allSatisfy { $0["members"] == nil })
        }
    }

    func testAMirroredMaskShowsTheCurveOfItsCorners() throws {
        func mask(_ e: Element) -> LoomKeyframes? {
            if let frames = e.style.keyframes, frames.values["maskRadius"] != nil { return frames }
            return e.children.lazy.compactMap(mask).first
        }
        for isContinuous in [false, true] {
            var frames = still(["maskWidth": 120, "maskHeight": 120, "maskRadius": 40])
            (frames.maskContinuous, frames.maskCircular) = (isContinuous, !isContinuous)
            try playing(page(), frames) { pass in
                pass(0)
                XCTAssertEqual(mask(stage.screen.runtime.root).map { [$0.maskContinuous, $0.maskCircular] }, [isContinuous, !isContinuous])
            }
        }
    }

    func testAPopoverGrowsOrIsUncoveredFromItsSource() throws {
        let points = [(50, 200), (72, 206), (84, 200), (110, 120), (290, 60)]
        for (motion, start) in [(LoomPopoverSurface.Motion.classic, "clear"), (.reveal, "red")] {
            try staged { back, pass in
                let page = try page(), surface = LoomPopoverSurface(page, in: back, frame: page.frame, corner: 0, background: red)
                surface.appear(motion, from: CGRect(x: 20, y: 180, width: 60, height: 40), of: back) { _ in }
                pass(0)
                XCTAssertEqual(try colors(points), [start, start, "clear", "clear", "clear"])
                pass(0.08)
                XCTAssertNotEqual(try colors([(75, 175)]), ["clear"], "between the source and the end")
                pass(1)
                XCTAssertEqual(Array(try colors(points).suffix(2)), ["blue", "red"])
                XCTAssertEqual(try colors([(50, 200), (75, 175)]), ["clear", "clear"])
                surface.remove()
                pass(0)
                XCTAssertEqual(try colors(points), Array(repeating: "clear", count: 5))
            }
        }
    }

    func testAPopoverIsUncoveredFromItsCornerWithRoundCorners() throws {
        try staged { back, pass in
            let page = try page(), surface = LoomPopoverSurface(page, in: back, frame: page.frame, corner: 24, background: red)
            surface.appear(.bottomRight, from: page.bounds, of: page) { _ in }
            pass(0)
            pass(0.07)
            let part = page.shownFrame, middle = Int(part.midY)
            XCTAssertTrue(part.minX > 105 && part.minX < 195 && part.minY > 60 && part.minY < 150, "\(part)")
            let edge = [(Int(part.minX) + 3, middle), (195, middle), (205, middle), (295, middle), (250, Int(part.minY) + 3)], outside = [(Int(part.minX) + 2, Int(part.minY) + 2), (297, Int(part.minY) + 2), (297, 207)]
            XCTAssertEqual(try colors(edge), ["blue", "blue", "red", "red", "red"])
            for color in try colors(outside) { XCTAssertFalse(["blue", "red"].contains(color), "\(color)") }
            pass(1)
            XCTAssertEqual(try colors([(103, middle), (195, 60), (205, 60)]), ["blue", "blue", "red"])
            surface.remove()
        }
    }

    func testWhatLiesInACutViewOrLayerIsCutByItsRoundCorners() throws {
        let blue = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
        for isLayer in [false, true] {
            try staged { back, pass in
                let card = LoomHostView(frame: CGRect(x: 100, y: 50, width: 200, height: 160)), curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
                var target = try XCTUnwrap(card.layer)
                back.addSubview(card)
                if isLayer {
                    let outer = target
                    card.masksToBounds = false
                    target = SimpleLayer(frame: card.bounds)
                    outer.addSublayer(target)
                    let child = SimpleLayer(frame: card.bounds)
                    child.backgroundColor = blue
                    target.addSublayer(child)
                } else {
                    let child = LoomHostView(frame: card.bounds)
                    child.backgroundColor = blue
                    card.addSubview(child)
                }
                (target.backgroundColor, target.cornerRadius, target.masksToBounds) = (red, 24, true)
                let part = LoomLayerPart(showing: CGRect(x: 0, y: -4, width: 200, height: 160), of: target.bounds, anchor: target.anchorPoint)
                target.apply(curve, keyPath: "position", from: part.position, to: part.position, additive: true)
                target.apply(curve, keyPath: "bounds", from: part.bounds, to: part.bounds, additive: true)
                pass(0.5)
                XCTAssertEqual(try colors([(101, 51), (299, 51), (200, 47), (200, 60), (200, 208), (101, 204)]), ["clear", "clear", "red", "blue", "clear", "clear"], "\(isLayer)")
                pass(1)
                XCTAssertEqual(try colors([(101, 51), (200, 47), (200, 60), (200, 208)]), ["clear", "clear", "blue", "blue"], "\(isLayer)")
            }
        }
    }

    func testANarrowPartAtARoundCornerIsCutByTheWholeCorner() throws {
        let blue = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1), parts = [CGRect(x: 0, y: 0, width: 94, height: 100), CGRect(x: 94, y: 0, width: 6, height: 100)]
        let picture = try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: (0 ..< 4).flatMap { _ in [255, 0, 0, 255] as [UInt8] }))
        for (isLayer, isPicture) in [(false, false), (true, false), (true, true)] {
            let back = LoomHostView(frame: CGRect(origin: .zero, size: size)), card = LoomHostView(frame: CGRect(x: 100, y: 50, width: 100, height: 100)), target = try XCTUnwrap(card.layer)
            back.backgroundColor = .white
            back.addSubview(card)
            (target.cornerRadius, target.masksToBounds) = (30, true)
            for frame in parts {
                if isLayer {
                    let part = SimpleLayer(frame: frame)
                    if isPicture { part.contents = picture } else { part.backgroundColor = blue }
                    target.addSublayer(part)
                } else {
                    let part = LoomHostView(frame: frame)
                    part.backgroundColor = blue
                    card.addSubview(part)
                }
            }
            try show(back)
            XCTAssertEqual(try colors([(190, 55), (190, 62), (197, 62), (197, 72), (197, 128), (197, 138), (110, 55), (110, 62)]), ["clear", "blue", "clear", "blue", "blue", "clear", "clear", "blue"], "\(isLayer) \(isPicture)")
        }
    }

    func testAFaintViewKeepsItsColoursWhileItsBoundsPlay() throws {
        try staged { back, pass in
            let card = LoomView(document: try LoomCompiler.compile("meta background = \"clear\"\nZStack(alignment: .topLeading) { Rect().fill(\"#0000ff\").frame(width: 100, height: 160) }.frame(width: 200, height: 160, alignment: .topLeading)"),
                                context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 100, y: 50, width: 200, height: 160), trust: .app)
            back.addSubview(card)
            (card.backgroundColor, card.alphaValue, card.masksToBounds) = (red, 0.5, true)
            pass(0)
            let points = [(150, 130), (250, 130), (150, 47)], rest = try colors(points)
            XCTAssertEqual(rest[2], "clear")
            let halves = [127, 128].map { ["(r: \($0), g: \($0), b: 255)", "(r: 255, g: \($0), b: \($0))"] }
            XCTAssertTrue(halves.contains(Array(rest.dropLast())), "\(rest): the content lies on the background before both fade")
            let layer = try XCTUnwrap(card.layer), part = LoomLayerPart(showing: layer.bounds.offsetBy(dx: 0, dy: -4), of: layer.bounds, anchor: layer.anchorPoint), curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
            layer.apply(curve, keyPath: "position", from: part.position, to: part.position, additive: true)
            layer.apply(curve, keyPath: "bounds", from: part.bounds, to: part.bounds, additive: true)
            pass(0.5)
            XCTAssertNotNil(card.shownContent)
            XCTAssertEqual(try colors(points), [rest[0], rest[1], rest[1]])
        }
    }

    func testACutInsideACutKeepsItsRoundCornersOnFineScreens() throws {
        try staged { back, pass in
            let blue = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1), curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
            let outer = LoomHostView(frame: CGRect(x: 100, y: 50, width: 200, height: 160)), inner = LoomHostView(frame: CGRect(x: 40, y: 40, width: 120, height: 80)), child = LoomHostView(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
            back.addSubview(outer)
            outer.addSubview(inner)
            inner.addSubview(child)
            child.backgroundColor = blue
            for (view, color) in [(outer, red), (inner, LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1))] {
                (view.backgroundColor, view.cornerRadius, view.masksToBounds) = (color, 24, true)
                let layer = try XCTUnwrap(view.layer), part = LoomLayerPart(showing: layer.bounds.offsetBy(dx: 0, dy: -4), of: layer.bounds, anchor: layer.anchorPoint)
                layer.apply(curve, keyPath: "position", from: part.position, to: part.position, additive: true)
                layer.apply(curve, keyPath: "bounds", from: part.bounds, to: part.bounds, additive: true)
            }
            pass(0.5)
            for scale in [1, 1.25, 1.5] {
                XCTAssertEqual(try colors([(102, 48), (200, 47), (142, 88), (200, 87), (200, 100), (142, 163), (200, 168), (102, 204)], at: scale),
                               ["clear", "red", "red", "green", "blue", "red", "red", "clear"], "\(scale)")
            }
        }
    }

    func testAHostedLayerStaysAtItsPlaceWhileItsBoundsPlay() throws {
        try staged { back, pass in
            let source = """
            ZStack(alignment: .topLeading) {
                Rect().fill("#ffffff").frame(width: 400, height: 300)
                Media("film").frame(width: 100, height: 80).margin(leading: 100, top: 50)
                Rect().fill("#00ff00").frame(width: 20, height: 20).margin(leading: 140, top: 80)
            }
            """
            let film = LoomHostedArtwork(), page = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
            let child = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 80)), curve = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)
            child.backgroundColor = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1)
            film.layer.addSublayer(child)
            (film.layer.cornerRadius, film.layer.masksToBounds, film.layer.backgroundColor) = (24, true, red)
            page.hostedLayers = { $0.kind == .media ? film : nil }
            back.addSubview(page)
            pass(0)
            let points = [(102, 52), (198, 52), (150, 47), (110, 90), (150, 90), (150, 128)]
            XCTAssertEqual(try colors(points), ["clear", "clear", "clear", "blue", "green", "blue"])
            let part = LoomLayerPart(showing: film.layer.bounds.offsetBy(dx: 0, dy: -4), of: film.layer.bounds, anchor: film.layer.anchorPoint)
            film.layer.apply(curve, keyPath: "position", from: part.position, to: part.position, additive: true)
            film.layer.apply(curve, keyPath: "bounds", from: part.bounds, to: part.bounds, additive: true)
            pass(0.5)
            XCTAssertNotNil(film.layer.shownContent)
            XCTAssertEqual(try colors(points), ["clear", "clear", "red", "blue", "green", "clear"])
            pass(1)
            XCTAssertEqual(try colors(points), ["clear", "clear", "clear", "blue", "green", "blue"])
        }
    }

    func testAPressReachesWhatAnOpeningPopoverShows() throws {
        try staged { back, pass in
            func document(_ frame: CGRect) throws -> LoomView {
                let code = "meta background = \"clear\"\nstate taps = 0\nstate at = -1\nVStack(spacing: 0) { for i in range(4) { Rect().fill(\"#0000ff\").frame(width: 200, height: 40).onTap { taps += 1; at = i } } }"
                return LoomView(document: try LoomCompiler.compile(code), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
            }
            let below = try document(CGRect(x: 100, y: 50, width: 200, height: 160)), card = try document(.zero)
            back.addSubview(below)
            let surface = LoomPopoverSurface(card, in: back, frame: below.frame, corner: 0, background: red)
            func state(_ view: LoomView) -> [Double?] { ["taps", "at"].map { (view.surface as? Screen)?.runtime.value(of: $0)?.asDouble } }
            func press(_ x: Float, _ y: Float) {
                mouse(1, x, y, 0, 1, 0)
                mouse(2, x, y, 0, 1, 0)
            }
            surface.appear(.bottomRight, from: below.bounds, of: below) { _ in }
            pass(0)
            pass(0.02)
            XCTAssertTrue(card.shownFrame.contains(CGPoint(x: 280, y: 190)) && !card.shownFrame.contains(CGPoint(x: 110, y: 60)))
            press(280, 190)
            XCTAssertEqual([state(card), state(below)], [[1, 3], [0, -1]])
            press(110, 60)
            XCTAssertEqual([state(card), state(below)], [[1, 3], [1, 0]])
            pass(1)
            press(110, 60)
            XCTAssertEqual([state(card), state(below)], [[2, 0], [1, 0]])
            surface.fade {}
            pass(0.05)
            press(110, 60)
            XCTAssertEqual([state(card), state(below)], [[2, 0], [2, 0]], "a closing popover acts no second time")
            surface.remove()
        }
    }

    func testTheTranslucentGroundOfAPopoverIsDrawnOnce() throws {
        try staged { back, pass in
            let page = try page()
            page.backgroundColor = .clear
            let surface = LoomPopoverSurface(page, in: back, frame: page.frame, corner: 0, background: LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 0.5))
            surface.appear(.reveal, from: page.bounds, of: page) { _ in }
            pass(0.05)
            let opening = try colors([(290, 60)])
            pass(1)
            XCTAssertEqual(try colors([(290, 60)]), opening)
            surface.remove()
        }
    }

    func testAPopoverIsDrawnWithItsShadowOverAViewAndADocument() throws {
        for (source, empty) in [("", "clear"), ("Rect().fill(\"#00ff00\").fillWidth().fillHeight()", "green"), ("Media(\"film\").frame(width: 400, height: 300)", "green")] {
            try staged { back, pass in
                let film = LoomHostedArtwork()
                film.layer.backgroundColor = LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
                if !source.isEmpty {
                    let document = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: back.bounds, trust: .app)
                    document.hostedLayers = { $0.kind == .media ? film : nil }
                    back.addSubview(document)
                }
                let page = try page(), surface = LoomPopoverSurface(page, in: back.subviews.first ?? back, frame: page.frame, corner: 0, background: red)
                surface.appear(.reveal, from: CGRect(x: 20, y: 180, width: 60, height: 40), of: back) { _ in }
                pass(0)
                XCTAssertEqual(try colors([(50, 200), (110, 120)]), ["red", empty])
                pass(1)
                let drawn = try colors([(110, 120), (290, 60), (60, 130), (98, 130), (301, 130), (200, 212)])
                XCTAssertEqual(Array(drawn[..<3]), ["blue", "red", empty])
                XCTAssertFalse(drawn[3...].contains(empty), "\(drawn)")
                surface.remove()
            }
        }
    }

    func testAnInvertedMaskAndAMaskInsideIt() throws {
        var frames = LoomKeyframes(values: ["maskWidth": [0, 80], "maskHeight": [0, 80], "maskRadius": [0, 40]], duration: 1, repeatCount: 0, autoreverse: false, delay: 0, timing: .named("linear"))
        frames.maskInverted = true
        let page = try page(), inner = LoomHostView(frame: CGRect(x: 140, y: 0, width: 60, height: 60))
        inner.backgroundColor = LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
        page.addSubview(inner)
        inner.applyKeyframes(LoomKeyframes(values: ["maskWidth": [20, 20]], duration: 1, repeatCount: 0, autoreverse: false, delay: 0, timing: .named("linear")),
                             LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
        let points = [(195, 130), (205, 130), (175, 130), (225, 130), (270, 80), (245, 80), (101, 51)]
        try playing(page, frames) { pass in
            pass(0)
            XCTAssertEqual(try colors(points), ["blue", "red", "blue", "red", "green", "red", "blue"])
            pass(0.5)
            XCTAssertEqual(try colors(points), ["clear", "clear", "blue", "red", "green", "red", "blue"])
            pass(1)
            XCTAssertEqual(try colors(points), ["clear", "clear", "clear", "clear", "green", "red", "blue"])
        }
    }

    func testAMirroredRevealClipsALayer() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 200, height: 160)), child = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 100, height: 160))
        (layer.backgroundColor, child.backgroundColor) = (red, LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1))
        layer.addSublayer(child)
        let view = LoomLayerView(layer)
        view.frame = CGRect(x: 100, y: 50, width: 200, height: 160)
        let frames = LoomKeyframes(values: ["maskWidth": [40, 200], "maskHeight": [160, 160], "maskX": [40, 0], "scale": [0.5, 1]], duration: 1, repeatCount: 0, autoreverse: false, delay: 0, timing: .named("linear"))
        try playing(view, frames) { pass in
            pass(0)
            XCTAssertEqual(try colors([(205, 130), (215, 130), (225, 130), (235, 130), (195, 130)]), ["clear", "red", "red", "clear", "clear"])
            pass(1)
            XCTAssertEqual(try colors([(101, 51), (299, 209)]), ["blue", "red"])
        }
    }

    func testTheCornersOfAScaledViewAreScaled() throws {
        let page = try page()
        page.cornerRadius = 80
        page.subviews.forEach { $0.removeFromSuperview() }
        try playing(page, still(["scale": 0.5])) { pass in
            pass(0)
            XCTAssertEqual(try colors([(145, 85), (152, 92), (165, 105), (200, 130)]), ["clear", "clear", "red", "red"])
            pass(2)
            XCTAssertEqual(try colors([(110, 60), (115, 65), (130, 80)]), ["clear", "clear", "red"])
        }
    }

    func testAPointOverScaledViewsIsMovedToWhereTheyAreDrawn() throws {
        let page = try page(), inner = LoomHostView(frame: CGRect(x: 140, y: 0, width: 60, height: 60))
        page.addSubview(inner)
        try playing(page, still(["scaleX": 1.5, "scaleY": 1.25])) { pass in
            inner.applyKeyframes(still(["scale": 0.5]), LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
            pass(0)
            XCTAssertEqual([CGPoint(x: 110, y: 60), CGPoint(x: 250, y: 60)].map { stage.drawn($0, held: false) }, [CGPoint(x: 65, y: 42.5), CGPoint(x: 290, y: 55)])
            for point in [CGPoint(x: 65, y: 42.5), CGPoint(x: 140, y: 155)] { XCTAssertNotNil(stage.screen.child(point), "the document takes the pointer where it is drawn: \(point)") }
            Desktop.screen = nil
            XCTAssertEqual(stage.drawn(CGPoint(x: 110, y: 60), held: false), CGPoint(x: 110, y: 60), "something else covers the page")
        }
        let turned = try self.page()
        turned.frameCenterRotation = 90
        try playing(turned, still(["scale": 0.5])) { pass in
            pass(0)
            XCTAssertEqual(stage.drawn(CGPoint(x: 170, y: 40), held: false), CGPoint(x: 185, y: 85), "a turned view")
        }
    }

    func testAPressKeepsThePointOfItsDocumentOverScaledViews() throws {
        let document = LoomView(document: try LoomCompiler.compile("Rect().frame(width: 100, height: 100).onTap { emit(\"tap\") }"), context: LoomUIContext(theme: .light, localize: { $0 }),
                                frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        let page = LoomHostView(frame: CGRect(x: 100, y: 50, width: 200, height: 100)), host = LoomPresentationHost(frame: CGRect(x: 100, y: 0, width: 20, height: 20))
        var taps = 0, views: [LoomHostView] = []
        document.onEmit = { _, _ in taps += 1 }
        page.addSubview(document)
        page.addSubview(host)
        for (parent, x) in [(document, 0), (page, 20), (host, 0)] as [(LoomHostView, CGFloat)] {
            let view = LoomHostView(frame: CGRect(x: x, y: 0, width: 20, height: 20))
            parent.addSubview(view)
            views.append(view)
        }
        try playing(page, still(["opacity": 1])) { pass in
            for view in views { view.applyKeyframes(still(["scale": 3]), LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil) }
            pass(0)
            let painter = try XCTUnwrap(document.surface as? Screen).painter
            mouse(1, 119, 55, 0, 1, 0)
            XCTAssertNotNil(painter.pressed, "a view in the document doesn't move the press")
            mouse(0, 121, 55, 1, 0, 0)
            XCTAssertNil(painter.leftPress, "a view above the document doesn't move a held pointer")
            mouse(2, 121, 55, 0, 1, 0)
            pass(0)
            XCTAssertEqual(taps, 1)
            XCTAssertEqual(stage.drawn(CGPoint(x: 205, y: 55), held: false), CGPoint(x: 205, y: 55), "a view in a presented element doesn't move its point")
        }
    }

    func testAFourthMaskInsideOthersHidesAsARectangle() throws {
        for inverted in [false, true] {
            let views = (0 ..< 4).map { _ in LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 160)) }
            views[0].frame.origin = CGPoint(x: 100, y: 50)
            views.forEach { $0.backgroundColor = red }
            views[3].backgroundColor = LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
            for (outer, inner) in zip(views, views.dropFirst()) { outer.addSubview(inner) }
            for (view, width) in zip(views.dropFirst(), [120.0, 100, 40]) {
                view.applyKeyframes(still(["maskWidth": width], inverted: inverted && width == 40), LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
            }
            try playing(views[0], still(["maskWidth": 160])) { pass in
                pass(0)
                XCTAssertEqual(try colors([(110, 130), (290, 130), (125, 130), (200, 130)]), ["clear", "clear", "red", inverted ? "red" : "green"])
            }
        }
    }

    func testATurnedViewIsTurnedWithItsMask() throws {
        for (degrees, blue, red) in [(CGFloat(90), (200, 105), (200, 155)), (180, (225, 130), (175, 130)), (-90, (200, 155), (200, 105))] {
            let page = try page()
            page.frameCenterRotation = degrees
            try playing(page, still(["maskWidth": 120, "maskHeight": 20])) { pass in
                pass(0)
                let along = degrees == 180 ? [(145, 130), (255, 130), (200, 115), (200, 145)] : [(200, 75), (200, 185), (185, 130), (215, 130)]
                XCTAssertEqual(try colors([blue, red]), ["blue", "red"], "\(degrees)")
                XCTAssertEqual(try colors(along).map { $0 == "clear" }, [false, false, true, true], "\(degrees)")
            }
        }
        let page = try page()
        page.frameCenterRotation = 90
        try playing(page, still(["maskWidth": 40, "maskHeight": 40, "maskX": 60])) { pass in
            pass(0)
            XCTAssertEqual(try colors([(200, 190), (200, 165), (200, 130), (200, 70)]), ["red", "clear", "clear", "clear"])
        }
    }

    func testAMaskInAMirroredContainerIsMirrored() throws {
        for (turn, inside, outside) in [(CGFloat(0), (260, 130), (140, 130)), (90, (200, 70), (200, 190))] {
            let container = LoomNativeContainerView(frame: CGRect(x: 100, y: 50, width: 200, height: 160)), page = LoomHostView(frame: container.bounds)
            page.backgroundColor = red
            page.frameCenterRotation = turn
            container.addSubview(page)
            container.mirror = CGPoint(x: -1, y: 1)
            page.applyKeyframes(still(["maskWidth": 40, "maskHeight": 40, "maskX": -60]), LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
            try playing(container, still(["opacity": 1])) { pass in
                pass(0)
                XCTAssertEqual(try colors([inside, outside]), ["red", "clear"], "\(turn)")
            }
        }
    }

    func testAPressGoesOnWhileAMaskStartsAndEnds() throws {
        let view = LoomView(document: try LoomCompiler.compile("state taps = 0\nRect().fill(\"#0000ff\").frame(width: 200, height: 200).onTap { taps += 1 }"), context: LoomUIContext(theme: .light, localize: { $0 }),
                            frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        try show(view)
        func press(_ x: Float, _ change: () -> Void) -> Double? {
            mouse(1, x, 100, 0, 1, 0)
            change()
            draw()
            mouse(2, x, 100, 0, 1, 0)
            draw()
            return (view.surface as? Screen)?.runtime.value(of: "taps")?.asDouble
        }
        XCTAssertEqual(press(100) { view.applyKeyframes(still(["maskWidth": 100]), LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil) }, 1)
        XCTAssertEqual(press(10) {}, 2, "a mask doesn't change what a press hits")
        XCTAssertEqual(press(100) { view.removeKeyframes() }, 3)
    }

    func testHostedLayersReturnAfterScrollingPastThem() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        let source = """
        ScrollView {
            List(spacing: 0) {
                for i in range(40) key i {
                    if i < 2 { Media("film:\\(i)").frame(width: 40, height: 80) } else { Rect().fill("#cccccc").frame(width: 40, height: 80) }
                }
            }
        }.fillWidth().fillHeight().id("list")
        """
        let red = try redPicture()
        let page = try page(source) { _ in
            let film = LoomHostedArtwork()
            film.layer.contents = red
            return film
        }
        try show(page)
        XCTAssertTrue((page.surface as? Screen)?.drawsRustPage == true)
        XCTAssertEqual(page.mountedLayers.count, 2)
        for _ in 0 ..< 20 { scroll(200, 150, 0, -100, true) }
        draw()
        XCTAssertEqual(page.mountedLayers.count, 0)
        for _ in 0 ..< 20 { scroll(200, 150, 0, 100, true) }
        draw()
        XCTAssertEqual(page.mountedLayers.count, 2)
    }
}

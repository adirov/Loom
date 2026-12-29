#if LOOM_CAPTURE
@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class HostImageTests: LayerWindowTestCase {
    private var wasDrawing = false

    override func setUp() {
        super.setUp()
        size = CGSize(width: 224, height: 48)
        wasDrawing = Desktop.drawsFrames
        LoomHostMotion.onNeedsWindowFrame = nil
    }

    override func tearDown() {
        Desktop.drawsFrames = wasDrawing
        super.tearDown()
    }

    private var nextFrame: (Int) -> Bool = { _ in false }
    private var shownTime: Double?
    private var shownScale: Float?

    private func capture() throws -> TestPNG.Picture {
        defer { (nextFrame, shownTime, shownScale) = ({ _ in false }, nil, nil) }
        return try XCTUnwrap(TestPNG.decode(captureData(size, 2, frame: shownTime == nil ? nil : { [size] in frame(Float(size.width), Float(size.height), self.shownScale ?? Float($0), self.shownTime ?? 0) }, step: nextFrame)))
    }

    private func solid(_ color: [UInt8]) throws -> LoomPixelImage {
        let width = 48
        let pixels = (0..<width * 24).flatMap { _ in color }
        return try XCTUnwrap(LoomPixelImage.made(width: width, height: 24, bytesPerRow: width * 4, pixels: pixels))
    }

    private let document = """
    ZStack(alignment: .topLeading) {
        Image("portrait").id("icon").margin(leading: 8, top: 12)
        Image("portrait").contentMode("center").frame(width: 64, height: 40).margin(leading: 40, top: 4)
        Rect().fill(.accent).frame(width: imageSize("portrait") == nil ? 1 : imageSize("portrait")[0], height: 2).margin(leading: 8, top: 36).id("measure")
    }.fillWidth().fillHeight()
    """

    private func show(_ theme: LoomTheme, _ images: LoomImageSource?, in window: LoomViewWindow, x: CGFloat = 0, source: String? = nil) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source ?? document), theme: theme, frame: CGRect(x: x, y: 0, width: 112, height: 48), images: images, trust: .app)
        window.root.addSubview(view)
        return view
    }

    private func check(_ view: LoomView, width: CGFloat, height: CGFloat, expression: CGFloat, line: UInt = #line) {
        XCTAssertEqual(view.element(id: "icon")?.frame.size, CGSize(width: width, height: height), line: line)
        XCTAssertEqual(view.element(id: "measure")?.frame.width, expression, line: line)
    }

    private func packedIcon() throws -> LoomIconSet {
        let vector = try LoomSVG.compile("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><path d=\"M0 0h16v16H0z\"/></svg>").vector
        return LoomIconSet(table: try LoomVectorTable(bytes: LoomVectorTable.encode([("portrait", vector)])))
    }

    func testHostedPicturesKeepTheirOwnSizeAndColorOverAPackedIcon() throws {
        let icons = try packedIcon()
        let red = try solid([20, 30, 220, 255]), green = try solid([20, 180, 30, 255])
        for dark in [false, true] {
            var theme = dark ? LoomTheme.dark : LoomTheme.light
            theme.icons = icons
            theme.imageScale = 2
            try openWindow("Portraits")
            let one = LoomSnapshotImages(), two = LoomSnapshotImages()
            one.set(dark ? green : red, for: "portrait")
            two.set(dark ? red : green, for: "portrait")
            let left = try show(theme, one, in: window)
            let right = try show(theme, two, in: window, x: 112)
            let picture = try capture()
            check(left, width: 24, height: 12, expression: 24)
            check(right, width: 24, height: 12, expression: 24)
            let first = dark ? (30, 180, 20) : (220, 30, 20)
            let second = dark ? (220, 30, 20) : (30, 180, 20)
            XCTAssertTrue(picture.rgb(24, 30) == first)
            XCTAssertTrue(picture.rgb(248, 30) == second)
            XCTAssertTrue(picture.rgb(144, 48) == first)
            XCTAssertTrue(picture.rgb(112, 48) == (dark ? (28, 28, 30) : (255, 255, 255)))
        }
    }

    private final class Pending: LoomImageSource {
        func handles(_ name: String) -> Bool { name == "portrait" }
        func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }
        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            LoomImageRequest {}
        }
    }

    func testAPendingNameReturnsToTheThemeOnlyWhenTheSourceLeaves() throws {
        try openWindow("Pending")
        let red = try solid([20, 30, 220, 255])
        var theme = LoomTheme.light
        theme.imageScale = 2
        theme.images = { $0 == "portrait" ? red : nil }
        let view = try show(theme, Pending(), in: window)
        let waiting = try capture()
        check(view, width: 17, height: 17, expression: 1)
        XCTAssertTrue(waiting.rgb(24, 30) == (255, 255, 255))
        view.images = nil
        let restored = try capture()
        check(view, width: 24, height: 12, expression: 24)
        XCTAssertTrue(restored.rgb(24, 30) == (220, 30, 20))
    }

    func testAThemePictureMadeForASmallScaleKeepsItsSize() throws {
        try openWindow("Small scale")
        let red = try solid([20, 30, 220, 255])
        var theme = LoomTheme.light
        theme.imageScale = 0.75
        theme.images = { $0 == "portrait" ? red : nil }
        let view = try show(theme, nil, in: window)
        let picture = try capture()
        check(view, width: 64, height: 32, expression: 64)
        XCTAssertTrue(picture.rgb(90, 20) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(90, 12) == (255, 255, 255))
    }

    func testAMaskTakesThePictureOfTheThemeAlsoWhenTheSourceClaimsItsName() throws {
        try openWindow("Mask")
        let half = (0 ..< 48 * 24).flatMap { [UInt8](repeating: $0 % 48 < 24 ? 255 : 0, count: 4) }
        let stencil = try XCTUnwrap(LoomPixelImage.made(width: 48, height: 24, bytesPerRow: 48 * 4, pixels: half))
        var theme = LoomTheme.light
        theme.imageScale = 2
        theme.images = { $0 == "portrait" ? stencil : nil }
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().background("#dc1e14").frame(width: 24, height: 12).mask(image: "portrait", slice: "slice 0 0 0 0", assetScale: 2)
            ZStack { Rect().background("#141edc") }.frame(width: 24, height: 12).mask(image: "portrait", slice: "slice 0 0 0 0", assetScale: 2).offset(x: 40)
        }.fillWidth().fillHeight()
        """
        _ = try show(theme, Pending(), in: window, source: source)
        let picture = try capture()
        XCTAssertTrue(picture.rgb(12, 12) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(92, 12) == (20, 30, 220))
        for x in [36, 116] { XCTAssertTrue(picture.rgb(x, 12) == (255, 255, 255), "\(x)") }
    }

    private final class Distant: LoomImageSource {
        private let picture: LoomPixelImage?
        private let trips: Int?
        private let arrived: () -> Void
        private(set) var looks = 0
        var changes = 0

        init(_ picture: LoomPixelImage?, trips: Int?, arrived: @escaping () -> Void = {}) { (self.picture, self.trips, self.arrived) = (picture, trips, arrived) }

        func handles(_ name: String) -> Bool {
            looks += 1
            return name.hasPrefix("portrait")
        }

        func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }
        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            guard let trips else { return nil }
            travel(trips) { self.answer(update) }
            return LoomImageRequest {}
        }

        private func answer(_ update: @escaping (LoomPixelImage?, Bool) -> Void) {
            update(picture, false)
            arrived()
            guard changes > 0 else { return }
            changes -= 1
            travel(0) { self.answer(update) }
        }

        private func travel(_ trips: Int, _ arrive: @escaping () -> Void) {
            guard trips >= 0 else { return arrive() }
            DispatchQueue.main.async { trips > 0 ? DispatchQueue.global().async { self.travel(trips - 1, arrive) } : arrive() }
        }
    }

    private func shot(_ window: LoomViewWindow, _ steps: [String] = [], patience: Double = 60, during pause: @escaping () -> Void = {}) throws -> (picture: TestPNG.Picture, seconds: Double) {
        let saved = (Desktop.ahead, GlassHost.capturing, Desktop.pause, DesktopStage.picturePatience, LoomHostMotion.now)
        defer { (Desktop.ahead, GlassHost.capturing, Desktop.pause, DesktopStage.picturePatience, LoomHostMotion.now) = saved }
        let stage = try DesktopStage(window, title: "Shot"), start = Date()
        stage.show()
        (Desktop.pause, DesktopStage.picturePatience) = ({ _ in pause() }, patience)
        return (try XCTUnwrap(TestPNG.decode(pictureData(stage.screen, ["--scale", "2"] + steps))), Date().timeIntervalSince(start))
    }

    private let portraits = """
    state shown = 1
    HStack(spacing: 0) {
        Image("portrait.1").contentMode("stretch").frame(width: 28, height: 40)
        if shown > 1 { Image("portrait.2").contentMode("stretch").frame(width: 28, height: 40) }
        if shown > 2 { Image("portrait.3").contentMode("stretch").frame(width: 28, height: 40) }
        Spacer()
    }.fillWidth().fillHeight()
    """

    func testAShotHasThePicturesThatItsHostStillMakes() throws {
        for steps in [[], ["--wait", "100"], ["--wait", "0.1", "--wait", "0.1"]] {
            for trips in [0, 64] {
                let window = LoomViewWindow(size: size), place = "\(steps) \(trips)"
                _ = try show(.light, Distant(try pictures().red, trips: trips), in: window, source: portraits)
                let (picture, seconds) = try shot(window, steps)
                XCTAssertEqual(seen(picture, 0, 1), ["red", "empty"], place)
                XCTAssertLessThan(seconds, 30, place)
            }
        }
    }

    func testAShotHasThePicturesThatAnotherPictureBringsIn() throws {
        for steps in [[], ["--wait", "0.1"]] {
            for trips in [0, 64] {
                let window = LoomViewWindow(size: size)
                weak var shown: LoomView?
                var arrived = 1
                let view = try show(.light, Distant(try pictures().green, trips: trips) {
                    arrived += 1
                    shown?.runtime.set("shown", .int(arrived))
                }, in: window, source: portraits)
                shown = view
                XCTAssertEqual(seen(try shot(window, steps).picture, 0, 1, 2), ["green", "green", "green"], "\(steps) \(trips)")
            }
        }
    }

    func testAShotDoesNotWaitForWhatNeverComes() throws {
        let window = LoomViewWindow(size: size)
        let view = try show(.light, Pending(), in: window, source: shelf("portrait"))
        XCTAssertEqual(seen(try shot(window, patience: 0.05).picture, 0), ["empty"])
        XCTAssertLessThan(try shot(window, ["--wait", "0.1"], during: { LoomHostMotion.now = { LoomHostClock.now + Desktop.ahead + 100 } }).seconds, 30)
        XCTAssertLessThan(try shot(window, ["--wait", "0.1"], during: { view.isHidden = true }).seconds, 30)
        for trips in [64, nil] {
            let window = LoomViewWindow(size: size)
            _ = try show(.light, Distant(nil, trips: trips), in: window, source: portraits)
            let (picture, seconds) = try shot(window)
            XCTAssertEqual(seen(picture, 0), ["empty"])
            XCTAssertLessThan(seconds, 30)
        }
    }

    func testAShotDrawsNoMoreFramesWhenItsPicturesAreThere() throws {
        let looks = try [-1, nil].map { (trips: Int?) -> Int in
            let window = LoomViewWindow(size: size), source = Distant(nil, trips: trips)
            _ = try show(.light, source, in: window, source: portraits)
            let before = source.looks
            _ = try shot(window)
            return source.looks - before
        }
        XCTAssertGreaterThan(looks[0], 0)
        XCTAssertEqual(looks[0], looks[1])
    }

    func testAShotEndsWhileAPictureKeepsChanging() throws {
        let window = LoomViewWindow(size: size), source = Distant(try pictures().red, trips: 0)
        source.changes = 1000
        defer { source.changes = 0 }
        _ = try show(.light, source, in: window, source: portraits)
        XCTAssertEqual(seen(try shot(window).picture, 0), ["red"])
        XCTAssertGreaterThan(source.changes, 0)
    }

    private final class Shaping: LoomImageSource {
        private let picture: LoomPixelImage
        var isSilent = false
        init(_ picture: LoomPixelImage) { self.picture = picture }
        func handles(_ name: String) -> Bool { name == "portrait" }
        func appliesTransforms(_ name: String) -> Bool { true }
        func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }
        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            loadImage(name, size: size, scale: scale, options: LoomImageOptions(), update: update)
        }
        func loadImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            if !isSilent { update(LoomImageTransform.apply(picture, size: size, scale: scale, options: options), false) }
            return nil
        }
    }

    func testAPictureThatItsSourceShapesFollowsTheContentModeOfEachImage() throws {
        try openWindow("Modes")
        var theme = LoomTheme.light
        theme.imageScale = 2
        let source = """
        ZStack(alignment: .topLeading) {
            Image("portrait").contentMode("fit").frame(width: 48, height: 48)
            Image("portrait").contentMode("fill").frame(width: 48, height: 48).margin(leading: 56)
            Image("portrait").frame(width: 48, height: 48).margin(leading: 112)
            Image("portrait").contentMode("center").frame(width: 48, height: 48).margin(leading: 168)
        }.fillWidth().fillHeight()
        """
        let view = LoomView(document: try LoomCompiler.compile(source), theme: theme, frame: CGRect(origin: .zero, size: size),
                            images: Shaping(try solid([20, 30, 220, 255])), trust: .app)
        window.root.addSubview(view)
        let picture = try capture()
        XCTAssertTrue(picture.rgb(48, 48) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(48, 8) == (255, 255, 255))
        XCTAssertTrue(picture.rgb(160, 8) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(272, 8) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(384, 48) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(340, 48) == (255, 255, 255))
        XCTAssertTrue(picture.rgb(384, 8) == (255, 255, 255))
    }

    func testAViewWithoutAnImageScaleFollowsTheWindow() throws {
        try openWindow("Scale")
        let images = LoomSnapshotImages()
        images.set(try solid([20, 30, 220, 255]), for: "portrait")
        let view = try show(.light, images, in: window)
        func draw(_ scale: Float) { frame(Float(size.width), Float(size.height), scale, LoomHostClock.now) }
        draw(1)
        check(view, width: 48, height: 24, expression: 48)
        draw(2)
        check(view, width: 24, height: 12, expression: 24)
        let replacement = try LoomCompiler.compile(document.replacingOccurrences(of: "top: 36", with: "top: 34"))
        view.structuralAnimation = 0.2
        view.update(context: view.context, document: replacement)
        XCTAssertEqual(view.surface.session.structuralAnimation, 0.2)
        draw(2)
        check(view, width: 24, height: 12, expression: 24)
        view.theme.imageScale = 3
        draw(2)
        check(view, width: 16, height: 8, expression: 16)
        view.theme.imageScale = nil
        draw(2)
        check(view, width: 24, height: 12, expression: 24)
    }

    func testAHeldPictureKeepsItsScaleAndColorAfterTheProviderLeaves() throws {
        try openWindow("Held")
        let images = LoomSnapshotImages()
        images.set(try solid([20, 30, 220, 255]), for: "portrait")
        var theme = LoomTheme.light
        theme.icons = try packedIcon()
        let source = #"Image("portrait").holdsFirst().contentMode("center").frame(width: 112, height: 48)"#
        let view = try show(theme, images, in: window, source: source)
        nextFrame = { turn in
            if turn == 0 { view.images = nil }
            return turn == 0
        }
        let held = try capture()
        XCTAssertTrue(held.rgb(112, 48) == (220, 30, 20))
        XCTAssertTrue(held.rgb(72, 48) == (255, 255, 255))
    }

    func testAPictureMadeFromRGBAIsShownInItsOwnColors() throws {
        let layer = LoomEffects.videoLayer()
        try openWindow("Frame")
        layer.contents = try XCTUnwrap(LoomPixelImage.of(rgba: [220, 30, 20, 255, 40, 90, 200, 255], width: 2, height: 1))
        layer.magnificationFilter = .nearest
        layer.frame = CGRect(origin: .zero, size: size)
        let view = LoomLayerView(layer)
        view.frame = layer.frame
        window.root.addSubview(view)
        let picture = try capture()
        XCTAssertTrue(picture.rgb(20, 48) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(Int(size.width) * 2 - 20, 48) == (40, 90, 200))
        XCTAssertNil(LoomPixelImage.of(rgba: [1, 2, 3], width: 1, height: 1))
    }

    private var clock = 10.0
    private let media = "Media(\"moving\").frame(width: 224, height: 48)"

    private func moving(_ source: String, _ script: @escaping (SimpleLayer, () -> Void, (LoomPixelImage, Double, ((SimpleLayer) -> Void)?) -> Set<ObjectIdentifier>) -> Void) throws -> Data {
        let layer = SimpleLayer(frame: CGRect(origin: .zero, size: size)), box = SimpleLayer(frame: layer.frame), artwork = LoomHostedArtwork(box, playsMedia: false)
        var asked: Set<ObjectIdentifier> = []
        box.addSublayer(layer)
        try openWindow("Moving")
        hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        hold(LoomHostMotion.now, { [unowned self] in clock }) { LoomHostMotion.now = $0 }
        hold(LoomHostMotion.onNeedsWindowFrame, { asked.insert(ObjectIdentifier($0)) }) { LoomHostMotion.onNeedsWindowFrame = $0 }
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light, frame: layer.frame, trust: .app)
        view.hostedLayers = { $0.kind == .media ? artwork : nil }
        window.root.addSubview(view)
        layer.contents = try pictures().green
        return try captureData(size, 2, frame: { [self] scale in
            script(layer, { frame(Float(size.width), Float(size.height), Float(scale), clock) }) { picture, seconds, change in
                clock += seconds
                asked = []
                layer.contents = picture
                change?(layer)
                return asked
            }
        })
    }

    private var steps: [(Double) -> Double?] { RenderWindows.parts.values.flatMap(\.values) }

    func testAMovingPictureOfALayerIsPaintedAgainWithoutThePage() throws {
        let (red, green) = try pictures()
        let looks = [(media, true, 220), (media + ".offset(x: 4)", true, 220), (media + ".cornerRadius(24).clip()", true, 220), (media + ".blur(3)", false, 220), (media + ".mask { Rect().fill(\"#ffffff\").cornerRadius(8) }", false, 220),
                     ("ZStack { \(media) Rect().fill(\"#00ff00\").frame(width: 9, height: 9).offset(x: 40) }.opacity(0.5)", false, 237)]
        for (look, isAlone, shade) in looks {
            let picture = try XCTUnwrap(TestPNG.decode(moving("ZStack { \(look) }") { [self] _, page, arrive in
                page()
                XCTAssertFalse(arrive(green, 0.02, nil).isEmpty, look)
                page()
                XCTAssertEqual(steps.count, isAlone ? 1 : 0, look)
                XCTAssertEqual(arrive(red, 0.02, nil).isEmpty, isAlone, look)
                guard let step = steps.first else { return page() }
                XCTAssertEqual(step(0.02), 1.0 / 60, look)
                clock += 0.3
                XCTAssertNil(step(0.32), look)
                XCTAssertFalse(arrive(red, 0, nil).isEmpty, look)
                XCTAssertFalse(arrive(red, 0.02, nil).isEmpty, look)
                (0 ..< 3).forEach { _ in page() }
                XCTAssertTrue(arrive(red, 0.02, nil).isEmpty, look)
                page()
                XCTAssertFalse(arrive(red, 0.02, nil).isEmpty, "the host never stepped it")
            }))
            XCTAssertEqual(picture.rgb(224, 48).r, shade, accuracy: 2, look)
            if look.hasSuffix(".clip()") { XCTAssertTrue(picture.rgb(1, 1) == (255, 255, 255), look) }
        }
    }

    func testThePictureThatComesWithAChangeOrComesLastIsShown() throws {
        let (red, green) = try pictures(), other = LoomViewWindow(size: size)
        func cover(_ layer: SimpleLayer) {
            let mask = SimpleLayer(frame: CGRect(x: 60, y: 0, width: 60, height: 24))
            mask.backgroundColor = .black
            layer.mask = mask
        }
        let changes: [(name: String, change: ((SimpleLayer) -> Void)?)] = [
            ("nothing", nil), ("place", { $0.frame.origin.x = 60 }), ("size", { $0.frame.size.width = 60 }), ("opacity", { $0.opacity = 0.5 }), ("corners", { ($0.cornerRadius, $0.masksToBounds) = (12, true) }),
            ("mask", cover), ("another window", { other.root.layer?.addSublayer($0) })
        ]
        for (name, change) in changes {
            let shots = try [0.02, 1].map { gap in
                try moving(media) { [self] _, page, arrive in
                    page()
                    _ = arrive(green, 0.02, nil)
                    page()
                    let windows: [LoomViewWindow] = gap < 1 && change == nil ? [] : name == "another window" ? [window, other] : [window]
                    XCTAssertEqual(arrive(red, gap, change), Set(windows.map { ObjectIdentifier($0) }), name)
                    clock += 1
                    XCTAssertEqual(steps.map { $0(1) }, [nil], name)
                    page()
                }
            }
            XCTAssertEqual(shots[0], shots[1], name)
        }
    }

    func testAFilmOfAnySizeIsShownInItsOwnColors() throws {
        for (width, height) in [(1920, 1080), (2560, 1440), (3840, 2160), (2160, 3840)] {
            let video = LoomEffects.videoLayer()
            try openWindow("Film")
            let row = (0 ..< width).flatMap { $0 < width / 2 ? [20, 30, 220, 255] : [200, 90, 40, 255] as [UInt8] } + [UInt8](repeating: 0, count: 64)
            video.contents = LoomPixelImage(width: width, height: height, bytesPerRow: row.count, pixels: (0 ..< height).flatMap { _ in row })
            video.frame = CGRect(origin: .zero, size: size)
            let view = LoomLayerView(video)
            view.frame = video.frame
            window.root.addSubview(view)
            let picture = try capture()
            XCTAssertTrue(picture.rgb(210, 48) == (220, 30, 20), "\(width)x\(height)")
            XCTAssertTrue(picture.rgb(238, 48) == (40, 90, 200), "\(width)x\(height)")
        }
    }

    func testThePictureOfALayerFillsTheFrameItsGravityGivesIt() throws {
        let pixels = (0 ..< 64 * 64).flatMap { $0 % 64 < 32 ? [20, 30, 220, 255] : [200, 90, 40, 255] as [UInt8] }
        let gravities: [(LoomLayerGravity, edge: (Int, Int, Int), middle: (Int, Int, Int))] = [
            (.resize, (220, 30, 20), (220, 30, 20)), (.resizeAspect, (239, 239, 243), (220, 30, 20)), (.resizeAspectFill, (220, 30, 20), (220, 30, 20))
        ]
        for (gravity, edge, middle) in gravities {
            let layer = SimpleLayer(frame: CGRect(origin: .zero, size: size))
            layer.contents = LoomPixelImage(width: 64, height: 64, bytesPerRow: 256, pixels: pixels)
            layer.contentsGravity = gravity
            let view = LoomLayerView(layer)
            view.frame = layer.frame
            try openWindow("Layer", with: view)
            let picture = try capture()
            XCTAssertTrue(picture.rgb(8, 48) == edge, "\(gravity)")
            XCTAssertTrue(picture.rgb(184, 48) == middle, "\(gravity)")
        }
    }

    func testRowsSwitchBetweenPendingAndThemePictures() throws {
        let red = try solid([20, 30, 220, 255])
        var theme = LoomTheme.light
        theme.images = { $0 == "portrait" ? red : nil }
        let source = """
        VStack(spacing: 0) {
            for i in range(2) key i {
                HStack { Image("portrait").contentMode("stretch").frame(width: 112, height: 24) }
            }
        }.fillWidth().fillHeight()
        """
        for adding in [true, false] {
            try openWindow("Rows")
            let view = try show(theme, adding ? nil : Pending(), in: window, source: source)
            nextFrame = { turn in
                if turn == 3 { view.images = adding ? Pending() : nil }
                return turn < 6
            }
            let rows = try capture()
            for y in [24, 72] { XCTAssertTrue(rows.rgb(112, y) == (adding ? (255, 255, 255) : (220, 30, 20))) }
        }
    }

    private final class Album {
        var pictures: [String: LoomPixelImage] = [:]
        var asked: [String] = []
        var onAsk: (String) -> Void = { _ in }
        private let watched: [String]

        init(watching names: String...) {
            watched = names
            names.forEach(LoomImageNames.watch)
        }

        deinit { watched.forEach(LoomImageNames.unwatch) }

        var theme: LoomTheme {
            var theme = LoomTheme.light
            theme.imageScale = 2
            theme.images = { [unowned self] name in
                asked.append(name)
                onAsk(name)
                return pictures[name]
            }
            return theme
        }

        func arrive(_ picture: LoomPixelImage, as names: String...) {
            for name in names { pictures[name] = picture }
            LoomImageNames.invalidate(Set(names))
        }

        func takeAsked() -> [String] {
            defer { asked = [] }
            return asked.sorted()
        }
    }

    private func play(_ steps: [() -> Void]) throws -> (picture: TestPNG.Picture, asks: [Int]) {
        var asks = [0], drawn = 0
        LoomHostMotion.onNeedsFrame = { asks[asks.count - 1] += 1 }
        nextFrame = { _ in
            while asks[asks.count - 1] == drawn {
                guard asks.count <= steps.count else { return false }
                (asks, drawn) = (asks + [0], 0)
                steps[asks.count - 2]()
            }
            drawn = asks[asks.count - 1]
            return true
        }
        return (try capture(), Array(asks.dropFirst()))
    }

    private func draw() { loom_host_stage_frame(Float(size.width), Float(size.height), 1, LoomHostClock.now, frame) }

    private func handle(_ view: LoomView, _ name: String) throws -> UInt32 {
        guard case let .bitmap(id, _)? = (view.surface as? Screen)?.images.art(name) else { throw Failure("\(name) has no picture") }
        return id
    }

    private func shelf(_ names: String...) -> String {
        "HStack(spacing: 0) { " + names.map { "Image(\"\($0)\").contentMode(\"stretch\").frame(width: 28, height: 40)" }.joined(separator: " ") + " Spacer() }.fillWidth().fillHeight()"
    }

    private func seen(_ picture: TestPNG.Picture, _ places: Int...) -> [String] {
        places.map { place in
            switch picture.rgb(28 + 56 * place, 48) {
            case (220, 30, 20): return "red"
            case (30, 180, 20): return "green"
            case (230..., 230..., 230...): return "empty"
            case (60...200, 50...160, ..<40): return "mixed"
            case let other: return "\(other)"
            }
        }
    }

    private func pictures() throws -> (red: LoomPixelImage, green: LoomPixelImage) { (try solid([20, 30, 220, 255]), try solid([20, 180, 30, 255])) }

    func testALatePictureIsEmptyThenBlurredThenSharp() throws {
        let arrivals = try [2, 48].map { width in
            let row = (0..<width).flatMap { $0 < width / 2 ? [20, 30, 220, 255] : [20, 180, 30, 255] as [UInt8] }
            return try XCTUnwrap(LoomPixelImage(width: width, height: 2, bytesPerRow: width * 4, pixels: row + row))
        }
        for count in 0...2 {
            let album = Album(watching: "late")
            try openWindow("Late")
            _ = try show(album.theme, nil, in: window, source: shelf("late"))
            let (picture, asks) = try play(arrivals.prefix(count).map { arrived in { album.arrive(arrived, as: "late") } })
            XCTAssertEqual(asks, Array(repeating: 1, count: count))
            XCTAssertEqual(album.takeAsked(), Array(repeating: "late", count: count + 1))
            let left = picture.rgb(20, 48), right = picture.rgb(36, 48)
            switch count {
            case 0: XCTAssertTrue(left == (255, 255, 255) && right == (255, 255, 255), "\(left) \(right)")
            case 1: XCTAssertTrue((100...210).contains(left.r) && (40...110).contains(left.g) && right.r < left.r && right.g > left.g, "\(left) \(right)")
            default: XCTAssertTrue(left == (220, 30, 20) && right == (30, 180, 20), "\(left) \(right)")
            }
        }
    }

    func testOneCallBringsSeveralPicturesAndAsksForNothingElse() throws {
        let album = Album(watching: "a", "b", "c", "d"), (red, green) = try pictures()
        try openWindow("Late")
        _ = try show(album.theme, nil, in: window, source: shelf("a", "b", "c"))
        _ = try show(album.theme, nil, in: window, x: 112, source: shelf("b", "d"))
        var first: [String] = []
        let (picture, asks) = try play([{ (first, album.pictures["c"]) = (album.takeAsked(), green) }, { album.arrive(red, as: "a", "b") }])
        XCTAssertEqual(asks, [0, 2])
        XCTAssertEqual(first, ["a", "b", "b", "c", "d"])
        XCTAssertEqual(album.takeAsked(), ["a", "b", "b"])
        XCTAssertEqual(seen(picture, 0, 1, 2, 4, 5), ["red", "red", "empty", "red", "empty"])
    }

    func testAPictureThatNobodySeesNeedsNoFrameAndIsThereWhenItsViewReturns() throws {
        let album = Album(watching: "late", "hidden"), (red, green) = try pictures()
        try openWindow("Late")
        let view = try show(album.theme, nil, in: window, source: shelf("late", "plain"))
        var gone: LoomView? = try show(album.theme, nil, in: window, x: 112, source: shelf("late"))
        let (picture, asks) = try play([
            { album.arrive(red, as: "hidden") },
            { album.arrive(red, as: "plain") },
            { [view, gone].forEach { $0?.isHidden = true } },
            { album.arrive(green, as: "late") },
            { view.removeFromSuperview() },
            { gone?.removeFromSuperview() },
            { gone = nil },
            { album.arrive(red, as: "late") },
            {
                view.isHidden = false
                self.window.root.addSubview(view)
            }
        ])
        XCTAssertEqual([asks[0], asks[1], asks[3], asks[7]], [0, 0, 0, 0])
        XCTAssertGreaterThan(asks[8], 0)
        XCTAssertEqual(seen(picture, 0, 1, 4), ["red", "red", "empty"])
        XCTAssertEqual(album.takeAsked(), ["late", "late", "late", "plain", "plain"])
    }

    func testAPictureMayArriveBeforeItsViewTwiceOrWhileAFrameIsMade() throws {
        let album = Album(watching: "a", "b"), (red, green) = try pictures(), window = LoomViewWindow(size: size)
        album.arrive(red, as: "a")
        try DesktopStage(window, title: "Late").show()
        let view = try show(album.theme, nil, in: window, source: shelf("a", "b"))
        XCTAssertEqual(seen(try capture(), 0, 1), ["red", "empty"])
        XCTAssertEqual(album.takeAsked(), ["a", "b"])
        view.theme = album.theme
        let (picture, asks) = try play([
            {
                album.arrive(green, as: "a")
                album.arrive(red, as: "b")
                album.arrive(green, as: "b")
            },
            {
                album.onAsk = { name in
                    guard name == "b" else { return }
                    album.onAsk = { _ in }
                    album.arrive(red, as: "a")
                }
                LoomImageNames.invalidate(["b"])
            }
        ])
        XCTAssertEqual(asks, [3, 2])
        XCTAssertEqual(seen(picture, 0, 1), ["red", "green"])
        XCTAssertEqual(album.takeAsked(), ["a", "a", "a", "b", "b", "b"])
    }

    func testOnlyTheLastUnwatchLetsGoAndAShownPictureStaysUntilItIsGone() throws {
        let (red, green) = try pictures()
        for ends in [true, false] {
            let album = Album(watching: "late", "late"), window = LoomViewWindow(size: size)
            album.pictures["late"] = green
            try DesktopStage(window, title: "Late").show()
            let view = try show(album.theme, nil, in: window, source: "state shown = true\nstate step = 0\nZStack { if shown { \(shelf("late")) } Rect().frame(width: step, height: 1) }.fillWidth().fillHeight()")
            let screen = try XCTUnwrap(view.surface as? Screen)
            var id: UInt32 = 0, isKept: [Bool] = []
            let (picture, asks) = try play([
                { LoomImageNames.unwatch("late") },
                { album.arrive(red, as: "late") },
                {
                    if case let .bitmap(shown, _)? = screen.images.art("late") { id = shown }
                    album.pictures = [:]
                    LoomImageNames.unwatch("late")
                    LoomImageNames.forget(["late"])
                },
                { view.runtime.set("step", .int(1)) },
                { isKept.append(loom_image_width(id) > 0) },
                { if ends { view.runtime.set("shown", .bool(false)) } },
                { view.runtime.set("step", .int(2)) },
                { isKept.append(loom_image_width(id) > 0) }
            ])
            XCTAssertEqual([asks[0], asks[1], asks[2]], [0, 1, 0])
            XCTAssertEqual(isKept, [true, !ends])
            XCTAssertEqual(seen(picture, 0), [ends ? "empty" : "red"])
            XCTAssertEqual(album.takeAsked(), ["late", "late"])
        }
    }

    func testALatePictureAsksForAFrameOfItsOwnWindow() throws {
        let album = Album(watching: "a", "b"), (red, green) = try pictures(), other = HostWindow(id: 7)
        Desktop.windows[7] = other
        defer { Desktop.windows[7] = nil }
        var asks: [UInt32] = [], views: [LoomView] = []
        LoomHostMotion.onNeedsFrame = { asks.append(Desktop.window.id) }
        for (window, name) in [(Desktop.main, "a"), (other, "b")] {
            let root = LoomViewWindow(size: size)
            try window.perform {
                try DesktopStage(root, title: name).show()
                views.append(try show(album.theme, nil, in: root, source: shelf(name)))
                draw()
            }
        }
        asks = []
        album.arrive(red, as: "b")
        album.arrive(red, as: "a")
        XCTAssertEqual(asks, [7, 0])
        [Desktop.main, other].forEach { $0.perform { draw() } }
        XCTAssertEqual(album.takeAsked(), ["a", "a", "b", "b"])
        let ids = [try handle(views[0], "a"), try handle(views[1], "b")]
        other.ended()
        Desktop.windows[7] = nil
        asks = []
        ["a", "b"].forEach(LoomImageNames.unwatch)
        XCTAssertEqual(ids.map { loom_image_width($0) > 0 }, [true, false])
        LoomImageNames.watch("b")
        album.arrive(green, as: "b")
        XCTAssertEqual(asks, [])
    }

    func testAViewThatNoWindowDrawsLetsGoOfAForgottenPicture() throws {
        let (red, _) = try pictures()
        let ways: [(name: String, needsFrame: Bool, leave: (LoomView, LoomHostView) -> Void)] = [
            ("hidden", false, { view, _ in view.isHidden = true }),
            ("on a hidden page", false, { _, page in page.isHidden = true }),
            ("out of its window", false, { view, _ in view.removeFromSuperview() }),
            ("on a covered page", false, { _, page in page.removeFromSuperview() }),
            ("scrolled away", true, { view, _ in view.frame.origin.x = 400 }),
            ("transparent", true, { _, page in page.alphaValue = 0 })
        ]
        var asks = 0
        LoomHostMotion.onNeedsFrame = { asks += 1 }
        for (way, needsFrame, leave) in ways {
            for (isWatched, isForgottenFirst) in [(true, false), (true, true), (false, false), (false, true)] {
                let album = Album(), window = LoomViewWindow(size: size), page = LoomHostView(frame: CGRect(origin: .zero, size: size))
                if isWatched { LoomImageNames.watch("late") }
                album.pictures["late"] = red
                window.root.addSubview(page)
                try DesktopStage(window, title: "Late").show()
                let kept = try show(album.theme, nil, in: window, x: 112, source: shelf("late")), gone = try show(album.theme, nil, in: window, source: shelf("late"))
                page.addSubview(gone)
                draw()
                let ids = [try handle(kept, "late"), try handle(gone, "late")]
                func forget() {
                    album.pictures = [:]
                    let before = asks
                    if isWatched { LoomImageNames.unwatch("late") } else { LoomImageNames.forget(["late"]) }
                    XCTAssertEqual(asks, before, way)
                }
                if isForgottenFirst {
                    forget()
                    XCTAssertEqual(ids.map { loom_image_width($0) > 0 }, [true, true], way)
                    leave(gone, page)
                    draw()
                } else {
                    leave(gone, page)
                    if needsFrame { draw() }
                    forget()
                }
                XCTAssertEqual(ids.map { loom_image_width($0) > 0 }, [true, false], "\(way) \(isWatched) \(isForgottenFirst)")
                for _ in 0..<3 { draw() }
                XCTAssertGreaterThan(loom_image_width(ids[0]), 0, way)
                XCTAssertEqual(album.takeAsked(), ["late", "late"], way)
            }
        }
    }

    func testAViewIsListedUnderANameOnlyWhileItKeepsThePicture() throws {
        let album = Album(watching: "late")
        try openWindow("Late")
        var views = try [0, 112].map { try show(album.theme, nil, in: window, x: $0, source: shelf("late")) }
        func listed() -> Int? { Screen.askers["late"]?.count }
        XCTAssertNil(listed())
        draw()
        XCTAssertEqual(listed(), 2)
        views[0].isHidden = true
        LoomImageNames.forget(["late"])
        XCTAssertEqual(listed(), 1)
        views[1].theme = album.theme
        XCTAssertNil(listed())
        views[0].isHidden = false
        draw()
        XCTAssertEqual(listed(), 2)
        views.forEach { $0.removeFromSuperview() }
        views = []
        for _ in 0..<2 { draw() }
        XCTAssertNil(listed())
    }

    private func layer(_ theme: LoomTheme, isMasked: Bool, source: String) throws -> (host: LoomLayerHost, box: SimpleLayer) {
        let page = LoomHostView(frame: CGRect(origin: .zero, size: size)), box = SimpleLayer(frame: page.bounds)
        let host = LoomLayerHost(document: try LoomCompiler.compile(source), theme: theme, size: CGSize(width: 112, height: 48), trust: .app)
        box.addSublayer(host.layer)
        if isMasked {
            let mask = LoomEffects.shapeLayer(scale: 1)
            mask.path = LoomEffects.ellipsesPath([CGRect(x: 0, y: 0, width: 112, height: 48)])
            box.mask = mask
        }
        try XCTUnwrap(page.layer).addSublayer(box)
        try openWindow("Late", with: page)
        return (host, box)
    }

    func testALatePictureReachesADocumentInALayerAlsoUnderAMask() throws {
        let (red, green) = try pictures()
        for isMasked in [false, true] {
            let album = Album(watching: "late"), (host, box) = try layer(album.theme, isMasked: isMasked, source: shelf("late"))
            let (picture, asks) = try play([
                { album.arrive(green, as: "late") },
                { album.arrive(red, as: "late") },
                { host.layer.removeFromSuperlayer() },
                { album.arrive(green, as: "late") },
                { box.addSublayer(host.layer) },
                { album.arrive(red, as: "late") }
            ])
            XCTAssertEqual([asks[0], asks[1], asks[3], asks[5]], [1, 1, 0, 1], "\(isMasked)")
            XCTAssertEqual(seen(picture, 0, 1), ["red", "empty"], "\(isMasked)")
        }
    }

    func testALatePictureUnderAMaskAsksForAFrameOfItsOwnWindow() throws {
        let album = Album(watching: "late"), red = try pictures().red, other = HostWindow(id: 7), page = LoomHostView(frame: CGRect(origin: .zero, size: size)), box = SimpleLayer(frame: page.bounds)
        Desktop.windows[7] = other
        defer { Desktop.windows[7] = nil }
        let host = LoomLayerHost(document: try LoomCompiler.compile(shelf("late")), theme: album.theme, size: CGSize(width: 112, height: 48), trust: .app)
        let mask = LoomEffects.shapeLayer(scale: 1)
        mask.path = LoomEffects.ellipsesPath([CGRect(x: 0, y: 0, width: 112, height: 48)])
        box.mask = mask
        box.addSublayer(host.layer)
        try XCTUnwrap(page.layer).addSublayer(box)
        try other.perform {
            try openWindow("Late", with: page)
            frame(Float(size.width), Float(size.height), 1, LoomHostClock.now)
        }
        XCTAssertEqual(album.takeAsked(), ["late"])
        var asks: [UInt32] = []
        LoomHostMotion.onNeedsFrame = { asks.append(Desktop.window.id) }
        withExtendedLifetime(host) { album.arrive(red, as: "late") }
        XCTAssertTrue(asks.contains(7), "\(asks)")
    }

    func testADocumentInALayerLetsGoOfAForgottenPictureItNoLongerShows() throws {
        let (red, _) = try pictures(), source = "state shown = true\nZStack { if shown { \(shelf("late")) } }.fillWidth().fillHeight()"
        for (isMasked, isRemovedFirst) in [(false, false), (false, true), (true, false), (true, true)] {
            let album = Album(watching: "late"), (host, _) = try layer(album.theme, isMasked: isMasked, source: source)
            album.arrive(red, as: "late")
            draw()
            let id = try handle(host.view, "late")
            if isRemovedFirst { host.layer.removeFromSuperlayer() }
            LoomImageNames.unwatch("late")
            if !isRemovedFirst {
                for _ in 0..<3 { draw() }
                XCTAssertGreaterThan(loom_image_width(id), 0, "\(isMasked)")
                host.view.runtime.set("shown", .bool(false))
                for _ in 0..<3 { draw() }
            }
            XCTAssertEqual(loom_image_width(id), 0, "\(isMasked) \(isRemovedFirst)")
            XCTAssertEqual(album.takeAsked(), ["late"])
        }
    }

    func testASnapshotOfAViewInAWindowIsNoFrameOfItsOwn() throws {
        let (red, _) = try pictures()
        let source = """
        import effects
        on go() { effects.play("late", "row", ["size": 40, "duration": 100]) }
        ZStack { Rect().frame(width: 60, height: 40).id("row") }.fillWidth().fillHeight()
        """
        for isInLayer in [false, true] {
            let album = Album(watching: "late"), window = LoomViewWindow(size: size)
            album.pictures["late"] = red
            let host = isInLayer ? try layer(album.theme, isMasked: false, source: source).host : nil
            if !isInLayer { try DesktopStage(window, title: "Late").show() }
            let view = try host?.view ?? show(album.theme, nil, in: window, source: source)
            draw()
            XCTAssertTrue(view.runtime.handle("go", []))
            draw()
            let id = try handle(view, "late")
            LoomImageNames.unwatch("late")
            withExtendedLifetime(host) {
                for _ in 0..<3 {
                    draw()
                    XCTAssertNotNil(view.snapshotImage(scale: 1))
                }
            }
            XCTAssertGreaterThan(loom_image_width(id), 0, "\(isInLayer)")
            XCTAssertEqual(album.takeAsked(), ["late"], "\(isInLayer)")
        }
    }

    func testALatePictureReachesAViewInARowOfAnotherDocument() throws {
        let album = Album(watching: "late"), (red, _) = try pictures()
        try openWindow("Late")
        let inner = LoomView(document: try LoomCompiler.compile(shelf("late")), theme: album.theme, trust: .app)
        let list = "state step = 0\nVStack(spacing: 0) { Rect().frame(width: step, height: 1) for i in range(2) key i { HStack(spacing: 0) { if i == 0 { Media(\"slot\").frame(width: 112, height: 40) } else { Rect().frame(width: 20, height: 4) } } } }.fillWidth().fillHeight()"
        let outer = try show(.light, nil, in: window, source: list)
        outer.media = { _, _ in LoomViewSlot(inner) }
        let (picture, asks) = try play((1...4).map { step in { outer.runtime.set("step", .int(step)) } } + [{ album.arrive(red, as: "late") }])
        XCTAssertEqual(asks.last, 1)
        XCTAssertEqual(seen(picture, 0, 1), ["red", "empty"])
        XCTAssertEqual(album.takeAsked(), ["late", "late"])
    }

    func testALatePictureReachesAWindowOverlayAndAViewHandedToAnotherHost() throws {
        let (red, green) = try pictures(), slot = "Media(\"slot\").frame(width: 28, height: 40).id(\"slot\")"
        for (count, places) in [(1, ["red", "red", "empty"]), (3, ["red", "empty", "green"]), (5, ["empty", "empty", "green"])] {
            let album = Album(watching: "late", "flying")
            try openWindow("Late")
            let presenter = try show(album.theme, nil, in: window, x: 112, source: "HStack(spacing: 0) { \(slot) Spacer() }.fillWidth().fillHeight()")
            presenter.media = { _, _ in LoomViewSlot(LoomHostView(frame: .zero)) }
            let flying = LoomView(document: try LoomCompiler.compile(shelf("flying")), theme: album.theme, trust: .app)
            let page = "HStack(spacing: 0) { Image(\"late\").contentMode(\"stretch\").frame(width: 28, height: 40) \(slot) Spacer() }.fillWidth().fillHeight()"
            let overlay = try XCTUnwrap(presenter.presentWindowOverlay(try LoomCompiler.compile(page), media: { _, _ in LoomViewSlot(flying) }))
            let (picture, asks) = try play(Array([
                { album.arrive(red, as: "late", "flying") },
                { XCTAssertTrue(overlay.handOff(elementId: "slot", to: presenter, elementId: "slot")) },
                { album.arrive(green, as: "flying") },
                { overlay.close() },
                { album.arrive(green, as: "late") }
            ].prefix(count)))
            XCTAssertEqual(seen(picture, 0, 1, 4), places)
            XCTAssertEqual(stride(from: 0, to: count, by: 2).map { asks[$0] > 0 }, Array([true, true, false].prefix((count + 1) / 2)))
            XCTAssertEqual(album.takeAsked(), Array(repeating: "flying", count: count > 1 ? 3 : 2) + ["late", "late"])
        }
    }

    func testASnapshotShowsWhatHasArrived() throws {
        let album = Album(watching: "late"), (red, _) = try pictures()
        try openWindow("Late")
        let view = try show(album.theme, nil, in: window, source: shelf("late"))
        func ink() throws -> [UInt8] {
            let image = try XCTUnwrap(view.snapshotImage(scale: 1))
            return Array(image.pixels[(24 * image.bytesPerRow + 14 * 4)...].prefix(4))
        }
        loom_host_stage_frame(Float(size.width), Float(size.height), 1, LoomHostClock.now, frame)
        XCTAssertEqual(try ink(), [0, 0, 0, 0])
        album.arrive(red, as: "late")
        XCTAssertEqual(try ink(), [20, 30, 220, 255])
    }

    private final class Peers: LoomImageSource {
        private(set) var asked: [String] = []
        private var pending: [(name: String, scale: CGFloat, update: (LoomPixelImage?, Bool) -> Void)] = []
        private let answersEmpty: Bool

        init(answersEmpty: Bool = false) { self.answersEmpty = answersEmpty }

        func handles(_ name: String) -> Bool { name.hasPrefix("peer:") }
        func contentIdentity(_ name: String) -> String { String(name.prefix { $0 != "@" }) }
        func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            asked.append("\(name) \(Int(size.width))" + (scale == 2 ? "" : " at \(scale)"))
            pending.append((name, scale, update))
            if answersEmpty { update(nil, false) }
            return LoomImageRequest {}
        }

        func deliver(_ picture: LoomPixelImage?, to name: String, animated: Bool = false, at scale: CGFloat? = nil) {
            for request in pending where request.name == name && request.scale == scale ?? request.scale { request.update(picture, animated) }
        }
    }

    private enum Step {
        case asks(String, side: Int = 40)
        case arrives(String, String?, animated: Bool = false)
        case passes(Double)
        case moves(Float)
    }

    private func shown(_ modifiers: String = "", over other: String = "", inRow: Bool = false, from scale: Float? = nil, answersEmpty: Bool = false, after steps: [Step]) throws -> (color: String, asked: [String], replayed: Int, pixel: (r: Int, g: Int, b: Int), wake: Double?) {
        let image = "Image(name).contentMode(\"stretch\").frame(width: side, height: 40)" + modifiers
        let body = inRow ? "ScrollView { List(spacing: 0) { for i in range(9) key i { HStack(spacing: 0) { \(image) Spacer() } } } }" : "ZStack(alignment: .topLeading) { \(other) \(image) }"
        let window = LoomViewWindow(size: size), peers = Peers(answersEmpty: answersEmpty), (red, green) = try pictures()
        try DesktopStage(window, title: "Peers").show()
        let view = try show(.light, peers, in: window, source: "state name = \"peer:1\"\nstate side = 40\n\(body).fillWidth().fillHeight()")
        (shownTime, shownScale) = (1, scale)
        LoomHostMotion.now = { self.shownTime ?? LoomHostClock.now }
        nextFrame = { index in
            guard index < steps.count else { return false }
            switch steps[index] {
            case let .asks(name, side):
                view.runtime.set("name", .string(name))
                view.runtime.set("side", .int(side))
            case let .arrives(name, color, animated): peers.deliver(color.map { $0 == "red" ? red : green }, to: name, animated: animated, at: self.shownScale.map { CGFloat($0) })
            case let .passes(seconds): self.shownTime = (self.shownTime ?? 0) + seconds
            case let .moves(scale): self.shownScale = scale
            }
            return true
        }
        let picture = try capture(), painter = (view.surface as? Screen)?.painter
        return (seen(picture, 0)[0], peers.asked, painter?.replayed ?? 0, picture.rgb(28, 48), painter?.wake)
    }

    func testANewVersionIsAskedForAndReplacesTheOldOneWithoutAFadeWhenItArrives() throws {
        let hosted = ".crossfade(0.2, hosted: true)"
        for (modifiers, inRow) in [("", false), ("", true), (hosted, false), (hosted, true), (".holdsFirst()", false)] {
            let label = "\(modifiers) in a row: \(inRow)", waiting: [Step] = [.arrives("peer:1", "red"), .asks("peer:1@large")] + Array(repeating: .passes(0.25), count: 4)
            let old = try shown(modifiers, inRow: inRow, after: waiting)
            XCTAssertEqual(old.color, "red", label)
            XCTAssertEqual(old.asked, ["peer:1 40", "peer:1@large 40"], label)
            if inRow, modifiers.isEmpty { XCTAssertGreaterThan(old.replayed, 0, label) }
            XCTAssertEqual(try shown(modifiers, inRow: inRow, after: waiting + [.arrives("peer:1@large", "green")]).color, "green", label)
            XCTAssertEqual(try shown(modifiers, inRow: inRow, after: waiting + [.arrives("peer:1@large", nil)]).color, "empty", label)
        }
    }

    func testAPictureStaysWhileItsNewSizeLoads() throws {
        for inRow in [false, true] {
            let waiting: [Step] = [.arrives("peer:1", "red"), .asks("peer:1", side: 48)] + Array(repeating: .passes(0.25), count: 4)
            let old = try shown(inRow: inRow, after: waiting)
            XCTAssertEqual(old.color, "red", "in a row: \(inRow)")
            XCTAssertEqual(old.asked, ["peer:1 40", "peer:1 48"], "in a row: \(inRow)")
            if inRow { XCTAssertGreaterThan(old.replayed, 0) }
            XCTAssertEqual(try shown(inRow: inRow, after: waiting + [.arrives("peer:1", "green")]).color, "green", "in a row: \(inRow)")
        }
    }

    func testAPictureStaysWhileAnotherScaleLoadsAndIsReplacedWithoutAFade() throws {
        for (inRow, answersEmpty) in [(false, false), (false, true), (true, false), (true, true)] {
            let label = "in a row: \(inRow), empty at once: \(answersEmpty)", moved: [Step] = [.arrives("peer:1", "red"), .moves(2)]
            func after(_ steps: Step...) throws -> (color: String, asked: [String], replayed: Int) {
                let end = try shown(inRow: inRow, from: 1, answersEmpty: answersEmpty, after: moved + steps)
                return (end.color, end.asked, end.replayed)
            }
            let waiting = try after(.passes(0.25), .passes(0.25), .passes(0.25), .passes(0.25))
            XCTAssertEqual(waiting.color, "red", label)
            XCTAssertEqual(waiting.asked, ["peer:1 40 at 1.0", "peer:1 40"], label)
            if inRow { XCTAssertGreaterThan(waiting.replayed, 0, label) }
            let further = try after(.passes(0.25), .moves(1.5), .passes(0.25))
            XCTAssertEqual(further.color, "red", label)
            XCTAssertEqual(further.asked, ["peer:1 40 at 1.0", "peer:1 40", "peer:1 40 at 1.5"], label)
            XCTAssertEqual(try after(.moves(1.5), .arrives("peer:1", "green")).color, "green", label)
            XCTAssertEqual(try after(.arrives("peer:1", nil)).color, "red", label)
            XCTAssertEqual(try after(.arrives("peer:1", "green", animated: true)).color, "green", label)
            XCTAssertEqual(try after(.arrives("peer:1", "green"), .arrives("peer:1", "red", animated: true), .passes(0.1)).color, "mixed", label)
            XCTAssertEqual(try after(.arrives("peer:1", "green"), .arrives("peer:1", nil)).color, "empty", label)
        }
    }

    func testARunningFadeOutlivesAnotherScale() throws {
        let fading: [Step] = [.arrives("peer:1", "red"), .arrives("peer:1", "green", animated: true), .passes(0.1), .moves(2)]
        func color(_ steps: Step...) throws -> String { try shown(from: 1, after: fading + steps).color }
        XCTAssertEqual(try color(), "mixed")
        XCTAssertEqual(try color(.arrives("peer:1", "green")), "mixed")
        XCTAssertEqual(try color(.arrives("peer:1", "green"), .passes(0.2)), "green")
    }

    func testThePictureOfARowKeepsAPictureOfAnotherScaleAtItsSizeInPoints() throws {
        let window = LoomViewWindow(size: size), peers = Peers(), (red, green) = try pictures()
        try DesktopStage(window, title: "Row").show()
        let row = "HStack(spacing: 0) { Image(\"peer:1\").contentMode(\"center\").frame(width: 48, height: 40) Spacer() }.id(\"row\\(i)\")"
        let view = try show(.light, peers, in: window, source: "ScrollView { List(spacing: 0) { for i in range(9) key i { \(row) } } }.fillWidth().fillHeight()")
        func draw(_ scale: Float) {
            for _ in 0..<3 { loom_host_stage_frame(Float(size.width), Float(size.height), scale, LoomHostClock.now, frame) }
        }
        func ink(_ x: Int, _ y: Int) throws -> [UInt8] {
            let screen = try XCTUnwrap(view.surface as? Screen)
            let element = try XCTUnwrap(view.element(id: "row0"))
            let image = try XCTUnwrap(screen.picture(of: element, scale: 1))
            return Array(image.pixels[(y * image.bytesPerRow + x * 4)...].prefix(4))
        }
        draw(1)
        peers.deliver(red, to: "peer:1")
        for scale in [1, 2, 1.5] as [Float] {
            draw(scale)
            XCTAssertEqual(try ink(4, 10), [20, 30, 220, 255], "\(scale)")
            XCTAssertEqual(try ink(24, 20), [20, 30, 220, 255], "\(scale)")
            XCTAssertEqual(try ink(24, 4), [0, 0, 0, 0], "\(scale)")
        }
        peers.deliver(green, to: "peer:1", at: 1.5)
        draw(1.5)
        XCTAssertEqual(try ink(24, 20), [20, 180, 30, 255])
        XCTAssertEqual(try ink(4, 10), [0, 0, 0, 0])
    }

    func testAPictureOfAnotherScaleStaysOnlyAsLongAsItIsShown() throws {
        let peers = Peers(), (red, green) = try pictures()
        try openWindow("Kept")
        let view = try show(.light, peers, in: window, source: shelf("peer:1"))
        func draw(_ scale: Float, _ count: Int = 130) {
            for _ in 0..<count { frame(Float(size.width), Float(size.height), scale, LoomHostClock.now) }
        }
        func picture() throws -> HostPicture { try XCTUnwrap(stage.picture("peer:1", CGSize(width: 28, height: 40), mode: "stretch", of: view)) }
        draw(1, 1)
        peers.deliver(red, to: "peer:1")
        draw(1, 1)
        let old = try picture()
        XCTAssertFalse(old.isLent)
        for scale in [2, 1.5] as [Float] {
            draw(scale)
            let shown = try picture()
            XCTAssertEqual(shown.id, old.id, "\(scale)")
            XCTAssertEqual(shown.scale, 1, "\(scale)")
            XCTAssertTrue(shown.isLent, "\(scale)")
        }
        XCTAssertGreaterThan(loom_image_width(old.id), 0)
        peers.deliver(green, to: "peer:1", at: 1.5)
        draw(1.5)
        let sharp = try picture()
        XCTAssertNotEqual(sharp.id, old.id)
        XCTAssertEqual(sharp.scale, 1.5)
        XCTAssertFalse(sharp.isLent)
        XCTAssertEqual(loom_image_width(old.id), 0)
        XCTAssertGreaterThan(loom_image_width(sharp.id), 0)
    }

    func testEachContentModeKeepsItsOwnPictureWhileAnotherScaleLoads() throws {
        let window = LoomViewWindow(size: size), shaping = Shaping(try solid([20, 30, 220, 255]))
        try DesktopStage(window, title: "Modes").show()
        let source = """
        ZStack(alignment: .topLeading) {
            Image("portrait").contentMode("fit").frame(width: 48, height: 48)
            Image("portrait").contentMode("fill").frame(width: 48, height: 48).margin(leading: 56)
        }.fillWidth().fillHeight()
        """
        _ = try show(.light, shaping, in: window, source: source)
        (shownTime, shownScale) = (1, 1)
        nextFrame = { index in
            shaping.isSilent = true
            self.shownScale = 2
            return index == 0
        }
        let picture = try capture()
        XCTAssertTrue(picture.rgb(48, 48) == (220, 30, 20))
        XCTAssertTrue(picture.rgb(48, 8) == (255, 255, 255))
        XCTAssertTrue(picture.rgb(160, 8) == (220, 30, 20))
    }

    func testBorrowedPictureSurvivesItsSourceForTheNextFrame() throws {
        let window = LoomViewWindow(size: size)
        let stage = try DesktopStage(window, title: "Borrow")
        let view = try show(.light, nil, in: window)
        weak var marker: Peers?
        let picture: HostPicture
        do {
            let peers = Peers()
            marker = peers
            view.images = peers
            _ = stage.picture("peer:1", size, mode: "fit", of: view)
            peers.deliver(try solid([20, 30, 220, 255]), to: "peer:1")
            picture = try XCTUnwrap(stage.picture("peer:1@large", size, mode: "fit", of: view))
            XCTAssertTrue(picture.isLent)
            view.images = nil
        }
        XCTAssertNil(marker)
        stage.arrange(in: size, scale: 1, time: 0)
        XCTAssertGreaterThan(loom_image_width(picture.id), 0)
    }

    func testAPendingVersionBorrowsThePictureOfItsNameElseOfItsSizeElseTheNewest() throws {
        let other = "Image(\"peer:1\").contentMode(\"stretch\").frame(width: 50, height: 40).margin(leading: 60)"
        let large: [Step] = [.arrives("peer:1", "red"), .asks("peer:1@large"), .arrives("peer:1@large", "green")]
        let borrowed: [(Step, String)] = [(.asks("peer:1@large", side: 48), "green"), (.asks("peer:1@huge"), "green"), (.asks("peer:1@huge", side: 50), "red")]
        for (next, color) in borrowed {
            XCTAssertEqual(try shown(over: other, after: large + [next]).color, color, "\(next)")
        }
    }

    func testAHostedCrossfadeWaitsForTheNextPictureAndThenFades() throws {
        let hosted = ".crossfade(0.2, hosted: true)"
        for inRow in [false, true] {
            let waiting: [Step] = [.arrives("peer:1", "red"), .asks("peer:2"), .passes(1)]
            func color(_ steps: Step...) throws -> String { try shown(hosted, inRow: inRow, after: waiting + steps).color }
            XCTAssertEqual(try color(), "red", "in a row: \(inRow)")
            XCTAssertEqual(try color(.arrives("peer:2", "green")), "red", "in a row: \(inRow)")
            XCTAssertEqual(try color(.arrives("peer:2", "green"), .passes(0.1)), "mixed", "in a row: \(inRow)")
            XCTAssertEqual(try color(.arrives("peer:2", "green"), .passes(0.3)), "green", "in a row: \(inRow)")
            XCTAssertEqual(try color(.arrives("peer:2", nil)), "empty", "in a row: \(inRow)")
        }
        XCTAssertEqual(try shown(hosted, after: [.arrives("peer:1", "red"), .asks("peer:2", side: 0)]).asked, ["peer:1 40"])
        XCTAssertEqual(try shown(hosted, after: [.asks("peer:2"), .arrives("peer:2", "green")]).color, "green")
    }

    func testANewVersionOfTheIncomingPictureKeepsItsFadeGoing() throws {
        let fading: [Step] = [.arrives("peer:1", "red"), .asks("peer:2"), .arrives("peer:2", "green"), .passes(0.05), .asks("peer:2@large")]
        XCTAssertEqual(try shown(".crossfade(0.2, hosted: true)", after: fading + [.arrives("peer:2@large", "green"), .passes(0.05)]).color, "mixed")
    }

    func testAnotherPictureWithoutAHostedFadeLeavesNothingWhileItLoads() throws {
        for modifiers in ["", ".crossfade(0.2)"] {
            let empty = try shown(modifiers, after: [.arrives("peer:1", "red"), .asks("peer:2", side: 48)])
            XCTAssertEqual(empty.color, "empty", modifiers)
            XCTAssertEqual(empty.asked, ["peer:1 40", "peer:2 48"], modifiers)
        }
    }

    func testANewTintOfTheSamePictureDoesNotFade() throws {
        let tinted = ".crossfade(0.2, hosted: true).tint(side == 40 ? \"#1eb414\" : \"#dc1e14\")"
        let steps: [Step] = [.arrives("peer:1", "red"), .asks("peer:1", side: 48), .arrives("peer:1", "red"), .passes(0.1)]
        XCTAssertEqual(try shown(tinted, after: Array(steps.prefix(1))).color, "green")
        XCTAssertEqual(try shown(tinted, after: steps).color, "red")
    }

    func testAPictureThatItsSourceAnimatesFadesInEvenlyOverTheOneBefore() throws {
        for inRow in [false, true] {
            let label = "in a row: \(inRow)", red = Step.arrives("peer:1", "red"), green = Step.arrives("peer:1", "green", animated: true)
            func color(_ steps: Step...) throws -> String { try shown(inRow: inRow, after: [red] + steps).color }
            XCTAssertEqual(try color(green), "red", label)
            for (seconds, r, g) in [(0.05, 172, 68), (0.15, 78, 142)] {
                let pixel = try shown(inRow: inRow, after: [red, green, .passes(seconds)]).pixel
                XCTAssertTrue(abs(pixel.r - r) <= 4 && abs(pixel.g - g) <= 4 && abs(pixel.b - 20) <= 4, "\(label) after \(seconds): \(pixel)")
            }
            XCTAssertEqual(try color(green, .passes(0.3)), "green", label)
            XCTAssertEqual(try color(.arrives("peer:1", "green")), "green", label)
            XCTAssertEqual(try color(green, .passes(0.1), .arrives("peer:1", nil)), "empty", label)
            XCTAssertEqual(try color(.arrives("peer:1", nil), green), "green", label)
            XCTAssertEqual(try shown(inRow: inRow, after: [green]).color, "green", label)
        }
    }

    func testANewVersionOrSizeFadesOnlyWhenItsSourceAnimatesIt() throws {
        for (name, side) in [("peer:1@large", 40), ("peer:1", 48)] {
            func color(animated: Bool) throws -> String {
                try shown(after: [.arrives("peer:1", "red"), .asks(name, side: side), .arrives(name, "green", animated: animated), .passes(0.1)]).color
            }
            XCTAssertEqual(try color(animated: true), "mixed", "\(name) \(side)")
            XCTAssertEqual(try color(animated: false), "green", "\(name) \(side)")
        }
    }

    func testARunningFadeOutlivesAPlainPictureAndANewSizeButNotAnotherAnimatedOne() throws {
        let fading: [Step] = [.arrives("peer:1", "red"), .arrives("peer:1", "green", animated: true), .passes(0.1)]
        func color(_ steps: Step...) throws -> String { try shown(after: fading + steps).color }
        XCTAssertEqual(try color(.arrives("peer:1", "green")), "mixed")
        XCTAssertEqual(try color(.asks("peer:1", side: 48)), "mixed")
        XCTAssertEqual(try color(.asks("peer:1", side: 48), .arrives("peer:1", "green")), "mixed")
        XCTAssertEqual(try color(.asks("peer:1", side: 48), .arrives("peer:1", "green"), .passes(0.2)), "green")
        XCTAssertEqual(try color(.arrives("peer:1", "red", animated: true)), "green")
        XCTAssertEqual(try color(.arrives("peer:1", "red", animated: true), .passes(0.15)), "mixed")
        XCTAssertEqual(try color(.arrives("peer:1", "red", animated: true), .passes(0.3)), "red")
    }

    func testAnArrivingPictureAsksForFramesOnlyWhileItFades() throws {
        for inRow in [false, true] {
            func after(_ times: [Double], animated: Bool = true) throws -> (replayed: Int, wake: Double?) {
                let resting: [Step] = [.arrives("peer:1", "red")] + Array(repeating: .passes(0.25), count: 4)
                let shown = try shown(inRow: inRow, after: resting + [.arrives("peer:1", "green", animated: animated)] + times.map { Step.passes($0) })
                return (shown.replayed, shown.wake)
            }
            let label = "in a row: \(inRow)", ended = try after([0.1, 0.2])
            for times in [[], [0.1]] {
                XCTAssertEqual(try after(times).wake, 1.0 / 60, label)
                XCTAssertNotEqual(try after(times, animated: false).wake, 1.0 / 60, label)
            }
            XCTAssertEqual(ended.wake, try after([0.1, 0.2], animated: false).wake, label)
            if inRow { XCTAssertGreaterThan(try after([0.1, 0.2] + Array(repeating: 0.25, count: 16)).replayed, ended.replayed) }
        }
    }

    func testAShotShowsAnAnimatedPictureWhole() throws {
        let window = LoomViewWindow(size: size), peers = Peers(), (red, green) = try pictures()
        _ = try show(.light, peers, in: window, source: shelf("peer:1"))
        let picture = try shot(window, ["--wait", "0.1"], during: {
            peers.deliver(red, to: "peer:1")
            peers.deliver(green, to: "peer:1", animated: true)
        }).picture
        XCTAssertEqual(seen(picture, 0), ["green"])
    }
}
#endif

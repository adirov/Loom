@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class GameTests: SteppedScreenTestCase {
    override var size: CGSize { CGSize(width: 160, height: 120) }
    override var holdsClock: Bool { true }

    private static let art = """
    import p2d
    state picked = 0
    on tile(x, y, gid) { p2d.setTile(x, y, gid) }
    on checkTile(x, y) { picked = p2d.tile(x, y) }
    pixels heroArt(palette: ["r": "#ff0000", "b": "#0000ff", "g": "#00ff00"], size: [4, 2], data: "rbgg rbgg")
    pixels tiles(palette: ["g": "#00ff00", "y": "#ffff00"], size: [4, 2], data: "ggyy ggyy")
    spritesheet hero(image: "heroArt", frame: 2, clips: ["idle": ["frames": [0], "fps": 0], "walk": ["frames": [0, 1], "fps": 10], "hop": ["frames": [1], "fps": 10, "loop": false], "turn": ["frames": [0, 1], "fps": 2, "loop": false]])
    tilemap level(tileset: "tiles", tile: 2, legend: ["#": 0, "=": 1], collision: ["#": .solid], data: "#=\n..\n##")

    """

    private func open(_ source: String) throws -> Screen {
        GlassHost.capturing = false
        return try super.open(source)
    }

    private func shot(_ body: String, scale: Int = 1, _ steps: [String] = []) throws -> Data {
        let screen = try open(Self.art + "ZStack(align: .topLeading) { \(body) }.frame(width: 160, height: 120)")
        return try pictureData(screen, ["--scale", "\(scale)"] + steps)
    }

    private func world(_ children: String, _ arguments: String = "") -> String {
        "Physics(gravity: [0, 0], bounds: false\(arguments)) { \(children) }.frame(width: 160, height: 120)"
    }

    private func rect(_ color: String, _ x: Double, _ y: Double, _ width: Double, _ height: Double) -> String {
        "Rect().fill(\"\(color)\").frame(width: \(width), height: \(height)).offset(x: \(x), y: \(y))\n"
    }

    func testASpriteShowsItsFrameInWholePixels() throws {
        let red = rect("#ff0000", 20, 10, 24, 48), blue = rect("#0000ff", 44, 10, 24, 48)
        for scale in [1, 2] {
            XCTAssertEqual(try shot("Sprite(\"hero\", scale: 24).offset(x: 20, y: 10)", scale: scale), try shot(red + blue, scale: scale))
        }
        XCTAssertEqual(try shot("Sprite(\"hero\", scale: 24, flip: true).offset(x: 20, y: 10)"), try shot(rect("#0000ff", 20, 10, 24, 48) + rect("#ff0000", 44, 10, 24, 48)))
        XCTAssertEqual(try shot(world("Sprite(\"hero\", scale: 24, clip: \"hop\").offset(x: 20, y: 10).body(.static)")), try shot(rect("#00ff00", 20, 10, 48, 48)))
        XCTAssertEqual(try shot("Sprite(\"hero\", scale: 24).opacity(0.8).offset(x: 20, y: 10)"), try shot("ZStack(align: .topLeading) { \(red + blue) }.opacity(0.8)"))
    }

    func testASpriteInAListKeepsPlaying() throws {
        func list(_ row: String) -> String { "ScrollView { VStack(align: .leading, spacing: 0) { for i in [0, 1, 2, 3] { HStack(spacing: 0) { \(row) } } } }.frame(width: 160, height: 120)" }
        func frames(_ count: Int) -> [String] { Array(repeating: ["--wait", "0.1"], count: count).flatMap { $0 } }
        let sprite = list("Sprite(\"hero\", scale: 12, clip: \"turn\")")
        XCTAssertEqual(try shot(sprite, frames(1)), try shot(list("Rect().fill(\"#ff0000\").frame(width: 12, height: 24); Rect().fill(\"#0000ff\").frame(width: 12, height: 24)")))
        XCTAssertEqual(try shot(sprite, frames(24)), try shot(list("Rect().fill(\"#00ff00\").frame(width: 24, height: 24)")))
    }

    func testAMapShowsItsTilesUnderTheCamera() throws {
        let tiles = rect("#00ff00", 0, 0, 20, 20) + rect("#ffff00", 20, 0, 20, 20) + rect("#00ff00", 0, 40, 40, 20)
        XCTAssertEqual(try shot(world("Tilemap(\"level\", scale: 10)")), try shot(tiles))
        let camera = ", camera: .fixed(at: [10, 15], zoom: 2)"
        let zoomed = rect("#00ff00", 60, 30, 40, 40) + rect("#ffff00", 100, 30, 40, 40) + rect("#00ff00", 60, 110, 80, 40) + rect("#ff0000", 90, 80, 10, 10)
        for scale in [1, 2] {
            XCTAssertEqual(try shot(world("Tilemap(\"level\", scale: 10); \(rect("#ff0000", 15, 25, 5, 5))", camera), scale: scale), try shot(zoomed, scale: scale))
        }
        XCTAssertEqual(try shot(world("Tilemap(\"level\", scale: 60)")), try shot(rect("#00ff00", 0, 0, 120, 120) + rect("#ffff00", 120, 0, 40, 120)))
        XCTAssertNotEqual(try shot(tiles), try shot(zoomed))
    }

    func testAPictureFromAFileIsShownOnceItIsRead() throws {
        let folder = try temporaryFolder()
        try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGNgYGD4//8/AAYBAv4CsjmuAAAAAElFTkSuQmCC")).write(to: folder.appendingPathComponent("two.png"))
        try Data(#"{"two": "two.png"}"#.utf8).write(to: folder.appendingPathComponent("media.json"))
        func shot(_ body: String) throws -> Data {
            let page = "import p2d\nspritesheet two(image: \"two\", frame: [2, 1], clips: [\"idle\": [\"frames\": [0]]], columns: 1)\nZStack(align: .topLeading) { \(body) }.frame(width: 160, height: 120)"
            try Data(page.utf8).write(to: folder.appendingPathComponent("page.loom"))
            let picture = folder.appendingPathComponent("out.png")
            let options = try Options([folder.appendingPathComponent("page.loom").path, "--media", folder.appendingPathComponent("media.json").path,
                                       "--size", "160x120", "--scale", "1", "--wait", "0.2", "--shot", picture.path])
            XCTAssertTrue(try Desktop.run(Screen(options), options))
            return try Data(contentsOf: picture)
        }
        XCTAssertEqual(try shot("Sprite(\"two\", scale: 32).offset(x: 8, y: 8)"), try shot(rect("#000000", 8, 8, 32, 32) + rect("#ffffff", 40, 8, 32, 32)))
    }

    func testTheCameraMovesPressesWithTheViews() throws {
        let screen = try open("""
        import p2d
        state taps = 0
        state fixed = 0
        ZStack(align: .topLeading) {
            Physics(gravity: [0, 0], bounds: false, camera: .fixed(at: [500, 300], zoom: 2)) {
                Rect().frame(width: 20, height: 20).offset(x: 500, y: 300).onTap { taps += 1 }.id("card")
                Rect().frame(width: 20, height: 20).offset(x: 460, y: 290).body(.dynamic, drag: true).id("ball")
            }.frame(width: 160, height: 120).id("world")
            Text("score").frame(width: 60, height: 20).onTap { fixed += 1 }
        }.frame(width: 160, height: 120)
        """)
        let card = try element(screen, "card"), ball = try element(screen, "ball")
        XCTAssertEqual(screen.window(card).apply(CGPoint(x: 0, y: 0)), CGPoint(x: 80, y: 60))
        XCTAssertEqual(screen.window(card).apply(CGPoint(x: 20, y: 20)), CGPoint(x: 120, y: 100))
        XCTAssertEqual(Painter.window(card, screen.painter.bodies).apply(CGPoint(x: 20, y: 20)), CGPoint(x: 120, y: 100))
        screen.click(CGPoint(x: 118, y: 98))
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(1))
        screen.click(CGPoint(x: 125, y: 98))
        screen.click(CGPoint(x: 78, y: 98))
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(1))
        screen.click(CGPoint(x: 10, y: 10))
        XCTAssertEqual(screen.runtime.value(of: "fixed"), .int(1))
        let start = screen.window(ball).apply(CGPoint(x: 10, y: 10))
        XCTAssertEqual(start.x, 20, accuracy: 0.001)
        XCTAssertEqual(start.y, 60, accuracy: 0.001)
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 60, y: 60), held: true)
        run(screen, 1)
        let end = screen.window(ball).apply(CGPoint(x: 10, y: 10))
        XCTAssertEqual(end.x, 60, accuracy: 6)
        screen.up(CGPoint(x: 60, y: 60), button: 0, clicks: 1, modifiers: 0)
    }

    func testAGameAtRestAsksForNoFrameAndLeavesNothingBehind() throws {
        let screen = try open(Self.art + """
        state shown = true
        state clip = "idle"
        VStack { if shown { \(world("Tilemap(\"level\", scale: 10); Sprite(\"hero\", clip: clip).offset(x: 60, y: 40)")) } }
        """)
        run(screen, 0.2)
        XCTAssertEqual(screen.hostedPage?.gameStats?.count, 2)
        XCTAssertEqual(screen.hostedPage?.gameStats?.requests, 0)
        XCTAssertNil(screen.clock.next)
        set(screen, "clip", .string("walk"))
        XCTAssertEqual(screen.hostedPage?.gameStats?.requests, 1)
        run(screen, 0.3)
        XCTAssertEqual(screen.hostedPage?.gameStats?.count, 3)
        set(screen, "clip", .string("idle"))
        run(screen, 0.1)
        XCTAssertEqual(screen.hostedPage?.gameStats?.requests, 0)
        set(screen, "shown", .bool(false))
        XCTAssertEqual(screen.hostedPage?.gameStats?.count, 0)
        XCTAssertEqual(screen.hostedPage?.gameStats?.requests, 0)
    }

    private func pixel(at x: UInt32, _ draw: @escaping () -> Void) throws -> Data {
        try paintedData(size) { _ in draw(); loom_host_cut(x, 0, 1, 1) }
    }

    func testNewEditsDoNotStarveADeferredTile() throws {
        let map = "tilemap wide(tileset: \"tiles\", tile: 1, columns: 4, legend: [\"#\": 0], data: \"\(String(repeating: "#", count: 112))\")\n"
        let screen = try open(Self.art + map + world("Tilemap(\"wide\")"))
        func edit(_ count: Int, _ gid: Int) {
            for chunk in 0..<count { screen.runtime.handle("tile", [.int(16 * chunk), .int(0), .int(gid)]) }
            run(screen, 1.0 / 60)
        }
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 7)
        edit(7, 3)
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 13)
        screen.runtime.handle("checkTile", [.int(96), .int(0)])
        XCTAssertEqual(screen.runtime.value(of: "picked"), .int(3))
        var gid = 1
        let actual = try pixel(at: 96) {
            let before = screen.hostedPage?.gameStats?.drawn ?? -1
            edit(6, gid)
            XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - before, 6)
            gid = gid == 1 ? 3 : 1
        }
        let expected = try pixel(at: 96) { Canvas().fill(CGRect(x: 96, y: 0, width: 1, height: 1), Ink(1, 1, 0)) }
        XCTAssertEqual(actual, expected)
        run(screen, 0.1)
        XCTAssertNil(screen.clock.next)
        XCTAssertEqual(screen.hostedPage?.gameStats?.requests, 0)
    }

    func testSplitTileRedrawsFollowTheVisibleParts() throws {
        let screen = try open(Self.art + """
        state zoom = 1
        state left = 0
        Physics(gravity: [0, 0], bounds: false) {
            ZStack(align: .topLeading) { Tilemap("level").id("map") }
                .frame(width: 32, height: 32).scale(x: zoom, y: 1).offset(x: 16 * (zoom - 1) - left)
        }.frame(width: 8192, height: 32).clip()
        """)
        func paint(_ scale: Double, from left: Double = 0) -> Bool {
            screen.runtime.set("zoom", .double(scale))
            screen.runtime.set("left", .double(left))
            time += 1.0 / 60
            screen.frame(CGSize(width: 8192, height: 32), scale: 1, time: time)
            return screen.hostedPage?.gameStats?.pending == false
        }
        let initial = try XCTUnwrap(screen.hostedPage?.gameStats?.drawn)
        XCTAssertTrue(paint(256))
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 8)
        for gid in [2, 1] {
            screen.runtime.handle("tile", [.int(0), .int(0), .int(gid)])
            XCTAssertFalse(paint(256))
        }
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 20)
        XCTAssertTrue(paint(256, from: 6145))
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 20)
        XCTAssertTrue(paint(128))
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 24)
        XCTAssertTrue(paint(256))
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 26)
        XCTAssertTrue(paint(256))
        XCTAssertEqual((screen.hostedPage?.gameStats?.drawn ?? -1) - initial, 26)
    }

    func testAPannedMapIsNotDrawnAgain() throws {
        let screen = try open(Self.art + "state x = 80\nstate zoom = 1\n" + world("Tilemap(\"level\", scale: 10.3).id(\"map\")", ", camera: .fixed(at: [x, 60], zoom: zoom)"))
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 1)
        for step in 1...40 { set(screen, "x", .double(80 - Double(step) * 0.37)) }
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 1)
        for step in 1...20 { set(screen, "zoom", .double(1 + Double(step) * 0.01)) }
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 1)
        run(screen, 0.1)
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 2)
        screen.runtime.handle("tile", [.int(5), .int(5), .int(2)])
        run(screen, 0.1)
        XCTAssertEqual(screen.hostedPage?.gameStats?.drawn, 3)
    }

    func testAPageWithoutAGameKeepsNoPictures() throws {
        XCTAssertNil(try open("Text(\"plain\")").hostedPage?.gameStats)
        let screen = try open("import p2d\nPhysics { Rect().frame(width: 10, height: 10).body(.dynamic) }")
        run(screen, 0.1)
        XCTAssertEqual(screen.hostedPage?.gameStats?.count, 0)
    }
}

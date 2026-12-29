@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class HeldKeysTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 320, height: 240) }
    private var folder = URL(fileURLWithPath: NSTemporaryDirectory())

    private static let platformer = """
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().fill("#3a7d44").frame(width: 320, height: 40).offset(x: 0, y: 200).body(.static)
        Rect().fill("#e5484d").frame(width: 20, height: 40).offset(x: 20, y: 160).body(.platformer, speed: 100).id("hero")
    }.frame(width: 320, height: 240)
    """
    private static let report = "on key(code, down) { emit(\"key\", code, down) }\n"
    private static let scene = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.frame(width: 320, height: 160)"

    override func setUpWithError() throws {
        folder = try temporaryFolder()
    }

    override func tearDown() {
        Desktop.endDocuments()
    }

    private func record(_ screen: Screen) {
        screen.clock.uptime = { 0 }
        screen.hear { name, args in self.events.append(([name] + args.map(\.text)).joined(separator: " ")) }
    }

    private func open(_ source: String) throws -> Screen {
        let screen = try make(source)
        record(screen)
        Desktop.screen = screen
        run(0.2)
        return screen
    }

    private func run(_ seconds: Double) {
        for _ in 0..<Int((seconds * 60).rounded()) {
            time += 1.0 / 60
            frame(Float(size.width), Float(size.height), 1, time)
        }
    }

    private func down(_ name: String, isRepeat: Bool = false, modifiers: UInt32 = 0) throws {
        if name.count == 1, modifiers == 0 {
            Desktop.screen?.edit(isRepeat ? Screen.repeatedText : 0, session: 0, range: nil, text: name, selected: nil)
        } else {
            key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers | (isRepeat ? 32 : 0))
        }
    }

    private func up(_ name: String) { Desktop.screen?.keyUp(name) }

    private func hero(_ screen: Screen) throws -> CGPoint {
        let e = try XCTUnwrap(screen.element(withId: "hero"))
        return screen.window(e).apply(.zero)
    }

    func testAPlatformerWalksWhileAKeyIsHeldAndStopsAfterItsRelease() throws {
        for (right, left) in [("right", "left"), ("D", "A")] {
            let screen = try open(Self.platformer)
            let start = try hero(screen)
            run(0.3)
            XCTAssertEqual(try hero(screen).x, start.x, accuracy: 0.05)
            try down(right)
            for _ in 0..<10 {
                try down(right, isRepeat: true)
                run(0.1)
            }
            let walked = try hero(screen)
            XCTAssertEqual(walked.x - start.x, 100, accuracy: 8)
            XCTAssertEqual(walked.y, start.y, accuracy: 0.5)
            up(right)
            run(0.3)
            let stopped = try hero(screen).x
            XCTAssertLessThan(stopped - walked.x, 6)
            run(0.3)
            XCTAssertEqual(try hero(screen).x, stopped, accuracy: 0.05)
            try down(left)
            try down("space")
            run(0.15)
            XCTAssertLessThan(try hero(screen).x, stopped - 5)
            XCTAssertLessThan(try hero(screen).y, start.y - 10)
        }
    }

    func testAGameHearsEachKeyOnceAndItsRelease() throws {
        for game in [Self.platformer, Self.scene] {
            _ = try open(Self.report + game)
            try down("left")
            try down("left", isRepeat: true)
            try down("W")
            try down("w", isRepeat: true)
            try down("enter")
            XCTAssertEqual(take(), ["key left true", "key w true", "key return true"])
            up("right")
            up("W")
            up("enter")
            up("left")
            up("left")
            XCTAssertEqual(take(), ["key w false", "key return false", "key left false"])
            try down("w", isRepeat: true)
            try down("w")
            XCTAssertEqual(take(), ["key w true"])
        }
    }

    func testShortcutsStayOutOfAGame() throws {
        let screen = try open("import p2d\nstate held = []\non look() { held = p2d.keys() }\n" + Self.platformer)
        let start = try hero(screen)
        try down("w", modifiers: 18)
        for modifiers: UInt32 in [18, 4, 8] { try down("right", modifiers: modifiers) }
        run(0.2)
        XCTAssertEqual(try hero(screen).x, start.x, accuracy: 0.05)
        XCTAssertEqual(try hero(screen).y, start.y, accuracy: 0.5)
        screen.send("look")
        XCTAssertEqual(screen.runtime.value(of: "held"), .list([]))
        for game in [Self.platformer, Self.scene] {
            _ = try open("on key(code, down) { emit(\"key\", code) }\n" + game)
            try down("f", modifiers: 18)
            try down("right", modifiers: 18)
            try down("right", modifiers: 1)
            try down("right", isRepeat: true, modifiers: 18)
            up("right")
            XCTAssertEqual(take(), ["key search", "key right", "key right"])
        }
    }

    func testReleasesFollowTheHandlersOfTheDocument() throws {
        _ = try open("on key(code) { emit(\"key\", code) }\non keyUp(code) { emit(\"up\", code) }\n" + Self.platformer)
        try down("up")
        up("up")
        XCTAssertEqual(take(), ["key up", "up up"])
        _ = try open("on key(code, modifiers, repeated) { emit(\"got\", code, repeated) }\nRect()")
        try down("up")
        try down("up", isRepeat: true)
        up("up")
        XCTAssertEqual(take(), ["got up false", "got up true"])
    }

    func testADocumentReadsTheKeysThatAreHeld() throws {
        for (game, library) in [(Self.platformer, "p2d"), (Self.scene, "g3d")] {
            let screen = try open("import \(library)\nstate held = nil\non look() { held = \(library).keys() }\n" + game)
            func held() -> Value? {
                screen.send("look")
                return screen.runtime.value(of: "held")
            }
            XCTAssertEqual(held(), .list([]))
            try down("right")
            try down("a")
            XCTAssertEqual(held(), .list([.string("a"), .string("right")]))
            up("right")
            XCTAssertEqual(held(), .list([.string("a")]))
            up("a")
            XCTAssertEqual(held(), .list([]))
        }
    }

    func testAFieldTakesTheKeysFromAGame() throws {
        let screen = try open(Self.report + "state name = \"\"\nZStack(align: .topLeading) { \(Self.platformer)\n TextField(\"Name\", text: $name).frame(width: 100, height: 30).id(\"name\") }")
        let start = try hero(screen)
        try down("right")
        run(0.2)
        XCTAssertEqual(take(), ["key right true"])
        XCTAssertTrue(screen.focusInput(try XCTUnwrap(screen.element(withId: "name")), selectAll: false))
        XCTAssertEqual(take(), ["key right false"])
        run(0.3)
        let stopped = try hero(screen)
        XCTAssertGreaterThan(stopped.x, start.x + 5)
        try down("right", isRepeat: true)
        try down("left")
        screen.edit(0, session: try XCTUnwrap(screen.editorSession), range: nil, text: "d", selected: nil)
        run(0.3)
        up("left")
        XCTAssertEqual(try hero(screen).x, stopped.x, accuracy: 0.05)
        XCTAssertEqual(screen.runtime.value(of: "name"), .string("d"))
        XCTAssertEqual(take(), [])
    }

    func testACardTakesTheKeysOnlyWithTheKeyboard() throws {
        for (presentation, remaining) in [("modal", ["key right false"]), ("popover", [])] {
            for (name, source) in [("page", Self.report + Self.platformer), ("card", "meta presentation = \"\(presentation)\"\nRect().frame(width: 60, height: 60)")] {
                try source.write(to: folder.appendingPathComponent(name + ".loom"), atomically: true, encoding: .utf8)
            }
            let page = try Screen(Options([folder.appendingPathComponent("page.loom").path]))
            Desktop.screen = try Desktop.start(with: page)
            record(page)
            run(0.2)
            try down("right")
            XCTAssertEqual(take(), ["key right true"])
            try Desktop.show(try Screen(Options([folder.appendingPathComponent("card.loom").path])), from: page)
            XCTAssertEqual(take(), remaining, presentation)
            let start = try hero(page)
            run(0.3)
            XCTAssertEqual(try hero(page).x > start.x + 10, remaining.isEmpty, presentation)
            up("right")
            XCTAssertEqual(take(), remaining.isEmpty ? ["key right false"] : [], presentation)
        }
    }

    func testEscapeLeavesAPlatformerUnlessTheDocumentTakesIt() throws {
        for (handler, takes) in [("", false), (Self.report, true)] {
            _ = try open(handler + Self.platformer)
            try down("escape")
            XCTAssertEqual(take(), takes ? ["key escape true"] : [])
        }
    }

    func testAnEmbeddedGameLetsGoWhenItLeavesTheScreen() throws {
        let game = try open(Self.report + Self.platformer)
        let host = try open("state shown = true\nif shown { Media(\"game\").frame(width: 320, height: 240) }")
        host.embedded = { $0 == "game" ? game : nil }
        run(0.1)
        mouse(0, 100, 100, 0, 0, 0)
        try down("right")
        try down("d")
        run(0.1)
        mouse(3, 100, 100, 0, 0, 0)
        up("d")
        XCTAssertEqual(take(), ["key right true", "key d true", "key d false"])
        host.runtime.set("shown", .bool(false))
        run(0.1)
        XCTAssertEqual(take(), ["key right false"])
    }

    #if LOOM_CAPTURE
    private func shoot(_ source: String, _ steps: [String]) throws -> Screen {
        let screen = try make(source)
        let picture = folder.appendingPathComponent("picture.png")
        XCTAssertTrue(try Desktop.run(screen, Options(["game.loom"] + steps + ["--shot", picture.path])))
        return screen
    }

    func testAShotHoldsKeysAcrossItsSteps() throws {
        _ = try shoot(Self.report + Self.scene, ["--key", "left", "--type", "a", "--key-down", "shift+w", "--key-down", "up", "--key-up", "w"])
        XCTAssertEqual(take(), ["key left true", "key left false", "key a true", "key a false", "key w true", "key up true", "key w false"])
        func walked(_ steps: String...) throws -> Double { try hero(shoot(Self.platformer, steps)).x - 20 }
        XCTAssertEqual(try walked("--wait", "1"), 0, accuracy: 0.05)
        let released = try walked("--key-down", "right", "--wait", "0.5", "--key-up", "right", "--wait", "2")
        XCTAssertGreaterThan(released, 40)
        XCTAssertGreaterThan(try walked("--key-down", "right", "--wait", "1"), released + 10)
    }
    #endif
}

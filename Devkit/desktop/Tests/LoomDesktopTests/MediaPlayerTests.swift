@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class MediaPlayerTests: XCTestCase {
    private func shot(_ body: String, steps: [String] = [], emitted: (([Value]) -> Void)? = nil, isActive: ((Double) -> Bool)? = nil, withManifest: Bool = true) throws -> Data {
        try render(body, steps, files: withManifest ? ["gif:wave": "sample.gif"] : [:], emitted: emitted, isActive: isActive).picture
    }

    private func render(_ body: String, _ steps: [String], files: [String: String], emitted: (([Value]) -> Void)? = nil, isActive: ((Double) -> Bool)? = nil) throws -> (picture: Data, screen: Screen) {
        let folder = try temporaryFolder(), media = folder.appendingPathComponent("media.json")
        let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../media/fixtures").standardizedFileURL
        for name in files.values { try FileManager.default.copyItem(at: fixtures.appendingPathComponent(name), to: folder.appendingPathComponent(name)) }
        if !files.isEmpty { try JSONEncoder().encode(files).write(to: media) }
        let manifest = files.isEmpty ? [] : ["--media", media.path]
        try Data(body.utf8).write(to: folder.appendingPathComponent("wave.loom"))
        let picture = folder.appendingPathComponent("out.png")
        let options = try Options([folder.appendingPathComponent("wave.loom").path] + manifest + ["--size", "100x80"] + steps + ["--shot", picture.path])
        let screen = try Screen(options)
        if let emitted { screen.emitted = { emitted($1); return true } }
        if let isActive { screen.painter.glass.keyWindow = { isActive(Desktop.ahead) } }
        defer { Desktop.ahead = 0 }
        XCTAssertTrue(try Desktop.run(screen, options))
        return (try Data(contentsOf: picture), screen)
    }

    private func wave(_ flags: String) -> String { "ZStack { Media(\"gif:wave\(flags)\").frame(width: 64, height: 48) }" }

    private func withMedia(inRust: Bool = RustHostedPage.isOn, _ body: (String, String) throws -> Void) throws {
        let id = UUID().uuidString, wasOn = RustHostedPage.isOn
        RustHostedPage.isOn = inRust
        defer { LoomMediaData.remove(id: id) }
        defer { RustHostedPage.isOn = wasOn }
        try body(id, LoomMediaData.source(id: id))
    }

    func testRegisteredLottieRendersWithoutAManifest() throws {
        try withMedia { id, source in
            let body = "ZStack { Media(\"\(source):still\").frame(width: 64, height: 48) }"
            let missing = try shot(body, withManifest: false)
            LoomMediaData.register(lottie(color: "#FF0000"), id: id)
            let red = try shot(body, withManifest: false)
            XCTAssertNotEqual(red, missing)
            LoomMediaData.register(lottie(color: "#0000FF"), id: id)
            let blue = try shot(body, withManifest: false)
            XCTAssertNotEqual(blue, missing)
            XCTAssertNotEqual(blue, red)
            LoomMediaData.remove(id: id)
            XCTAssertEqual(try shot(body, withManifest: false), missing)
        }
    }

    func testPlayersReadEveryFrameTimeAndKeepOnlyWhatIsShown() throws {
        let body = "state name = \"lottie:pin\"\nZStack { Media(name).frame(width: 64, height: 48) }.id(\"box\").onTap { name = \"gif:wave\" }"
        func timelines(_ steps: [String]) throws -> [LoomMediaTimeline] {
            try render(body, steps, files: ["lottie:pin": "anim_pin.json", "gif:wave": "sample.gif"]).screen.painter.mediaPlayers.timelines.values.map(\.value)
        }
        let pin = try XCTUnwrap(timelines([]).first)
        XCTAssertEqual(pin.starts.count, 3600)
        XCTAssertEqual(pin.starts[1800], 30, accuracy: 1e-6)
        XCTAssertEqual(pin.duration, 60, accuracy: 1e-6)
        XCTAssertEqual(try timelines(["--tap", "box", "--wait", "1"]).map(\.starts), [[0, 0.1, 0.3, 0.6]])
    }

    func testALoopedPictureScrolledOutOfSightWaitsForItsReturn() throws {
        let page = "ScrollView { VStack(spacing: 0) { Media(\"gif:wave\").frame(width: 64, height: 48); Rect().frame(width: 64, height: 900) } }.scrollIndicators(false).frame(width: 100, height: 80)"
        let away = ["--scroll", "50,40,0,-600", "--wait", "0.01"], back = ["--scroll", "50,40,0,600", "--wait", "0.01"]
        let first = try shot(page), left = try shot(page, steps: ["--wait", "0.15"]), later = try shot(page, steps: ["--wait", "0.75"])
        XCTAssertNotEqual(left, first)
        XCTAssertNotEqual(left, later)
        XCTAssertEqual(try shot(page, steps: ["--wait", "0.15"] + away + ["--wait", "0.6"] + back), left)
        XCTAssertEqual(try shot(page, steps: ["--wait", "0.15"] + away + ["--wait", "0.6"] + back + ["--wait", "0.6"]), later)
    }

    func testReplacingAndRemovingRegisteredLottieInvalidatesTheOpenImage() throws {
        try withMedia { id, raw in
            let images = try Images(icons: nil, media: nil), source = try XCTUnwrap(LoomMediaSource(raw))
            XCTAssertNil(images.registeredPicture(source))
            LoomMediaData.register(lottie(color: "#FF0000"), id: id)
            let first = try XCTUnwrap(images.registeredPicture(source))
            XCTAssertEqual(images.registeredPicture(source)?.revision, first.revision)
            LoomMediaData.register(lottie(color: "#0000FF"), id: id)
            let second = try XCTUnwrap(images.registeredPicture(source))
            XCTAssertGreaterThan(second.revision, first.revision)
            LoomMediaData.remove(id: id)
            XCTAssertNil(images.registeredPicture(source))
        }
    }

    func testAWaitingRowPicksUpRegisteredMedia() throws {
        try withMedia(inRust: false) { id, source in
            let size = CGSize(width: 40, height: 40), body = "VStack { for i in [1] key i { ZStack { Media(\"\(source):still\").frame(width: 40, height: 40) } } }"
            let screen = try Screen(document: LoomCompiler.compile(body), title: "", size: size, state: [:])
            (screen.painter.hostsContent, screen.painter.reusesRows) = ({ $0.kind == .media }, true)
            _ = try film(screen, size, 1, steps: 6) { if $0 == 3 { LoomMediaData.register(self.lottie(color: "#FF0000"), id: id) } }
            XCTAssertFalse(screen.painter.mediaPlayers.timelines.isEmpty)
        }
    }

    func testReplacingASampledLottieUpdatesAnOpenWindow() throws {
        try withMedia { id, source in
            let body = "ZStack { Media(\"\(source):still\").sampling(\"nearest\").contentMode(\"stretch\").frame(width: 64, height: 64).onTap { emit(\"tap\", \"replace\") } }"
            let steps = ["--wait", "0.1", "--click", "50,40", "--wait", "0.1"]
            LoomMediaData.register(lottie(color: "#FF0000", frames: 1), id: id)
            let initial = try shot(body, steps: steps, withManifest: false)
            var replacements = 0
            let replaced = try shot(body, steps: steps, emitted: { values in
                guard values.first?.text == "replace" else { return }
                replacements += 1
                LoomMediaData.register(self.lottie(color: "#0000FF", frames: 1), id: id)
            }, withManifest: false)
            let expected = try shot(body, steps: steps, withManifest: false)
            XCTAssertEqual(replacements, 1)
            XCTAssertNotEqual(initial, expected)
            XCTAssertEqual(replaced, expected)
        }
    }

    private func lottie(color: String, frames: Int = 4) -> Data {
        Data(#"""
        {"v":"5.7.4","fr":24,"ip":0,"op":\#(frames),"w":8,"h":8,"layers":[
            {"ty":1,"ind":1,"sw":8,"sh":8,"sc":"\#(color)","ip":0,"op":\#(frames),"st":0,"sr":1,
             "ks":{"o":{"k":100},"r":{"k":0},"p":{"k":[0,0,0]},"a":{"k":[0,0,0]},"s":{"k":[100,100,100]}}}
        ]}
        """#.utf8)
    }

    func testFlagsPickTheFrameOfAnAnimation() throws {
        let first = try shot(wave(":still")), third = try shot(wave(":still:from=2"))
        XCTAssertNotEqual(first, third)
        XCTAssertNotEqual(first, try shot("ZStack { }"))
        XCTAssertEqual(try shot(wave(":manual"), steps: ["--wait", "0.4"]), first)
        XCTAssertEqual(try shot(wave(":from=0:to=2:play=1"), steps: ["--wait", "7.45"]), third)
        XCTAssertEqual(try shot(wave(":once"), steps: ["--wait", "7.05"]), try shot(wave(":still:from=3")))
    }

    func testTheElementHearsWhatThePlayerDoes() throws {
        var events: [String] = []
        let source = "ZStack { Media(\"gif:wave:from=1:to=2:at=2\").frame(width: 64, height: 48).onChange { emit(\"media\", newValue.event, newValue.frame) } }"
        _ = try shot(source, steps: ["--wait", "0.3", "--wait", "0.4", "--wait", "3"]) { events.append($0.map(\.text).joined(separator: " ")) }
        XCTAssertEqual(events.map { $0.split(separator: " ").first.map(String.init) ?? "" }, ["load", "frame", "end"])
        XCTAssertEqual(events.dropFirst(), ["frame 2", "end 2"])
    }

    func testALeavingElementHearsNothingFromItsPlayer() throws {
        let source = """
        state on = true
        ZStack {
            if on { Media("gif:wave:from=1:to=2:at=2").frame(width: 64, height: 48).onChange { emit("media", newValue.event) }.transition("|fade/9/linear") }
            Rect().frame(width: 100, height: 80).onTap { on = false }
        }
        """
        for (steps, expected) in [([], ["load", "frame", "end"]), (["--click", "50,40"], ["load"])] {
            var events: [String] = []
            _ = try shot(source, steps: steps + ["--wait", "0.3", "--wait", "0.4", "--wait", "3"]) { events.append($0.map(\.text).joined()) }
            XCTAssertEqual(events, expected)
        }
    }

    func testMediaStandsStillInAnInactiveWindowAndGoesOnAfterIt() throws {
        for flags in ["", ":loop"] {
            let away = ["--wait", "3.4", "--wait", "0.01", "--wait", "100.5"], first = try shot(wave(flags)), later = try shot(wave(flags), steps: ["--wait", "3.4"])
            XCTAssertNotEqual(first, later)
            XCTAssertEqual(try shot(wave(flags), steps: away, isActive: { $0 < 3.405 }), later)
            XCTAssertEqual(try shot(wave(flags), steps: away + ["--wait", "0.02"], isActive: { $0 < 3.405 || $0 > 103.92 }), later)
            XCTAssertEqual(try shot(wave(flags), steps: ["--wait", "3.4"], isActive: { _ in false }), first)
        }
    }

    func testAPlainNameLoopsAsBefore() throws {
        XCTAssertNil(MediaPlayers().source("photo"))
        XCTAssertEqual(MediaPlayers().source("gif:wave:tint")?.controlsPlayback, false)
        XCTAssertNotEqual(try shot(wave("")), try shot("ZStack { }"))
    }

    func testTheTintFlagPaintsAPictureInTheColourOfItsElement() throws {
        func media(_ flags: String, _ look: String = "") -> String { "ZStack { Media(\"gif:wave:paused\(flags)\")\(look).frame(width: 64, height: 48) }" }
        let own = try shot(media("")), red = try shot(media("", ".tint(\"#FF0000\")"))
        XCTAssertNotEqual(red, own)
        XCTAssertEqual(try shot(media(":tint", ".color(\"#FF0000\")")), red)
        XCTAssertEqual(try shot(media("", ".color(\"#FF0000\")")), own)
        XCTAssertEqual(try shot(media(":tint")), own)
        XCTAssertEqual(try shot("ZStack { Media(\"gif:wave:paused:tint\").frame(width: 64, height: 48) }.color(\"#FF0000\")"), own)
        XCTAssertEqual(try shot(media(":tint", ".color(\"#0000FF\").tint(\"#FF0000\")")), red)
        XCTAssertEqual(try shot(media(":tint", ".color(\"#FF0000\").opacity(0.5)")), try shot(media("", ".tint(\"#FF0000\").opacity(0.5)")))
        for theme in ["Day", "Night"] {
            XCTAssertEqual(try shot(media(":tint", ".color(.accent)"), steps: ["--theme", theme]), try shot(media("", ".tint(.accent)"), steps: ["--theme", theme]))
        }
    }

    func testTheTintFlagPaintsAPictureOfTheHost() throws {
        func picture(_ media: String) throws -> Data {
            let stage = try PaintStage(media + ".frame(width: 20, height: 20)"), id = loom_image_create()
            defer { loom_image_close(id) }
            XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
            stage.painter.images.host = { _, _ in HostPicture(id: id) }
            return try stage.shot()
        }
        let red = try picture("Media(\"app:badge\").tint(\"#FF0000\")")
        XCTAssertEqual(try picture("Media(\"app:badge:tint\").color(\"#FF0000\")"), red)
        XCTAssertNotEqual(try picture("Media(\"app:badge\").color(\"#FF0000\")"), red)
    }

    func testATintChangesWhileItsPicturePlays() throws {
        func body(_ colour: String, _ tap: String = "") -> String {
            "state ink = \"\(colour)\"\nHStack(spacing: 0) { Media(\"gif:wave:tint\").color(ink).frame(width: 40, height: 30)\nMedia(\"gif:wave\").frame(width: 40, height: 30) }.id(\"box\")\(tap)"
        }
        let steps = ["--tap", "box", "--wait", "0.35"]
        let red = try shot(body("#FF0000", ".onTap { emit(\"none\") }"), steps: steps), blue = try shot(body("#0000FF", ".onTap { emit(\"none\") }"), steps: steps)
        XCTAssertNotEqual(red, blue)
        XCTAssertEqual(try shot(body("#FF0000", ".onTap { ink = \"#0000FF\" }"), steps: steps), blue)
    }

    func testRegisteredLottieTakesTheTintFlag() throws {
        try withMedia { id, source in
            func picture(_ flags: String, _ look: String) throws -> Data {
                try shot("ZStack { Media(\"\(source):still\(flags)\")\(look).frame(width: 64, height: 48) }", withManifest: false)
            }
            LoomMediaData.register(lottie(color: "#0000FF"), id: id)
            let blue = try picture("", ""), tinted = try picture(":tint", ".color(\"#FF0000\")")
            LoomMediaData.register(lottie(color: "#FF0000"), id: id)
            XCTAssertNotEqual(tinted, blue)
            XCTAssertEqual(tinted, try picture("", ""))
        }
    }
}

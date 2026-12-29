import Foundation
@testable import LoomAudio
import LoomAudioPayload
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

private final class Host: LoomAudioHost {
    let runtime: LoomRustSession
    let trust = LoomTrust.app
    let bounds = CGRect(x: 0, y: 0, width: 200, height: 100)
    var sounds: LoomAudioAssetSource?
    let spatialAudioSources: [LoomSpatialAudioSource] = []
    let loomIsVisible = true
    var audioPlugin: LoomAudioPlugin?

    init(_ source: String) throws {
        runtime = try LoomRustSession(document: Document(data: LoomCompiler.compile(source).encoded()), trust: .app)
        audioPlugin = LoomAudioPlugin(view: self, engine: LoomAudioEngine(offline: true, driver: LoomAudioMixer(offline: true)))
    }

    var row: Element? {
        var row: Element?
        runtime.root.forEachDescendant { if $0.style.sound != .null { row = $0 } }
        return row
    }

    func show(_ lists: [Int]...) {
        for list in lists {
            runtime.set("shown", .list(list.map { .int($0) }))
            _ = runtime.flush()
        }
        audioPlugin?.didRender()
    }

    func absoluteFrame(_ element: Element) -> CGRect { element.frame }
    func element(withId id: String) -> Element? { nil }
    func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void { {} }
}

private final class LateSounds: LoomAudioAssetSource {
    let audioAssetScope = UUID().uuidString
    var asked: [String] = []
    var finish: ((Data?) -> Void)?

    func audioPayloadData(named name: String) -> Data? { nil }

    func loadAudioPayload(named name: String, _ completion: @escaping (Data?) -> Void) {
        asked.append(name)
        finish = completion
    }
}

final class AudioEmitterTests: XCTestCase {
    private func host(_ sound: String) throws -> Host {
        try Host("state shown = []\nVStack { for row in shown key row { Text(\"Row\").sound(\(sound)) } }")
    }

    func testARowReplacedTwiceBeforeARenderStillPlaysItsSound() throws {
        let host = try host("\"builtin:blip\"")
        for step in 0..<20 { host.show([step * 2], [step * 2 + 1]) }
        XCTAssertEqual(host.audioPlugin?.session.stats.plays, 20)
    }

    func testAHostMayGiveASoundLater() throws {
        let host = try Host("Text(\"Quiet\").audio(volume: 1)"), sounds = LateSounds(), plugin = try XCTUnwrap(host.audioPlugin)
        host.sounds = sounds
        XCTAssertEqual(plugin.query("audio.duration", ["ding"]), .null)
        plugin.perform("audio.start", ["key", "ding"])
        XCTAssertEqual(plugin.session.stats.plays, 0)
        sounds.finish?(LoomAudioPayload(sampleRate: 8000, channels: 1, frames: 800, samples: [Float](repeating: 0.5, count: 800)).encoded())
        XCTAssertEqual(plugin.session.stats.plays, 1)
        XCTAssertTrue(plugin.session.isPlaying("key"))
        plugin.perform("audio.play", ["gone"])
        sounds.finish?(nil)
        plugin.perform("audio.play", ["gone"])
        XCTAssertEqual(sounds.asked, ["ding", "gone"])
        plugin.perform("audio.play", ["late"])
        plugin.detach()
        sounds.finish?(LoomAudioPayload(sampleRate: 8000, channels: 1, frames: 1, samples: [0]).encoded())
        XCTAssertNil(plugin.heldScope)
        XCTAssertEqual(plugin.session.stats.plays, 1)
    }

    func testALargeSoundThatStartsAgainIsCopiedInTheBackground() throws {
        let host = try Host("Text(\"Quiet\").audio(volume: 1)"), sounds = LateSounds(), plugin = try XCTUnwrap(host.audioPlugin)
        let song = LoomAudioPayload(sampleRate: 48000, channels: 1, frames: 144_000, samples: [Float](repeating: 0.5, count: 144_000)).encoded()
        host.sounds = sounds
        for start in 1...3 {
            for key in ["one", "two", "stopped"] {
                plugin.perform("audio.start", [.string(key), "song"])
                sounds.finish?(song)
            }
            plugin.perform("audio.stop", ["stopped"])
            XCTAssertEqual(plugin.session.activeVoices, 0, "start \(start)")
            let end = Date(timeIntervalSinceNow: 30)
            while plugin.session.activeVoices == 0, Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
            XCTAssertEqual(["one", "two", "stopped"].map(plugin.session.isPlaying), [true, true, false], "start \(start)")
            plugin.perform("audio.stopAll", [])
            for _ in 0..<10 { XCTAssertTrue(plugin.session.engine.pump(frames: 4800)) }
            plugin.session.update()
        }
    }

    func testALoopFollowsTheRowThatReplacedItsOwn() throws {
        let host = try host("\"builtin:hum\", loop: true, fade: 0")
        for step in 0..<20 {
            host.show([step * 2], [step * 2 + 1])
            let playing = try XCTUnwrap(host.audioPlugin).session.voices.filter(\.active)
            XCTAssertEqual(playing.count, 1)
            XCTAssertTrue(playing.first?.element === host.row)
        }
    }

    func testARowThatOnlyMovedKeepsItsSound() throws {
        for sound in ["\"builtin:blip\"", "\"builtin:hum\", loop: true, fade: 0"] {
            let host = try host(sound)
            host.show([1, 2])
            let moved = host.row
            for _ in 0..<5 { host.show([2, 1], [1, 2], [2, 1]) }
            XCTAssertFalse(host.row === moved)
            XCTAssertEqual(host.audioPlugin?.session.stats.plays, 2)
            XCTAssertEqual(host.audioPlugin?.emitters.count, 2)
        }
    }

    func testARemovedRowThatIsStillAliveGivesUpItsLoop() throws {
        let host = try host("\"builtin:hum\", loop: true, fade: 0")
        host.show([1])
        let removed = try XCTUnwrap(host.row)
        host.show([2], [3])
        let playing = try XCTUnwrap(host.audioPlugin).session.voices.filter(\.active)
        XCTAssertEqual(playing.count, 1)
        XCTAssertTrue(playing.first?.element === host.row)
        XCTAssertFalse(playing.first?.element === removed)
    }
}

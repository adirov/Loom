import LoomCompiler
import XCTest
@testable import LoomCore

final class DisplaySettingsTests: XCTestCase {
    private var motion = false
    private var transparency = false
    private lazy var settings = LoomDisplaySettings(reduceMotion: { [unowned self] in motion }, reduceTransparency: { [unowned self] in transparency })

    private func open(_ source: String, state: [String: Value] = [:]) throws -> LoomLayoutSession {
        let document = try LoomCompiler.compile(source)
        return LoomLayoutSession(document: document, state: settings.seeded(state, for: document), measurer: ZeroMeasurer(), visibleRowsOnly: true)
    }

    func testOnlySlotsTheDocumentReadsAreSeeded() throws {
        motion = true
        let both = try LoomCompiler.compile("Text(env.reduceMotion || env.reduceTransparency ? \"a\" : \"b\")")
        XCTAssertEqual(settings.seeded([:], for: both), ["env.reduceMotion": .bool(true), "env.reduceTransparency": .bool(false)])
        let none = try LoomCompiler.compile("Text(\"a\")")
        XCTAssertEqual(settings.seeded(["x": .int(1)], for: none), ["x": .int(1)])
    }

    func testAGivenValueWinsOverTheSystem() throws {
        let document = try LoomCompiler.compile("Text(env.reduceMotion ? \"a\" : \"b\")")
        XCTAssertEqual(settings.seeded(["env.reduceMotion": .bool(true)], for: document), ["env.reduceMotion": .bool(true)])
    }

    func testAdoptedDocumentsFollowAChange() throws {
        let follows = try open("""
        state changes = 0
        Text(env.reduceTransparency ? "opaque" : "clear").onChange(of: env.reduceTransparency) { changes += 1 }
        """).runtime
        XCTAssertTrue(settings.adopt(follows))
        _ = follows.flush()
        transparency = true
        XCTAssertEqual(follows.value(of: "env.reduceTransparency"), .bool(false))
        settings.refresh()
        settings.refresh()
        _ = follows.flush()
        XCTAssertEqual(follows.value(of: "env.reduceTransparency"), .bool(true))
        XCTAssertEqual(follows.value(of: "changes"), .int(1))
        XCTAssertNil(follows.value(of: "env.reduceMotion"))
    }

    func testAdoptingCatchesUpWithAChangeSinceTheSeed() throws {
        let late = try open("Text(env.reduceMotion ? \"a\" : \"b\")").runtime
        motion = true
        XCTAssertTrue(settings.adopt(late))
        XCTAssertEqual(late.value(of: "env.reduceMotion"), .bool(true))
    }

    func testADocumentWithoutTheSlotsIsNotKept() throws {
        XCTAssertFalse(settings.adopt(try open("Text(\"a\")").runtime))
        weak var released: AnyObject?
        do {
            let short = try open("Text(env.reduceMotion ? \"a\" : \"b\")").runtime
            XCTAssertTrue(settings.adopt(short))
            released = short
        }
        XCTAssertNil(released)
        settings.refresh()
    }
}

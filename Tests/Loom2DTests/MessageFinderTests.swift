import AppKit
import Loom2D
import LoomCompiler
import LoomCore
import LoomTools
import XCTest
@testable import LoomUI

final class MessageFinderTests: XCTestCase {
    private let messages = LoomHostProfile.current.tooling.galleryMessages.name

    private func makeGame(fixtures: Bool = true, configure: (inout LoomEditorConfiguration) -> Void = { _ in }) throws -> (LoomView, LoomPhysicsPlugin) {
        _ = NSApplication.shared
        Loom2D.install()
        let page = try XCTUnwrap(GalleryFixtures.page("game-message-finder"))
        XCTAssertEqual(page.section, "Games")
        XCTAssertNotNil(page.images[LoomGallery.messageFinderMaskName])
        let context = LoomUIContext(theme: .light, localize: { $0 })
        var config = LoomGallery.configuration(page, context: context, prelude: nil, completion: LoomCompletionData())
        if fixtures {
            let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
                .appendingPathComponent("../Fixtures/demos/message-finder.loom")
            config.initialState = try LoomScenarioFile.load(beside: path).resolve(nil).state
        }
        configure(&config)
        let document = try LoomCompiler.compile(config.source, libraries: config.context.libraries)
        let view = LoomView(document: document, context: config.context, initialState: config.initialState, frame: CGRect(x: 0, y: 0, width: 400, height: 600), trust: .app)
        view.updateNow()
        return (view, try XCTUnwrap(view.plugin(LoomPhysicsPlugin.self)))
    }

    private func waitForSearch(_ started: () -> Bool) {
        let deadline = Date(timeIntervalSinceNow: 2)
        while !started(), Date() < deadline {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
        }
    }

    func testSamplesAreOptIn() throws {
        let (view, _) = try makeGame(fixtures: false)
        XCTAssertEqual(view.runtime.value(of: "messages"), .list([]))
    }

    func testDebouncedRemoteSearchFallbackAndOpeningMessage() throws {
        let local: Value = ["id": "message:0:9:0:20", "text": "Local meeting notes"]
        let remote: Value = ["id": "message:2:50:0:73", "threadId": "102", "text": "A result from the server",
                             "author": ["id": "peer:0:9", "title": "Avery Chen", "initials": "AC"], "timestamp": 1795342800]
        var delays: [LoomCall] = []
        var requests: [(String, LoomCall)] = []
        var opened: [Value] = []
        let (view, physics) = try makeGame(fixtures: false) { config in
            config.initialState["liveSearch"] = true
            config.context.libraries.implementSource(messages + ".messages.recent") { _, _, update in
                update(.list([local]))
                return {}
            }
            config.context.libraries.implementAsync("time.sleep") { arguments, call in
                XCTAssertEqual(arguments, [.int(250)])
                delays.append(call)
            }
            config.context.libraries.implementAsync(messages + ".messages.search") { arguments, call in
                requests.append((arguments[1].text, call))
            }
            config.context.libraries.implementAction("finder.open") { arguments, _ in opened = arguments }
        }
        advance(physics, until: { view.runtime.value(of: "settled") == true })

        try search("draft", in: view)
        try search("meeting", in: view)
        XCTAssertTrue(requests.isEmpty)
        XCTAssertEqual(view.runtime.value(of: "wanted"), .int(0))
        XCTAssertEqual(delays.count, 2)
        let supersededDelay = try XCTUnwrap(delays.first)
        XCTAssertTrue(supersededDelay.isCancelled)
        supersededDelay.reply(true)
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 1 }
        XCTAssertEqual(requests.map(\.0), ["meeting"])
        try XCTUnwrap(requests.last).1.fail("network unavailable")
        advance(physics, until: { self.phase(view) == "show" })
        XCTAssertEqual(view.element(id: "finder.message")?.style.text, "Local meeting notes")

        try search("previous", in: view)
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 2 }
        let previous = try XCTUnwrap(requests.last).1
        try search("result", in: view)
        XCTAssertTrue(previous.isCancelled)
        previous.reply(["messages": .list([local])])
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 3 }
        XCTAssertEqual(requests.map(\.0), ["meeting", "previous", "result"])
        try XCTUnwrap(requests.last).1.reply(["messages": .list([remote])])
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
        advance(physics, until: { self.phase(view) == "show" && view.runtime.value(of: "held") == .int(40) })
        XCTAssertEqual(view.element(id: "finder.message")?.style.text, "A result from the server")
        XCTAssertEqual(view.element(id: "finder.sender")?.style.text, "Avery Chen")
        XCTAssertEqual(view.element(id: "finder.avatar")?.style.text, "AC")
        XCTAssertFalse(try XCTUnwrap(view.element(id: "finder.time")).style.text.isEmpty)

        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        defer { window.close() }
        view.updateNow()
        let placard = try XCTUnwrap(view.element(id: "finder.placard"))
        let rect = view.rect(of: placard)
        let point = view.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0,
                                                        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
        }
        XCTAssertEqual(opened, ["message:2:50:0:73", "102"])
    }

    func testVisibilityChangeClearsHeldMessageAndCancelsSearch() throws {
        let message: Value = ["id": "message:0:9:0:20", "text": "A message in the pile"]
        var publish: ((Value) -> Void)?
        var request: LoomCall?
        let (view, physics) = try makeGame(fixtures: false) { config in
            config.initialState["liveSearch"] = true
            config.context.libraries.implementSource(messages + ".messages.recent") { _, _, update in
                publish = update
                update(["status": "suspended"])
                return {}
            }
            config.context.libraries.implementAsync(messages + ".messages.search") { _, call in request = call }
        }
        XCTAssertEqual(phase(view), "idle")
        try XCTUnwrap(publish)(.list([message]))
        view.updateNow()
        advance(physics, until: { view.runtime.value(of: "settled") == true })
        try search("pile", in: view)
        advance(physics, until: { self.phase(view) == "show" })
        waitForSearch { request != nil }
        XCTAssertNotNil(request)
        try XCTUnwrap(publish)(["status": "visibilityChanged"])
        view.updateNow()
        XCTAssertEqual(request?.isCancelled, true)
        XCTAssertEqual(view.runtime.value(of: "query"), "")
        XCTAssertEqual(view.runtime.value(of: "messages"), .list([]))
        XCTAssertNil(view.element(id: "finder.placard"))
        XCTAssertNil(view.element(id: "finder.note.0"))
    }

    private func search(_ query: String, in view: LoomView) throws {
        let field = try XCTUnwrap(view.element(id: "finder.search"))
        view.runtime.writeBinding(field, .string(query))
        view.updateNow()
    }

    private func phase(_ view: LoomView) -> String {
        view.runtime.value(of: "phase")?.text ?? ""
    }

    private func advance(_ physics: LoomPhysicsPlugin, until condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) {
        for _ in 0..<900 {
            if condition() { return }
            physics.tick(1.0 / 120)
        }
        XCTAssertTrue(condition(), "Condition did not become true in 900 physics steps", file: file, line: line)
    }

    func testMatchingPrefersExactThenPrefixThenSubstringThenSender() throws {
        let (view, _) = try makeGame()
        for (query, id) in [("  KICKOFF  ", 2), ("day and night themes", 9), ("pIeChArT", 1),
                            ("SAMPATEL", 2), ("sAm PaTeL", 1), ("picchart", 1), ("cinnamn", 37),
                            ("nothing-matches-this", -1), ("", -1)] {
            try search(query, in: view)
            XCTAssertEqual(view.runtime.value(of: "wanted")?.asInt, id, query)
        }
    }

    func testLocalSearchKeepsTheFirstHitAtTheBestRankAndDropsOneGrapheme() throws {
        let (view, _) = try makeGame()
        let rows: [Value] = [
            ["text": "Status", "author": ["title": "Design"]],
            ["text": "New design"],
            ["text": "Design notes"],
            ["text": "Design brief"],
            ["text": "Design"],
            ["text": "Design"],
            ["text": "cafe\u{301}s"]
        ]
        for (count, expected) in [(6, 4), (4, 2), (2, 1), (1, 0), (0, -1)] {
            view.runtime.set("messages", .list(Array(rows.prefix(count))))
            try search("design", in: view)
            XCTAssertEqual(view.runtime.value(of: "wanted"), .int(expected))
            try search("", in: view)
        }
        view.runtime.set("messages", .list(rows))
        try search("caf\u{1F469}\u{200D}\u{1F4BB}s", in: view)
        XCTAssertEqual(view.runtime.value(of: "wanted"), .int(6))
    }

    func testWalkPickReturnShowDropAndFetchLatestQuery() throws {
        let (view, physics) = try makeGame()
        XCTAssertEqual(phase(view), "idle")
        advance(physics, until: { view.runtime.value(of: "settled") == .bool(true) })
        XCTAssertEqual(physics.stats.bodies, 41)
        try search("kickoff", in: view)
        XCTAssertEqual(phase(view), "walk")
        XCTAssertNil(view.element(id: "finder.placard"))
        advance(physics, until: { self.phase(view) == "pick" })
        XCTAssertNotNil(view.element(id: "finder.lift"))
        advance(physics, until: { self.phase(view) == "return" })
        XCTAssertNil(view.element(id: "finder.note.2"))
        XCTAssertNotNil(view.element(id: "finder.placard"))
        advance(physics, until: { self.phase(view) == "show" })
        XCTAssertEqual(view.runtime.value(of: "held")?.asInt, 2)

        try search("PieChart", in: view)
        XCTAssertEqual(phase(view), "drop-walk")
        try search("coffee", in: view)
        advance(physics, until: { self.phase(view) == "drop" })
        advance(physics, until: { self.phase(view) == "walk" })
        XCTAssertNotNil(view.element(id: "finder.note.2"))
        XCTAssertEqual(view.runtime.value(of: "target")?.asInt, 13)
        advance(physics, until: { self.phase(view) == "show" })
        XCTAssertEqual(view.runtime.value(of: "held")?.asInt, 13)

        try search("no-message-123", in: view)
        advance(physics, until: { self.phase(view) == "miss" })
        XCTAssertNotNil(view.element(id: "finder.question"))
        XCTAssertTrue(view.handle("key", [.string("escape")]))
        XCTAssertEqual(phase(view), "idle")
        XCTAssertEqual(view.runtime.value(of: "query"), .string(""))
        XCTAssertNil(view.element(id: "finder.question"))
    }

    func testNativePlacardMeasuresTextAndFollowsTheBody() throws {
        let (view, physics) = try makeGame()
        try search("found it!", in: view)
        advance(physics, until: { self.phase(view) == "return" })
        let character = try XCTUnwrap(view.element(id: "finder")?.renderObject as? CALayer)
        let placard = try XCTUnwrap(view.element(id: "finder.placard")?.renderObject as? CALayer)
        let text = try XCTUnwrap(view.element(id: "finder.message"))
        let time = try XCTUnwrap(view.element(id: "finder.time"))
        let shortSize = placard.bounds.size
        XCTAssertEqual(text.style.text, "Found it!")
        XCTAssertEqual(time.style.text, "12:28")
        XCTAssertTrue((text.renderObject as? CALayer)?.isDescendant(of: placard) ?? false)
        XCTAssertNotNil(placard.mask)
        XCTAssertTrue(placard.isDescendant(of: character))
        let relative = placard.convert(CGPoint.zero, to: character)
        let before = character.transform.m41
        let flushes = view.runtime.stats.flushes
        for _ in 0..<8 { physics.tick(1.0 / 120) }
        XCTAssertNotEqual(character.transform.m41, before)
        XCTAssertEqual(placard.convert(CGPoint.zero, to: character), relative)
        XCTAssertEqual(view.runtime.stats.flushes, flushes)

        advance(physics, until: { self.phase(view) == "show" })
        try search("piechart", in: view)
        advance(physics, until: { view.runtime.value(of: "held")?.asInt == 1 })
        let longPlacard = try XCTUnwrap(view.element(id: "finder.placard")?.renderObject as? CALayer)
        XCTAssertGreaterThan(longPlacard.bounds.width, shortSize.width)
        XCTAssertGreaterThan(longPlacard.bounds.height, shortSize.height)
    }

    func testHidingThePagePausesPhysicsAndSpriteAnimations() throws {
        let (view, physics) = try makeGame()
        let previousSetting = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
        defer { LoomView.framesIgnoreOcclusion = previousSetting }
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        defer { window.close() }
        try search("kickoff", in: view)
        let floor = try XCTUnwrap(view.element(id: "finder.floor")?.renderObject as? CALayer)
        XCTAssertTrue(view.frameClockRunning)
        XCTAssertEqual(floor.speed, 1)

        view.isHidden = true
        XCTAssertFalse(view.frameClockRunning)
        XCTAssertEqual(floor.speed, 0)
        let steps = physics.stats.steps
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.06))
        XCTAssertEqual(physics.stats.steps, steps)

        view.isHidden = false
        XCTAssertTrue(view.frameClockRunning)
        XCTAssertEqual(floor.speed, 1)
    }
}

private extension CALayer {
    func isDescendant(of ancestor: CALayer) -> Bool {
        var parent = superlayer
        while let current = parent {
            if current === ancestor { return true }
            parent = current.superlayer
        }
        return false
    }
}

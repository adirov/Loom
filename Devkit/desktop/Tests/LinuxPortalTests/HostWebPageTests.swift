import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebPageTests: XCTestCase {
    class Pane: HostWebPane {
        var removed = false
        weak var page: HostWebPage?
        var onWithdraw: () -> Void = {}
        var offeredCallbacks: [(Int?) -> Void] = []
        var activeCallback: ((Int?) -> Void)?
        var frame = CGRect.zero, isHidden = false, alphaValue: CGFloat = 1
        var bounds: CGRect { frame }
        var exposedBounds: CGRect { frame }
        let isConcealed = false, isFlipped = true, hostWindow: PlatformWindow? = nil, parentHost: PlatformHost? = nil, subhosts: [PlatformHost] = []
        let pasteTitle = "Insert"
        var isDark = false
        func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void) {
            offeredCallbacks.append(chosen)
            activeCallback = chosen
        }
        func withdrawOptions() {
            onWithdraw()
            let closing = activeCallback
            activeCallback = nil
            closing?(nil)
        }
        func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool { false }
        func isWithin(_ ancestor: PlatformHost) -> Bool { false }
        func point(_ point: CGPoint, toHost target: PlatformHost?) -> CGPoint { point }
        func point(_ point: CGPoint, fromHost source: PlatformHost?) -> CGPoint { point }
        func rect(_ rect: CGRect, toHost target: PlatformHost?) -> CGRect { rect }
        func rect(_ rect: CGRect, fromHost source: PlatformHost?) -> CGRect { rect }
        func attachSlot(_ slot: PlatformHost, below sibling: PlatformHost?) {}
        func removeFromSuperview() { removed = true }
        func deliver(_ event: PlatformInputEvent) {}
        func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    final class Client: LinuxWebPageClient {
        var onCrashed: () -> Void = {}
        var crashCount = 0
        var stages: [LinuxWebStage] = []
        var progress: [Double] = []
        var decide: ((Bool) -> Void)?

        func receive(_ event: LinuxWebEvent) {
            switch event {
            case .crashed:
                crashCount += 1
                onCrashed()
            case let .load(stage):
                stages.append(stage)
            case let .progress(value):
                progress.append(value)
            case let .navigation(_, reply):
                decide = reply
            default:
                break
            }
        }
    }

    func testEndReleasesFocusAndHoldBeforeCleanupAndCrashedEvent() {
        var steps: [String] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { steps.append("focus:\($0)") },
            releaseHold: { steps.append("hold:\($0)") }
        )
        defer { page.close() }
        pane.onWithdraw = { steps.append("withdraw") }
        client.onCrashed = { steps.append("crashed") }

        page.receive("field", ["field": ["x": 1, "y": 2, "height": 16, "size": 12]])
        page.compose("a")
        page.receive("fullscreen", ["value": true])
        XCTAssertNotNil(page.field)
        XCTAssertEqual(page.composed, "a")

        page.end()

        XCTAssertEqual(steps, ["focus:\(page.id)", "hold:\(page.id)", "withdraw", "crashed"])
        XCTAssertNil(page.field)
        XCTAssertEqual(page.composed, "")
        XCTAssertEqual(client.crashCount, 1)
    }

    private let pane = Pane()
    private let client = Client()
    private let newClient = Client()
    private var releasedFocus: [UInt32] = []
    private var releasedHold: [UInt32] = []

    private func trackingReleases(pane: Pane?, client: Client) -> HostWebPage {
        HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { [weak self] in self?.releasedFocus.append($0) },
            releaseHold: { [weak self] in self?.releasedHold.append($0) }
        )
    }

    func testCrashEventReleasesFocusAndHold() {
        let page = trackingReleases(pane: pane, client: client)
        defer { page.close() }

        page.receive("crashed", ["event": "crashed", "page": Int(page.id)])

        XCTAssertEqual(releasedFocus, [page.id])
        XCTAssertEqual(releasedHold, [page.id])
        XCTAssertEqual(client.crashCount, 1)
    }

    func testInputAfterEndIsIgnoredUntilAStartedEvent() throws {
        try startCommandLogger()
        let page = HostWebPage([:], pane: nil, client: Client())
        let id = page.id

        page.end()
        page.key("a", text: "a", flags: 16)
        page.receive("started", [:])
        page.key("b", text: "b", flags: 16)
        page.close()

        let received = try waitForCommands(pageID: id, count: 3)
        let keys = received.filter { $0["do"] as? String == "key" }
        XCTAssertEqual(keys.compactMap { $0["key"] as? String }, ["b"])
    }

    func testACrashedPageIsSilentUntilItLoadsAgain() throws {
        let page = try loggedPage(pane: nil, client: client)
        page.receive("crashed", [:])
        page.receive("finished", [:])
        XCTAssertEqual(client.stages, [])

        page.reload()
        page.receive("decide", ["question": 3, "url": "https://example.com"])
        try XCTUnwrap(client.decide)(true)
        page.receive("started", [:])
        page.receive("finished", [:])
        XCTAssertEqual(client.stages, [.started, .finished])
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(try waitForCommands(pageID: page.id, count: 3).compactMap { $0["do"] as? String }, ["open", "reload", "answer"])
    }

    func testAnAnswerFromBeforeARestartIsDropped() throws {
        let page = try loggedPage(pane: nil, client: client)
        page.receive("decide", ["question": 1, "url": "https://example.com"])
        let old = try XCTUnwrap(client.decide)
        Self.stopCommandLogger()
        try startCommandLogger()
        page.receive("started", [:])
        old(true)
        page.receive("decide", ["question": 2, "url": "https://example.com"])
        try XCTUnwrap(client.decide)(true)
        XCTAssertEqual(try waitForCommands(pageID: page.id, count: 1).compactMap { $0["question"] as? Int }, [2])
    }

    func testEndAfterCloseDoesNotReleaseZeroID() {
        let page = trackingReleases(pane: pane, client: client)

        page.close()
        page.end()

        XCTAssertEqual(releasedFocus, [])
        XCTAssertEqual(releasedHold, [])
        XCTAssertEqual(client.crashCount, 0)
    }

    private static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("loom-host-webpage-\(UUID().uuidString)")
    private static let logURL = folder.appendingPathComponent("commands.jsonl")
    private static let helperURL = folder.appendingPathComponent("helper.py")
    private static var helperStarted = false
    private static var savedWake: (() -> Void)?

    private static func drainMainQueue() {
        if Thread.isMainThread {
            _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
        } else {
            DispatchQueue.main.sync {}
        }
    }

    override class func tearDown() {
        stopCommandLogger()
        drainMainQueue()
        if let wake = savedWake {
            HostMainQueue.wake = wake
            savedWake = nil
        }
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    private static func stopCommandLogger() {
        guard helperStarted else { return }
        helperStarted = false
        HostWebEngine.shared.send("quit")
        let deadline = Date(timeIntervalSinceNow: 5)
        while HostWebEngine.shared.isRunning, Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        XCTAssertFalse(HostWebEngine.shared.isRunning)
    }

    private func startCommandLogger() throws {
        if Self.helperStarted { return }
        try XCTSkipIf(HostWebEngine.shared.isRunning, "HostWebEngine is already running with another helper")
        if Self.savedWake == nil {
            Self.savedWake = HostMainQueue.wake
            HostMainQueue.wake = {}
        }
        try FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        FileManager.default.createFile(atPath: Self.logURL.path, contents: nil)
        let script = """
        #!/usr/bin/env python3
        import json, os, socket, struct

        log_path = os.path.join(os.path.dirname(__file__), '\(Self.logURL.lastPathComponent)')
        sock = socket.fromfd(0, socket.AF_UNIX, socket.SOCK_STREAM)
        ready = b'{"event":"ready"}'
        sock.sendall(struct.pack('<IB', len(ready), 1) + ready)

        stream = sock.makefile('rb')
        while True:
            head = stream.read(4)
            if len(head) != 4:
                break
            length = struct.unpack('<I', head)[0]
            body = stream.read(length)
            if len(body) != length:
                break
            if os.path.exists(log_path):
                with open(log_path, 'ab') as out:
                    out.write(body + b'\\n')
            if json.loads(body.decode('utf-8')).get('do') == 'quit':
                break
        """
        try Data(script.utf8).write(to: Self.helperURL)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: Self.helperURL.path)
        Self.helperStarted = HostWebEngine.shared.start(Self.helperURL.path)
        if !Self.helperStarted, let wake = Self.savedWake {
            HostMainQueue.wake = wake
            Self.savedWake = nil
        }
        XCTAssertTrue(Self.helperStarted)
    }

    private func loggedPage(pane: Pane?, client: Client, trackReleases: Bool = false) throws -> HostWebPage {
        try startCommandLogger()
        let page = trackReleases ? trackingReleases(pane: pane, client: client) : HostWebPage([:], pane: pane, client: client)
        addTeardownBlock { page.close() }
        return page
    }

    private func commands(for pageID: UInt32) -> [[String: Any]] {
        guard let data = try? Data(contentsOf: Self.logURL), let text = String(data: data, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { line in
            guard let object = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any], object["page"] as? Int == Int(pageID) else { return nil }
            return object
        }
    }

    private func waitForCommands(pageID: UInt32, count: Int, file: StaticString = #filePath, line: UInt = #line) throws -> [[String: Any]] {
        let deadline = Date(timeIntervalSinceNow: 5)
        var received = commands(for: pageID)
        while received.count < count, Date() < deadline {
            Thread.sleep(forTimeInterval: 0.01)
            received = commands(for: pageID)
        }
        return try XCTUnwrap(received.count >= count ? received : nil, "Expected \(count) commands for page \(pageID), got \(received.count): \(received)", file: file, line: line)
    }

    private func assertPointer(_ command: [String: Any], kind: Int, button: Int, held: Bool, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(command["do"] as? String, "pointer", file: file, line: line)
        XCTAssertEqual(command["kind"] as? Int, kind, file: file, line: line)
        XCTAssertEqual(command["button"] as? Int, button, file: file, line: line)
        XCTAssertEqual(command["held"] as? Bool, held, file: file, line: line)
    }

    private func checkUnfocus(button: UInt32, expected: Int, from: CGPoint, to: CGPoint) throws {
        let page = try loggedPage(pane: nil, client: Client())
        page.mouse(1, at: from, button: button, clicks: 1, modifiers: 0)
        page.unfocus()
        page.mouse(0, at: to, button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 4)
        assertPointer(received[1], kind: 1, button: expected, held: true)
        XCTAssertEqual(received[2]["do"] as? String, "focus")
        XCTAssertEqual(received[2]["value"] as? Bool, false)
        assertPointer(received[3], kind: 0, button: 1, held: false)
    }

    func testUnfocusClearsHeldLeftButtonSoSubsequentMoveIsNotHeld() throws {
        try checkUnfocus(button: 0, expected: 1, from: CGPoint(x: 10, y: 20), to: CGPoint(x: 30, y: 40))
    }

    func testUnfocusClearsHeldRightButtonAndResetsButtonOnMove() throws {
        try checkUnfocus(button: 1, expected: 3, from: CGPoint(x: 12, y: 24), to: CGPoint(x: 32, y: 44))
    }

    func testMouseMoveStaysHeldUntilReleaseWithoutUnfocus() throws {
        let page = try loggedPage(pane: nil, client: Client())
        page.mouse(1, at: CGPoint(x: 5, y: 6), button: 0, clicks: 1, modifiers: 0)
        page.mouse(0, at: CGPoint(x: 15, y: 16), button: 0, clicks: 0, modifiers: 0)
        page.mouse(2, at: CGPoint(x: 15, y: 16), button: 0, clicks: 1, modifiers: 0)
        page.mouse(0, at: CGPoint(x: 25, y: 26), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 5)
        assertPointer(received[1], kind: 1, button: 1, held: true)
        assertPointer(received[2], kind: 0, button: 1, held: true)
        assertPointer(received[3], kind: 2, button: 1, held: true)
        assertPointer(received[4], kind: 0, button: 1, held: false)
    }

    func testEndClearsHeldButtonSoSubsequentMoveIsNotHeld() throws {
        let page = try loggedPage(pane: nil, client: Client())
        page.mouse(1, at: CGPoint(x: 10, y: 20), button: 1, clicks: 1, modifiers: 0)
        page.end()
        page.mouse(0, at: CGPoint(x: 30, y: 40), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 3)
        assertPointer(received[1], kind: 1, button: 3, held: true)
        assertPointer(received[2], kind: 0, button: 1, held: false)
    }

    func testHideClearsHeldButtonSoSubsequentMoveIsNotHeld() throws {
        try startCommandLogger()
        pane.frame = CGRect(x: 0, y: 0, width: 100, height: 80)
        let page = HostWebPage([:], pane: pane, client: Client())
        defer { page.close() }
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        page.mouse(1, at: CGPoint(x: 10, y: 20), button: 1, clicks: 1, modifiers: 0)
        page.hide()
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        page.mouse(0, at: CGPoint(x: 30, y: 40), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 6)
        assertPointer(received[2], kind: 1, button: 3, held: true)
        XCTAssertEqual(received[3]["do"] as? String, "hide")
        XCTAssertEqual(received[4]["do"] as? String, "size")
        assertPointer(received[5], kind: 0, button: 1, held: false)
    }

    func testReplacingOpenOptionsIgnoresSynchronousAndDelayedStaleCallbacks() throws {
        let page = try loggedPage(pane: pane, client: Client(), trackReleases: true)

        page.receive("options", ["entries": [["title": "First"], ["title": "Second"]]])
        page.receive("options", ["entries": [["title": "Third"]]])
        XCTAssertEqual(pane.offeredCallbacks.count, 2)
        XCTAssertEqual(releasedHold, [])

        pane.offeredCallbacks[0](0)
        pane.offeredCallbacks[0](nil)
        XCTAssertEqual(releasedHold, [])

        pane.offeredCallbacks[1](0)
        pane.offeredCallbacks[1](nil)
        XCTAssertEqual(releasedHold, [page.id])

        let received = try waitForCommands(pageID: page.id, count: 2)
        let choices = received.filter { $0["do"] as? String == "choose" }
        XCTAssertEqual(choices.count, 1)
        XCTAssertEqual(choices.first?["index"] as? Int, 0)
    }

    func testReplacingPastePromptDeniesOnceAndKeepsTheNewHold() throws {
        let page = try loggedPage(pane: pane, client: Client(), trackReleases: true)

        page.receive("paste", ["question": 7])
        page.receive("options", ["entries": [["title": "Copy"]]])
        XCTAssertEqual(pane.offeredCallbacks.count, 2)
        XCTAssertEqual(releasedHold, [])

        pane.offeredCallbacks[0](0)
        XCTAssertEqual(releasedHold, [])

        pane.offeredCallbacks[1](nil)
        XCTAssertEqual(releasedHold, [page.id])

        let received = try waitForCommands(pageID: page.id, count: 3)
        let answers = received.filter { $0["do"] as? String == "answer" }
        XCTAssertEqual(answers.count, 1)
        XCTAssertEqual(answers.first?["question"] as? Int, 7)
        XCTAssertEqual(answers.first?["value"] as? Bool, false)
        let choices = received.filter { $0["do"] as? String == "choose" }
        XCTAssertEqual(choices.count, 1)
        XCTAssertNil(choices.first?["index"])
    }

    func testOutOfRangeOptionIndexCancelsWithoutCrashing() throws {
        let page = try loggedPage(pane: pane, client: Client(), trackReleases: true)

        page.receive("options", ["entries": [["title": "One"], ["title": "Two"]]])
        XCTAssertEqual(pane.offeredCallbacks.count, 1)

        pane.offeredCallbacks[0](5)
        XCTAssertEqual(releasedHold, [page.id])

        let received = try waitForCommands(pageID: page.id, count: 2)
        let choices = received.filter { $0["do"] as? String == "choose" }
        XCTAssertEqual(choices.count, 1)
        XCTAssertNil(choices.first?["index"])
    }

    func testEndAndCloseSuppressOpenOptionCallback() {
        for ending in [true, false] {
            let owner = Pane()
            var released: [UInt32] = []
            let page = HostWebPage([:], pane: owner, client: Client(), releaseHold: { released.append($0) })
            defer { page.close() }
            page.receive("options", ["entries": [["title": "One"]]])
            XCTAssertEqual(owner.offeredCallbacks.count, 1)
            if ending {
                page.end()
            } else {
                page.close()
            }
            owner.offeredCallbacks[0](0)
            XCTAssertEqual(released, ending ? [page.id] : [])
        }
    }

    func testCrashCallbackCanCloseThePage() {
        let page = HostWebPage([:], pane: pane, client: client)
        defer { page.close() }
        client.onCrashed = { page.close() }
        page.end()
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testFailedAnswerCanCloseThePage() throws {
        let page = try loggedPage(pane: pane, client: Client())
        page.call("pending", arguments: [:], isolated: false) { _ in page.close() }
        XCTAssertNotEqual(page.id, 0)
        page.end()
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testANewLoadCanEndAgain() {
        let page = HostWebPage([:], pane: nil, client: client)
        defer { page.close() }
        page.receive("crashed", [:])
        page.receive("started", [:])
        page.receive("crashed", [:])
        page.end()
        XCTAssertEqual(client.crashCount, 2)
    }

    func testAnOptionCannotOutliveThePaneOwner() throws {
        var reads = 0
        let page = HostWebPage([:], pane: pane, client: Client(), pasteText: { reads += 1; return "example" })
        defer { page.close() }
        page.receive("paste", ["question": 1])
        let choose = try XCTUnwrap(pane.activeCallback)
        let replacement = HostWebPage([:], pane: pane, client: Client())
        defer { replacement.close() }
        choose(0)
        XCTAssertEqual(reads, 0)
        XCTAssertTrue(pane.page === replacement)
    }

    func testEndDoesNotReenterWhileFailingAPendingAnswer() throws {
        let page = try loggedPage(pane: nil, client: client, trackReleases: true)

        page.call("pending", arguments: [:], isolated: false) { _ in page.end() }
        page.end()

        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(releasedFocus, [page.id])
        XCTAssertEqual(releasedHold, [page.id])
    }

    func testCloseDoesNotRetainAReentrantPendingAnswer() throws {
        try startCommandLogger()
        var page: HostWebPage? = HostWebPage([:], pane: nil, client: Client())
        weak var weakPage = page

        page?.call("pending", arguments: [:], isolated: false) { _ in
            guard let current = page else { return }
            current.call("nested", arguments: [:], isolated: false) { _ in current.close() }
        }
        page?.close()
        page = nil

        XCTAssertNil(weakPage)
    }

    func testEndReleasesPendingAnswersOnlyOnce() throws {
        try startCommandLogger()
        var failures = 0
        let page = trackingReleases(pane: nil, client: client)
        defer { page.close() }

        page.call("pending", arguments: [:], isolated: false) { _ in failures += 1 }
        page.end()
        page.end()

        XCTAssertEqual(failures, 1)
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(releasedFocus, [page.id])
        XCTAssertEqual(releasedHold, [page.id])
    }

    func testReentrantCloseDuringWithdrawDoesNotOfferNewMenu() {
        let page = trackingReleases(pane: pane, client: Client())
        page.receive("options", ["entries": [["title": "Old"]]])
        pane.onWithdraw = { [weak pane] in
            pane?.onWithdraw = {}
            page.close()
        }
        page.receive("options", ["entries": [["title": "New"]]])
        XCTAssertEqual(pane.offeredCallbacks.count, 1)
        XCTAssertEqual(releasedHold, [])
    }

    func testPasteOnlyAcceptsTheFirstOptionOnce() throws {
        try startCommandLogger()
        var reads = 0
        let page = HostWebPage([:], pane: pane, client: Client(), pasteText: { reads += 1; return "example" })
        let id = page.id
        for (question, index) in [Int?(1), -1, nil, 0].enumerated() {
            page.receive("paste", ["question": question])
            let choose = try XCTUnwrap(pane.activeCallback)
            choose(index)
            choose(0)
        }
        page.close()
        let answers = try waitForCommands(pageID: id, count: 6).filter { $0["do"] as? String == "answer" }
        XCTAssertEqual(answers.compactMap { $0["question"] as? Int }, [0, 1, 2, 3])
        XCTAssertEqual(answers.prefix(3).compactMap { $0["value"] as? Bool }, [false, false, false])
        XCTAssertEqual(answers.last?["value"] as? String, "example")
        XCTAssertEqual(reads, 1)
    }

    func testPasteDeniedOnceOnReplacementEndCloseAndWithdrawal() throws {
        try startCommandLogger()
        for action in ["end", "close", "withdraw", "reload"] {
            let pane = Pane()
            let page = HostWebPage([:], pane: pane, client: Client())
            let id = page.id
            page.receive("paste", ["question": 11])
            page.receive("paste", ["question": 12])
            switch action {
            case "end": page.end()
            case "close": page.close()
            case "withdraw": page.receive("options", ["entries": []])
            default: page.reload()
            }
            for choose in pane.offeredCallbacks { choose(0); choose(nil) }
            page.close()
            let received = try waitForCommands(pageID: id, count: action == "reload" ? 5 : 4)
            let answers = received.filter { $0["do"] as? String == "answer" }
            XCTAssertEqual(answers.compactMap { $0["question"] as? Int }, [11, 12], action)
            XCTAssertEqual(answers.compactMap { $0["value"] as? Bool }, [false, false], action)
        }
    }

    func testAnOldPageEndDoesNotWithdrawAReopenedPagePastePrompt() throws {
        try startCommandLogger()
        let engine = HostWebEngine.shared
        let oldPage = HostWebPage([:], pane: pane, client: client, pasteText: { "old" })
        defer { oldPage.close() }
        oldPage.receive("paste", ["question": 11])
        let oldGeneration = engine.currentGeneration
        Self.stopCommandLogger()
        XCTAssertEqual(client.crashCount, 0)

        try startCommandLogger()
        XCTAssertNotEqual(engine.currentGeneration, oldGeneration)
        let newPage = HostWebPage([:], pane: pane, client: newClient, pasteText: { "new" })
        defer { newPage.close() }
        newPage.receive("paste", ["question": 12])
        engine.handleEvent(2, 0, "", generation: oldGeneration)
        Self.drainMainQueue()
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(newClient.crashCount, 0)
        XCTAssertTrue(engine.owns(newPage))

        let choose = try XCTUnwrap(pane.activeCallback)
        choose(0)
        let received = try waitForCommands(pageID: newPage.id, count: 2)
        let answers = received.filter { $0["do"] as? String == "answer" }
        XCTAssertEqual(answers.compactMap { $0["question"] as? Int }, [12])
        XCTAssertEqual(answers.first?["value"] as? String, "new")
    }

    func testAnOldPageCloseDoesNotClearAReopenedPageOwner() throws {
        let oldPage = HostWebPage([:], pane: pane, client: Client())
        let newPage = HostWebPage([:], pane: pane, client: Client())

        oldPage.close()

        XCTAssertTrue(pane.page === newPage)
        newPage.receive("paste", ["question": 12])
        XCTAssertNotNil(pane.activeCallback)
        newPage.close()
    }

    func testAnOldPageDoesNotNotifyItsClientAfterPaneHandoff() throws {
        try startCommandLogger()
        let oldPage = HostWebPage([:], pane: pane, client: client)
        let newPage = HostWebPage([:], pane: pane, client: newClient)
        defer { oldPage.close() }
        oldPage.receive("finished", [:])
        newPage.receive("finished", [:])
        newPage.close()
        oldPage.receive("finished", [:])
        oldPage.receive("confirm", ["question": 13])
        let answers = try waitForCommands(pageID: oldPage.id, count: 2).filter { $0["do"] as? String == "answer" }
        XCTAssertEqual(answers.compactMap { $0["question"] as? Int }, [13])
        XCTAssertEqual(answers.compactMap { $0["value"] as? Bool }, [false])
        XCTAssertTrue(client.stages.isEmpty)
        XCTAssertEqual(newClient.stages, [.finished])
    }

    func testProgressFromPreviousDocumentIsIgnoredUntilNavigationStarts() throws {
        let page = try loggedPage(pane: nil, client: client)

        page.receive("started", [:])
        page.receive("progress", ["value": 0.4])
        page.reload()
        page.receive("progress", ["value": 0.9])
        XCTAssertEqual(client.progress, [0.4])

        page.receive("started", [:])
        page.receive("progress", ["value": 0.2])
        XCTAssertEqual(client.progress, [0.4, 0.2])
    }
}

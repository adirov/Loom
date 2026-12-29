import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebPageTests: XCTestCase {
    private final class Pane: HostWebPane {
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
        func removeFromSuperview() {}
        func deliver(_ event: PlatformInputEvent) {}
        func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    private final class Client: LinuxWebPageClient {
        var onCrashed: () -> Void = {}
        var crashCount = 0

        func receive(_ event: LinuxWebEvent) {
            if case .crashed = event {
                crashCount += 1
                onCrashed()
            }
        }
    }

    func testEndReleasesFocusAndHoldBeforeCleanupAndCrashedEvent() {
        let pane = Pane()
        let client = Client()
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

    func testCrashEventReleasesFocusAndHold() {
        let pane = Pane()
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )
        defer { page.close() }

        page.receive("crashed", ["event": "crashed", "page": Int(page.id)])

        XCTAssertEqual(releasedFocus, [page.id])
        XCTAssertEqual(releasedHold, [page.id])
        XCTAssertEqual(client.crashCount, 1)
    }

    func testEndAfterCloseDoesNotReleaseZeroID() {
        let pane = Pane()
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        let page = HostWebPage(
            [:],
            pane: pane,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )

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
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        let logLiteral = String(decoding: try encoder.encode(Self.logURL.path), as: UTF8.self)
        let script = """
        #!/usr/bin/env python3
        import json, os, socket, struct

        log_path = \(logLiteral)
        sock = socket.fromfd(0, socket.AF_UNIX, socket.SOCK_STREAM)
        ready = b'{"event":"ready"}'
        sock.sendall(struct.pack('<IB', len(ready), 1) + ready)

        def read_exact(count):
            data = bytearray()
            while len(data) < count:
                chunk = sock.recv(count - len(data))
                if not chunk:
                    return None
                data.extend(chunk)
            return bytes(data)

        while True:
            head = read_exact(4)
            if head is None:
                break
            length = struct.unpack('<I', head)[0]
            body = read_exact(length)
            if body is None:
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

    private func commands(for pageID: UInt32) -> [[String: Any]] {
        guard let data = try? Data(contentsOf: Self.logURL), let text = String(data: data, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { line in
            guard let object = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any], object["page"] as? Int == Int(pageID) else { return nil }
            return object
        }
    }

    private func waitForCommands(pageID: UInt32, count: Int, file: StaticString = #filePath, line: UInt = #line) throws -> [[String: Any]] {
        let deadline = Date(timeIntervalSinceNow: 5)
        while Date() < deadline {
            let received = commands(for: pageID)
            if received.count >= count { return received }
            Thread.sleep(forTimeInterval: 0.01)
        }
        let received = commands(for: pageID)
        XCTFail("Expected \(count) commands for page \(pageID), got \(received.count): \(received)", file: file, line: line)
        return received
    }

    func testUnfocusClearsHeldLeftButtonSoSubsequentMoveIsNotHeld() throws {
        try startCommandLogger()
        let page = HostWebPage([:], pane: nil, client: Client())
        defer { page.close() }
        page.mouse(1, at: CGPoint(x: 10, y: 20), button: 0, clicks: 1, modifiers: 0)
        page.unfocus()
        page.mouse(0, at: CGPoint(x: 30, y: 40), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 4)
        guard received.count >= 4 else { return }
        XCTAssertEqual(received[1]["do"] as? String, "pointer")
        XCTAssertEqual(received[1]["kind"] as? Int, 1)
        XCTAssertEqual(received[1]["button"] as? Int, 1)
        XCTAssertEqual(received[1]["held"] as? Bool, true)
        XCTAssertEqual(received[2]["do"] as? String, "focus")
        XCTAssertEqual(received[2]["value"] as? Bool, false)
        XCTAssertEqual(received[3]["do"] as? String, "pointer")
        XCTAssertEqual(received[3]["kind"] as? Int, 0)
        XCTAssertEqual(received[3]["button"] as? Int, 1)
        XCTAssertEqual(received[3]["held"] as? Bool, false)
    }

    func testUnfocusClearsHeldRightButtonAndResetsButtonOnMove() throws {
        try startCommandLogger()
        let page = HostWebPage([:], pane: nil, client: Client())
        defer { page.close() }
        page.mouse(1, at: CGPoint(x: 12, y: 24), button: 1, clicks: 1, modifiers: 0)
        page.unfocus()
        page.mouse(0, at: CGPoint(x: 32, y: 44), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 4)
        guard received.count >= 4 else { return }
        XCTAssertEqual(received[1]["do"] as? String, "pointer")
        XCTAssertEqual(received[1]["kind"] as? Int, 1)
        XCTAssertEqual(received[1]["button"] as? Int, 3)
        XCTAssertEqual(received[1]["held"] as? Bool, true)
        XCTAssertEqual(received[2]["do"] as? String, "focus")
        XCTAssertEqual(received[2]["value"] as? Bool, false)
        XCTAssertEqual(received[3]["do"] as? String, "pointer")
        XCTAssertEqual(received[3]["kind"] as? Int, 0)
        XCTAssertEqual(received[3]["button"] as? Int, 1)
        XCTAssertEqual(received[3]["held"] as? Bool, false)
    }

    func testMouseMoveStaysHeldUntilReleaseWithoutUnfocus() throws {
        try startCommandLogger()
        let page = HostWebPage([:], pane: nil, client: Client())
        defer { page.close() }
        page.mouse(1, at: CGPoint(x: 5, y: 6), button: 0, clicks: 1, modifiers: 0)
        page.mouse(0, at: CGPoint(x: 15, y: 16), button: 0, clicks: 0, modifiers: 0)
        page.mouse(2, at: CGPoint(x: 15, y: 16), button: 0, clicks: 1, modifiers: 0)
        page.mouse(0, at: CGPoint(x: 25, y: 26), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 5)
        guard received.count >= 5 else { return }
        XCTAssertEqual(received[1]["held"] as? Bool, true)
        XCTAssertEqual(received[2]["kind"] as? Int, 0)
        XCTAssertEqual(received[2]["held"] as? Bool, true)
        XCTAssertEqual(received[3]["kind"] as? Int, 2)
        XCTAssertEqual(received[3]["held"] as? Bool, true)
        XCTAssertEqual(received[4]["kind"] as? Int, 0)
        XCTAssertEqual(received[4]["held"] as? Bool, false)
    }

    func testEndClearsHeldButtonSoSubsequentMoveIsNotHeld() throws {
        try startCommandLogger()
        let page = HostWebPage([:], pane: nil, client: Client())
        defer { page.close() }
        page.mouse(1, at: CGPoint(x: 10, y: 20), button: 1, clicks: 1, modifiers: 0)
        page.end()
        page.mouse(0, at: CGPoint(x: 30, y: 40), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 3)
        guard received.count >= 3 else { return }
        XCTAssertEqual(received[1]["do"] as? String, "pointer")
        XCTAssertEqual(received[1]["kind"] as? Int, 1)
        XCTAssertEqual(received[1]["button"] as? Int, 3)
        XCTAssertEqual(received[1]["held"] as? Bool, true)
        XCTAssertEqual(received[2]["do"] as? String, "pointer")
        XCTAssertEqual(received[2]["kind"] as? Int, 0)
        XCTAssertEqual(received[2]["button"] as? Int, 1)
        XCTAssertEqual(received[2]["held"] as? Bool, false)
    }

    func testHideClearsHeldButtonSoSubsequentMoveIsNotHeld() throws {
        try startCommandLogger()
        let pane = Pane()
        pane.frame = CGRect(x: 0, y: 0, width: 100, height: 80)
        let page = HostWebPage([:], pane: pane, client: Client())
        defer { page.close() }
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        page.mouse(1, at: CGPoint(x: 10, y: 20), button: 1, clicks: 1, modifiers: 0)
        page.hide()
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        page.mouse(0, at: CGPoint(x: 30, y: 40), button: 0, clicks: 0, modifiers: 0)
        let received = try waitForCommands(pageID: page.id, count: 6)
        guard received.count >= 6 else { return }
        XCTAssertEqual(received[2]["do"] as? String, "pointer")
        XCTAssertEqual(received[2]["kind"] as? Int, 1)
        XCTAssertEqual(received[2]["button"] as? Int, 3)
        XCTAssertEqual(received[2]["held"] as? Bool, true)
        XCTAssertEqual(received[3]["do"] as? String, "hide")
        XCTAssertEqual(received[4]["do"] as? String, "size")
        XCTAssertEqual(received[5]["do"] as? String, "pointer")
        XCTAssertEqual(received[5]["kind"] as? Int, 0)
        XCTAssertEqual(received[5]["button"] as? Int, 1)
        XCTAssertEqual(received[5]["held"] as? Bool, false)
    }

    func testReplacingOpenOptionsIgnoresSynchronousAndDelayedStaleCallbacks() throws {
        try startCommandLogger()
        let pane = Pane()
        var releasedHold: [UInt32] = []
        let page = HostWebPage([:], pane: pane, client: Client(), releaseHold: { releasedHold.append($0) })
        defer { page.close() }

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
        try startCommandLogger()
        let pane = Pane()
        var releasedHold: [UInt32] = []
        let page = HostWebPage([:], pane: pane, client: Client(), releaseHold: { releasedHold.append($0) })
        defer { page.close() }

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
        try startCommandLogger()
        let pane = Pane()
        var releasedHold: [UInt32] = []
        let page = HostWebPage([:], pane: pane, client: Client(), releaseHold: { releasedHold.append($0) })
        defer { page.close() }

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
        let endPane = Pane()
        var endReleasedHold: [UInt32] = []
        let endPage = HostWebPage([:], pane: endPane, client: Client(), releaseHold: { endReleasedHold.append($0) })
        endPage.receive("options", ["entries": [["title": "One"]]])
        XCTAssertEqual(endPane.offeredCallbacks.count, 1)
        endPage.end()
        endPane.offeredCallbacks[0](0)
        XCTAssertEqual(endReleasedHold, [endPage.id])
        endPage.close()

        let closePane = Pane()
        var closeReleasedHold: [UInt32] = []
        let closePage = HostWebPage([:], pane: closePane, client: Client(), releaseHold: { closeReleasedHold.append($0) })
        closePage.receive("options", ["entries": [["title": "One"]]])
        XCTAssertEqual(closePane.offeredCallbacks.count, 1)
        closePage.close()
        closePane.offeredCallbacks[0](0)
        XCTAssertEqual(closeReleasedHold, [])
    }

    func testCrashCallbackCanCloseThePage() {
        let client = Client()
        let pane = Pane()
        let page = HostWebPage([:], pane: pane, client: client)
        defer { page.close() }
        client.onCrashed = { page.close() }
        page.end()
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testFailedAnswerCanCloseThePage() throws {
        try startCommandLogger()
        let pane = Pane()
        let page = HostWebPage([:], pane: pane, client: Client())
        defer { page.close() }
        page.call("pending", arguments: [:], isolated: false) { _ in page.close() }
        XCTAssertNotEqual(page.id, 0)
        page.end()
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testANewLoadCanEndAgain() {
        let client = Client()
        let page = HostWebPage([:], pane: nil, client: client)
        defer { page.close() }
        page.receive("crashed", [:])
        page.receive("started", [:])
        page.receive("crashed", [:])
        page.end()
        XCTAssertEqual(client.crashCount, 2)
    }

    func testAnOptionCannotOutliveThePaneOwner() throws {
        let pane = Pane()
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
        try startCommandLogger()
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        let page = HostWebPage(
            [:],
            pane: nil,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )
        defer { page.close() }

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
        let client = Client()
        var releasedFocus: [UInt32] = []
        var releasedHold: [UInt32] = []
        var failures = 0
        let page = HostWebPage(
            [:],
            pane: nil,
            client: client,
            releaseFocus: { releasedFocus.append($0) },
            releaseHold: { releasedHold.append($0) }
        )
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
        let pane = Pane()
        var releasedHold: [UInt32] = []
        let page = HostWebPage([:], pane: pane, client: Client(), releaseHold: { releasedHold.append($0) })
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
        let pane = Pane()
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
        let pane = Pane()
        let oldClient = Client()
        let oldPage = HostWebPage([:], pane: pane, client: oldClient, pasteText: { "old" })
        defer { oldPage.close() }
        oldPage.receive("paste", ["question": 11])
        let oldGeneration = engine.currentGeneration
        Self.stopCommandLogger()
        XCTAssertEqual(oldClient.crashCount, 0)

        try startCommandLogger()
        XCTAssertNotEqual(engine.currentGeneration, oldGeneration)
        let newClient = Client()
        let newPage = HostWebPage([:], pane: pane, client: newClient, pasteText: { "new" })
        defer { newPage.close() }
        newPage.receive("paste", ["question": 12])
        engine.handleEvent(2, 0, "", generation: oldGeneration)
        Self.drainMainQueue()
        XCTAssertEqual(oldClient.crashCount, 1)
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
        let pane = Pane()
        let oldPage = HostWebPage([:], pane: pane, client: Client())
        let newPage = HostWebPage([:], pane: pane, client: Client())

        oldPage.close()

        XCTAssertTrue(pane.page === newPage)
        newPage.receive("paste", ["question": 12])
        XCTAssertNotNil(pane.activeCallback)
        newPage.close()
    }
}

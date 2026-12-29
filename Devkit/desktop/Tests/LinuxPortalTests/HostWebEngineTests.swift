import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebEngineTests: XCTestCase {
    private typealias Client = HostWebPageTests.Client
    private let engine = HostWebEngine.shared
    private var startCount = 0
    private var restore: (() -> Void)?

    override func setUp() {
        super.setUp()
        restore = { [engine, wake = HostMainQueue.wake, start = engine.startHelper, send = engine.sendCommand, close = engine.closeSheet] in
            engine.closeSheet = close
            engine.sendCommand = send
            engine.startHelper = start
            HostMainQueue.wake = wake
        }
        HostMainQueue.wake = {}
        engine.startHelper = { [weak self] _ in
            self?.startCount += 1
            return true
        }
        engine.sendCommand = { _ in true }
        engine.closeSheet = { _ in }
    }

    override func tearDown() {
        engine.handleEvent(2, 0, "")
        drainMainQueue()
        restore?()
        restore = nil
        super.tearDown()
    }

    private func drainMainQueue() {
        let drained = expectation(description: "drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 5)
    }

    private func makePage(client: Client) -> HostWebPage {
        HostWebPage([:], pane: nil, client: client, releaseFocus: { _ in }, releaseHold: { _ in })
    }

    func testEndedClearsRunningBeforeMainQueueAndIgnoresStaleEndForNewPage() {
        XCTAssertTrue(engine.start("helper-1"))
        XCTAssertEqual(startCount, 1)
        XCTAssertTrue(engine.isRunning)

        let firstClient = Client()
        let firstPage = makePage(client: firstClient)

        engine.handleEvent(2, 0, "")
        XCTAssertFalse(engine.isRunning)

        XCTAssertTrue(engine.start("helper-2"))
        XCTAssertEqual(startCount, 2)
        XCTAssertTrue(engine.isRunning)

        let secondClient = Client()
        let secondPage = makePage(client: secondClient)

        drainMainQueue()

        XCTAssertTrue(engine.isRunning)
        XCTAssertEqual(firstClient.crashCount, 1)
        XCTAssertEqual(secondClient.crashCount, 0)
        XCTAssertTrue(engine.latest === secondPage)
        _ = firstPage
    }

    func testALateEndFromAnOldGenerationDoesNotClearAReopenedPage() {
        XCTAssertTrue(engine.start("helper-1"))
        let firstClient = Client()
        let firstPage = makePage(client: firstClient)
        let oldGeneration = engine.currentGeneration
        engine.handleEvent(2, 0, "", generation: oldGeneration)
        XCTAssertFalse(engine.isRunning)

        XCTAssertTrue(engine.start("helper-2"))
        let secondClient = Client()
        let secondPage = makePage(client: secondClient)
        engine.handleEvent(2, 0, "", generation: oldGeneration)

        XCTAssertTrue(engine.isRunning)
        XCTAssertTrue(engine.latest === secondPage)
        drainMainQueue()
        XCTAssertEqual(firstClient.crashCount, 1)
        XCTAssertEqual(secondClient.crashCount, 0)
        _ = firstPage
    }

    func testAReopenedHelperDoesNotOwnAnOldPage() {
        XCTAssertTrue(engine.start("helper-1"))
        let page = makePage(client: Client())
        let generation = engine.currentGeneration
        engine.handleEvent(2, 0, "", generation: generation)
        XCTAssertFalse(engine.isRunning)

        XCTAssertTrue(engine.start("helper-2"))
        XCTAssertFalse(engine.owns(page))
        _ = page
    }

    func testExitWhileMakingPaneDoesNotLeaveAnUnopenedPageAfterRestart() {
        let makePane = HostWebViews.makePane
        defer { HostWebViews.makePane = makePane }
        HostWebViews.makePane = { [engine] in
            engine.handleEvent(2, 0, "")
            return nil
        }
        let views = HostWebViews(helper: "helper-1", folder: "")
        let setup = PlatformWebViewSetup(messageName: "app", store: .ephemeral)
        let client = Client()
        XCTAssertNil(views.open(setup, client: client))
        XCTAssertTrue(engine.start("helper-2"))
        drainMainQueue()
        XCTAssertNil(engine.latest)
        XCTAssertEqual(client.crashCount, 0)
    }

    func testEndedDuringStartLeavesEngineStopped() {
        var startCount = 0
        engine.startHelper = { [engine] _ in
            startCount += 1
            if startCount == 1 {
                engine.handleEvent(2, 0, "")
            }
            return true
        }

        XCTAssertFalse(engine.start("helper-1"))
        XCTAssertFalse(engine.isRunning)
        XCTAssertEqual(startCount, 1)

        XCTAssertTrue(engine.start("helper-2"))
        XCTAssertTrue(engine.isRunning)
        XCTAssertEqual(startCount, 2)
    }

    func testStaleTextAndDrawnEventsFromPreviousGenerationAreIgnored() {
        XCTAssertTrue(engine.start("helper-1"))
        let firstClient = Client()
        let firstPage = makePage(client: firstClient)
        let firstID = firstPage.id

        engine.handleEvent(0, 0, "{\"event\":\"started\",\"page\":\(firstID)}")
        engine.handleEvent(1, firstID, "")
        engine.handleEvent(2, 0, "")
        XCTAssertFalse(engine.isRunning)

        XCTAssertTrue(engine.start("helper-2"))
        XCTAssertEqual(startCount, 2)
        let secondClient = Client()
        let secondPage = makePage(client: secondClient)

        drainMainQueue()

        XCTAssertEqual(firstClient.crashCount, 1)
        XCTAssertTrue(firstClient.stages.isEmpty)
        XCTAssertNil(firstPage.picture)
        XCTAssertEqual(secondClient.crashCount, 0)
        XCTAssertTrue(engine.isRunning)
        _ = secondPage
    }

    func testFailedStartInvalidatesSynchronousCallbackFromThatAttempt() {
        var attempt = 0
        let staleClient = Client()
        engine.startHelper = { [engine] _ in
            attempt += 1
            if attempt == 1 {
                let stalePage = self.makePage(client: staleClient)
                engine.handleEvent(0, 0, "{\"event\":\"started\",\"page\":\(stalePage.id)}")
                return false
            }
            return true
        }

        XCTAssertFalse(engine.start("bad"))
        XCTAssertFalse(engine.isRunning)
        XCTAssertTrue(engine.start("good"))
        XCTAssertTrue(engine.isRunning)

        drainMainQueue()

        XCTAssertTrue(staleClient.stages.isEmpty)
        XCTAssertEqual(staleClient.crashCount, 0)
    }

    func testEndedFromBackgroundThreadDoesNotDeadlockWithRestart() {
        XCTAssertTrue(engine.start("helper-1"))
        let firstClient = Client()
        let firstPage = makePage(client: firstClient)

        let ended = expectation(description: "ended")
        DispatchQueue.global().async { [engine] in
            engine.handleEvent(2, 0, "")
            ended.fulfill()
        }
        wait(for: [ended], timeout: 5)

        XCTAssertFalse(engine.isRunning)
        XCTAssertTrue(engine.start("helper-2"))
        XCTAssertEqual(startCount, 2)

        let secondClient = Client()
        let secondPage = makePage(client: secondClient)

        drainMainQueue()

        XCTAssertTrue(engine.isRunning)
        XCTAssertEqual(firstClient.crashCount, 1)
        XCTAssertEqual(secondClient.crashCount, 0)
        _ = (firstPage, secondPage)
    }

    func testOverlappingStartCallsHelperOnceAndBothReturnTrue() {
        checkOverlappingStarts(retries: false) { true }
    }

    func testOverlappingStartRetriesAfterFirstFailure() {
        checkOverlappingStarts(retries: true) { false }
    }

    func testOverlappingStartWithEndedDuringFirstStartDoesNotDeadlockAndRetries() {
        checkOverlappingStarts(retries: true) {
            HostWebEngine.shared.handleEvent(2, 0, "")
            return true
        }
    }

    private func checkOverlappingStarts(retries: Bool, firstStart: @escaping () -> Bool) {
        let stateLock = NSLock()
        var startCount = 0
        var inFlight = 0
        var maxInFlight = 0
        let firstEntered = DispatchSemaphore(value: 0)
        let secondAboutToStart = DispatchSemaphore(value: 0)
        let secondEntered = DispatchSemaphore(value: 0)
        let releaseFirst = DispatchSemaphore(value: 0)
        let firstDone = DispatchSemaphore(value: 0)
        let secondDone = DispatchSemaphore(value: 0)
        var firstResult: Bool?
        var secondResult: Bool?

        engine.startHelper = { _ in
            stateLock.lock()
            startCount += 1
            let attempt = startCount
            inFlight += 1
            maxInFlight = max(maxInFlight, inFlight)
            stateLock.unlock()

            let ok: Bool
            if attempt == 1 {
                firstEntered.signal()
                releaseFirst.wait()
                ok = firstStart()
            } else {
                secondEntered.signal()
                ok = true
            }

            stateLock.lock()
            inFlight -= 1
            stateLock.unlock()
            return ok
        }

        DispatchQueue.global().async { [engine] in
            firstResult = engine.start("helper")
            firstDone.signal()
        }

        XCTAssertEqual(firstEntered.wait(timeout: .now() + 5), .success)

        DispatchQueue.global().async { [engine] in
            secondAboutToStart.signal()
            secondResult = engine.start("helper")
            secondDone.signal()
        }

        XCTAssertEqual(secondAboutToStart.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondEntered.wait(timeout: .now() + 0.1), .timedOut)

        releaseFirst.signal()

        if retries {
            XCTAssertEqual(secondEntered.wait(timeout: .now() + 5), .success)
        }
        XCTAssertEqual(firstDone.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondDone.wait(timeout: .now() + 5), .success)
        stateLock.lock()
        let finalCount = startCount
        let finalMaxInFlight = maxInFlight
        stateLock.unlock()
        XCTAssertEqual(finalCount, retries ? 2 : 1)
        XCTAssertEqual(finalMaxInFlight, 1)
        XCTAssertEqual(firstResult, !retries)
        XCTAssertEqual(secondResult, true)
        XCTAssertTrue(engine.isRunning)
    }

    func testTextAndDrawnEventsWithAnOldGenerationAreIgnored() {
        XCTAssertTrue(engine.start("helper"))
        let client = Client()
        let page = makePage(client: client)
        let oldGeneration = engine.currentGeneration &- 1

        engine.handleEvent(0, 0, "{\"event\":\"started\",\"page\":\(page.id)}", generation: oldGeneration)
        engine.handleEvent(1, page.id, "", generation: oldGeneration)
        drainMainQueue()

        XCTAssertTrue(client.stages.isEmpty)
        XCTAssertNil(page.picture)
        _ = page
    }

    private var sent: [String] = []
    private var closed: [UInt32] = []

    private func recordCommands(sending succeeds: Bool) {
        engine.sendCommand = { [weak self] in
            self?.sent.append($0)
            return succeeds
        }
        engine.closeSheet = { [weak self] in self?.closed.append($0) }
    }

    func testViewportRetriesAfterARejectedSizeCommand() throws {
        XCTAssertTrue(engine.start("helper"))
        let pane = HostWebPageTests.Pane()
        pane.frame = CGRect(x: 0, y: 0, width: 100, height: 80)
        let page = HostWebPage([:], pane: pane, client: Client())
        defer { page.close() }
        recordCommands(sending: false)
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        XCTAssertEqual(sent.count, 1)
        recordCommands(sending: true)
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        XCTAssertEqual(sent.count, 2)
        page.show(in: 1, area: pane.frame, clip: pane.frame)
        let commands = try sent.map { try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        XCTAssertEqual(commands.map { $0?["do"] as? String }, ["size", "size"])
    }

    func testOpenRemovesPageAndClosesSheetWhenSendFails() {
        recordCommands(sending: false)

        XCTAssertTrue(engine.start("helper"))
        let page = makePage(client: Client())
        let pageID = page.id

        XCTAssertFalse(engine.owns(page))
        XCTAssertNil(engine.latest)
        XCTAssertEqual(closed, [pageID])
        XCTAssertEqual(sent.count, 1)

        page.close()

        XCTAssertEqual(closed, [pageID])
        XCTAssertEqual(sent.count, 1)
    }

    func testOpenWithInvalidJSONRemovesPageAndClosesSheetWithoutSending() {
        recordCommands(sending: true)

        XCTAssertTrue(engine.start("helper"))
        let page = HostWebPage(["invalid": Date()], pane: nil, client: Client(), releaseFocus: { _ in }, releaseHold: { _ in })

        XCTAssertTrue(engine.isRunning)
        XCTAssertTrue(sent.isEmpty)
        XCTAssertFalse(engine.owns(page))
        XCTAssertNil(engine.latest)
        XCTAssertEqual(closed, [page.id])
    }

    func testHostWebViewsOpenReturnsNilAndCleansPaneWhenOpenSendFails() {
        recordCommands(sending: false)

        let savedPane = HostWebViews.makePane
        let pane = HostWebPageTests.Pane()
        defer { HostWebViews.makePane = savedPane }
        HostWebViews.makePane = { pane }

        let views = HostWebViews(helper: "helper", folder: "")
        let setup = PlatformWebViewSetup(messageName: "app", store: .ephemeral)
        let client = Client()

        XCTAssertNil(views.open(setup, client: client))
        XCTAssertNil(engine.latest)
        XCTAssertNil(pane.page)
        XCTAssertTrue(pane.removed)
        XCTAssertEqual(closed.count, 1)
        XCTAssertEqual(sent.count, 1)
        XCTAssertEqual(client.crashCount, 0)
    }

    func testNavigationClearsFieldAndComposition() throws {
        XCTAssertTrue(engine.start("helper"))
        let page = makePage(client: Client())
        defer { page.close() }
        let url = try XCTUnwrap(URL(string: "https://example.com"))
        page.receive("history", ["back": [1]])
        let item = try XCTUnwrap(page.history.back.first)
        let actions: [() -> Void] = [{ page.load(url, prefersCache: false) }, page.reload, { page.go(to: item) }]
        for navigate in actions {
            page.receive("field", ["field": ["x": 1, "y": 2, "height": 16, "size": 12]])
            page.compose("before navigation")
            XCTAssertNotNil(page.field)
            navigate()
            XCTAssertNil(page.field)
            XCTAssertEqual(page.composed, "")
        }
    }

    func testFailedLoadReportsCrashAndRemovesThePage() {
        recordCommands(sending: true)
        XCTAssertTrue(engine.start("helper"))
        let client = Client()
        let page = makePage(client: client)
        engine.sendCommand = { _ in false }
        let id = page.id
        XCTAssertTrue(engine.owns(page))

        let url = URL(string: "https://example.com")!
        page.load(url, prefersCache: false)
        engine.sendCommand = { _ in true }
        page.load(url, prefersCache: false)
        drainMainQueue()
        XCTAssertEqual(client.crashCount, 0)
        XCTAssertTrue(engine.owns(page))
        XCTAssertTrue(closed.isEmpty)

        engine.sendCommand = { _ in false }
        page.load(url, prefersCache: false)
        drainMainQueue()
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertFalse(engine.owns(page))
        XCTAssertNil(engine.latest)
        XCTAssertEqual(page.id, 0)
        XCTAssertEqual(closed, [id])
    }

}

import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebEngineTests: XCTestCase {
    private final class Client: LinuxWebPageClient {
        var crashCount = 0
        var stages: [LinuxWebStage] = []

        func receive(_ event: LinuxWebEvent) {
            switch event {
            case .crashed:
                crashCount += 1
            case let .load(stage):
                stages.append(stage)
            default:
                break
            }
        }
    }

    private var savedWake: (() -> Void)?
    private var savedStart: ((String) -> Bool)?

    override func setUp() {
        super.setUp()
        savedWake = HostMainQueue.wake
        savedStart = HostWebEngine.shared.startHelper
        HostMainQueue.wake = {}
    }

    override func tearDown() {
        HostWebEngine.shared.handleEvent(2, 0, "")
        drainMainQueue()
        if let savedStart {
            HostWebEngine.shared.startHelper = savedStart
        }
        if let savedWake {
            HostMainQueue.wake = savedWake
        }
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
        let engine = HostWebEngine.shared
        var startCount = 0
        engine.startHelper = { _ in
            startCount += 1
            return true
        }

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
        let engine = HostWebEngine.shared
        engine.startHelper = { _ in true }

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
        let engine = HostWebEngine.shared
        engine.startHelper = { _ in true }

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
        let engine = HostWebEngine.shared
        engine.startHelper = { _ in true }
        let makePane = HostWebViews.makePane
        defer { HostWebViews.makePane = makePane }
        HostWebViews.makePane = {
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
        let engine = HostWebEngine.shared
        var startCount = 0
        engine.startHelper = { _ in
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
        let engine = HostWebEngine.shared
        var startCount = 0
        engine.startHelper = { _ in
            startCount += 1
            return true
        }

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
        let engine = HostWebEngine.shared
        var attempt = 0
        let staleClient = Client()
        engine.startHelper = { _ in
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
        let engine = HostWebEngine.shared
        var startCount = 0
        engine.startHelper = { _ in
            startCount += 1
            return true
        }

        XCTAssertTrue(engine.start("helper-1"))
        let firstClient = Client()
        let firstPage = makePage(client: firstClient)

        let ended = expectation(description: "ended")
        DispatchQueue.global().async {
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
        let engine = HostWebEngine.shared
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

            if attempt == 1 {
                firstEntered.signal()
                releaseFirst.wait()
            } else {
                secondEntered.signal()
            }

            stateLock.lock()
            inFlight -= 1
            stateLock.unlock()
            return true
        }

        DispatchQueue.global().async {
            firstResult = engine.start("helper")
            firstDone.signal()
        }

        XCTAssertEqual(firstEntered.wait(timeout: .now() + 5), .success)

        DispatchQueue.global().async {
            secondAboutToStart.signal()
            secondResult = engine.start("helper")
            secondDone.signal()
        }

        XCTAssertEqual(secondAboutToStart.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondEntered.wait(timeout: .now() + 0.1), .timedOut)

        releaseFirst.signal()

        XCTAssertEqual(firstDone.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondDone.wait(timeout: .now() + 5), .success)
        stateLock.lock()
        let finalCount = startCount
        let finalMaxInFlight = maxInFlight
        stateLock.unlock()
        XCTAssertEqual(finalCount, 1)
        XCTAssertEqual(finalMaxInFlight, 1)
        XCTAssertEqual(firstResult, true)
        XCTAssertEqual(secondResult, true)
        XCTAssertTrue(engine.isRunning)
    }

    func testOverlappingStartRetriesAfterFirstFailure() {
        let engine = HostWebEngine.shared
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
                ok = false
            } else {
                secondEntered.signal()
                ok = true
            }

            stateLock.lock()
            inFlight -= 1
            stateLock.unlock()
            return ok
        }

        DispatchQueue.global().async {
            firstResult = engine.start("helper")
            firstDone.signal()
        }

        XCTAssertEqual(firstEntered.wait(timeout: .now() + 5), .success)

        DispatchQueue.global().async {
            secondAboutToStart.signal()
            secondResult = engine.start("helper")
            secondDone.signal()
        }

        XCTAssertEqual(secondAboutToStart.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondEntered.wait(timeout: .now() + 0.1), .timedOut)

        releaseFirst.signal()

        XCTAssertEqual(secondEntered.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(firstDone.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondDone.wait(timeout: .now() + 5), .success)
        stateLock.lock()
        let finalCount = startCount
        let finalMaxInFlight = maxInFlight
        stateLock.unlock()
        XCTAssertEqual(finalCount, 2)
        XCTAssertEqual(finalMaxInFlight, 1)
        XCTAssertEqual(firstResult, false)
        XCTAssertEqual(secondResult, true)
        XCTAssertTrue(engine.isRunning)
    }

    func testOverlappingStartWithEndedDuringFirstStartDoesNotDeadlockAndRetries() {
        let engine = HostWebEngine.shared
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

            if attempt == 1 {
                firstEntered.signal()
                releaseFirst.wait()
                engine.handleEvent(2, 0, "")
            } else {
                secondEntered.signal()
            }

            stateLock.lock()
            inFlight -= 1
            stateLock.unlock()
            return true
        }

        DispatchQueue.global().async {
            firstResult = engine.start("helper")
            firstDone.signal()
        }

        XCTAssertEqual(firstEntered.wait(timeout: .now() + 5), .success)

        DispatchQueue.global().async {
            secondAboutToStart.signal()
            secondResult = engine.start("helper")
            secondDone.signal()
        }

        XCTAssertEqual(secondAboutToStart.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondEntered.wait(timeout: .now() + 0.1), .timedOut)

        releaseFirst.signal()

        XCTAssertEqual(secondEntered.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(firstDone.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(secondDone.wait(timeout: .now() + 5), .success)
        stateLock.lock()
        let finalCount = startCount
        let finalMaxInFlight = maxInFlight
        stateLock.unlock()
        XCTAssertEqual(finalCount, 2)
        XCTAssertEqual(finalMaxInFlight, 1)
        XCTAssertEqual(firstResult, false)
        XCTAssertEqual(secondResult, true)
        XCTAssertTrue(engine.isRunning)
    }

    func testTextAndDrawnEventsWithAnOldGenerationAreIgnored() {
        let engine = HostWebEngine.shared
        engine.startHelper = { _ in true }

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

}

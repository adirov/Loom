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
}

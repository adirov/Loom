import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostPortalBusTests: XCTestCase {
    func testEveryLookupGetsItsOwnProxiesInTheirOrder() {
        let bus = connected(), first = Answers(), second = Answers()
        XCTAssertEqual(bus.expectProxies { first.add($0) }, 1)
        XCTAssertEqual(bus.expectProxies { second.add($0) }, 2)
        bus.receive(14, id: 2, code: 0, text: "http://10.0.0.1:3128")
        bus.receive(14, id: 1, code: 0, text: "direct://")
        bus.receive(14, id: 2, code: 0, text: "socks5://10.0.0.2:1080")
        XCTAssertEqual(first.all + second.all, [])
        bus.receive(15, id: 2, code: 0, text: "")
        XCTAssertEqual(first.all, [])
        XCTAssertEqual(second.all, [.proxies(["http://10.0.0.1:3128", "socks5://10.0.0.2:1080"])])
        bus.receive(15, id: 1, code: 0, text: "")
        bus.receive(15, id: 1, code: 0, text: "")
        XCTAssertEqual(first.all, [.proxies(["direct://"])])
        XCTAssertEqual(second.all.count, 1)
    }

    func testAPortalWithoutTheLookupIsMissingAndEveryOtherErrorAFailure() {
        for (code, expected) in [(1, .missing), (2, .failed), (.max, .failed)] as [(UInt32, PortalProxyReply)] {
            let bus = connected(), answers = Answers()
            XCTAssertEqual(bus.expectProxies { answers.add($0) }, 1)
            bus.receive(14, id: 1, code: 0, text: "direct://")
            bus.receive(15, id: 1, code: code, text: "")
            XCTAssertEqual(answers.all, [expected])
        }
    }

    func testALostConnectionIsAFailureAndNeverNoProxy() {
        let bus = connected(), answers = Answers()
        XCTAssertEqual(bus.expectProxies { answers.add($0) }, 1)
        bus.receive(14, id: 1, code: 0, text: "direct://")
        bus.receive(4, id: 1, code: 0, text: "")
        XCTAssertEqual(answers.all, [.failed])
        bus.receive(15, id: 1, code: 0, text: "")
        XCTAssertEqual(answers.all, [.failed])
        XCTAssertNil(bus.expectProxies { answers.add($0) })
    }

    func testARestartDiscardsTheOldAnswerAndAllowsANewLookup() {
        let bus = connected(), answers = Answers()
        XCTAssertEqual(bus.expectProxies { answers.add($0) }, 1)
        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertEqual(answers.all, [.failed])
        XCTAssertEqual(bus.expectProxies { answers.add($0) }, 2)
        bus.receive(15, id: 1, code: 0, text: "")
        bus.receive(14, id: 2, code: 0, text: "direct://")
        bus.receive(15, id: 2, code: 0, text: "")
        XCTAssertEqual(answers.all, [.failed, .proxies(["direct://"])])
    }

    func testARefusedDialogFailsAndOnlyAMissingPortalHasNoHandle() {
        let path = "/org/freedesktop/portal/desktop/request/1_1/token", failed = PortalFileChooserResponse(code: .max, uris: [])
        for (code, text, handle, ends) in [(0, "", nil, []), (1, "/request/1", "/request/1", []), (2, "", path, [failed])]
            as [(UInt32, String, String?, [PortalFileChooserResponse])] {
            let bus = connected()
            var handles: [String?] = [], responses: [PortalFileChooserResponse] = []
            let observation = bus.onResponse(handle: path) { (response: PortalFileChooserResponse) in responses.append(response) }
            let request = PortalFileChooserRequest(open: PlatformOpenPanelRequest(), host: .modal, token: "token")
            guard let id = bus.expect(request, { handles.append($0) }) else { return XCTFail("not connected") }
            bus.receive(1, id: id, code: code, text: text)
            bus.receive(1, id: id, code: code, text: text)
            XCTAssertEqual(handles, [handle])
            XCTAssertEqual(responses, ends)
            observation.cancel()
        }
    }

    func testARefusedSessionHasNoHandle() {
        let bus = connected()
        var handles: [String?] = []
        bus.createSession(token: "token", accuracy: 0) { handles.append($0) }
        bus.receive(1, id: 1, code: 2, text: "")
        XCTAssertEqual(handles, [nil])
    }

    func testARestartClearsBufferedStateAndKeepsPendingChooserAndAppearanceReader() {
        let bus = connected()
        let path = "/org/freedesktop/portal/desktop/request/1_1/token"
        var chooserHandles: [String?] = []
        var chooserResponses: [PortalFileChooserResponse] = []
        var staleURIs: [PortalFileChooserResponse] = []
        var shortcutResponses: [PortalShortcutResponse] = []
        var shortcutSignals: [PortalShortcutSignal] = []
        var appearanceAnswers: [PortalAppearanceSnapshot?] = []

        let chooserObs = bus.onResponse(handle: path) { (response: PortalFileChooserResponse) in chooserResponses.append(response) }
        let uriObs = bus.onResponse(handle: "/request/chooser") { (response: PortalFileChooserResponse) in staleURIs.append(response) }
        let shortcutObs = bus.onResponse(handle: "/request/shortcuts") { (response: PortalShortcutResponse) in shortcutResponses.append(response) }
        let signalObs = bus.onSignal { shortcutSignals.append($0) }
        defer {
            chooserObs.cancel()
            uriObs.cancel()
            shortcutObs.cancel()
            signalObs.cancel()
        }

        let request = PortalFileChooserRequest(open: PlatformOpenPanelRequest(), host: .modal, token: "token")
        guard let chooserID = bus.expect(request, { chooserHandles.append($0) }) else { return XCTFail("not connected") }
        XCTAssertEqual(bus.expectAppearance { appearanceAnswers.append($0) }, 1)

        bus.receive(2, id: 0, code: 0, text: "file:///stale.txt")
        bus.receive(8, id: 0, code: 0, text: "stale-bound")
        bus.receive(9, id: 0, code: 0, text: "Ctrl+S")
        bus.receive(10, id: 0, code: 1, text: "/session/stale")
        bus.receive(8, id: 0, code: 0, text: "stale-changed")

        bus.receive(4, id: 0, code: 0, text: "")

        XCTAssertEqual(bus.appearanceReaderCount, 1)
        XCTAssertTrue(appearanceAnswers.isEmpty)

        bus.receive(3, id: 0, code: 0, text: "/request/chooser")
        bus.receive(5, id: 0, code: 0, text: "/request/shortcuts")
        bus.receive(12, id: 0, code: 0, text: "/session/1")

        XCTAssertEqual(staleURIs, [PortalFileChooserResponse(code: 0, uris: [])])
        XCTAssertEqual(shortcutResponses, [PortalShortcutResponse(code: 0, session: nil, shortcuts: nil)])
        XCTAssertEqual(shortcutSignals, [.serviceLost, .changed(session: "/session/1", shortcuts: [])])

        bus.receive(1, id: chooserID, code: 2, text: "")
        XCTAssertEqual(chooserHandles, [path])
        XCTAssertEqual(chooserResponses, [PortalFileChooserResponse(code: .max, uris: [])])
    }

    func testALostConnectionClearsBufferedStateAndDrainsAppearanceReadersUnderLock() {
        let bus = connected()
        var events: [String] = []
        var readerCountDuringLoss: Int?
        var staleURIs: [PortalFileChooserResponse] = []
        var shortcutResponses: [PortalShortcutResponse] = []
        var shortcutSignals: [PortalShortcutSignal] = []

        let lossObs = bus.onServiceLoss { [weak bus] in
            readerCountDuringLoss = bus?.appearanceReaderCount
            events.append("loss")
        }
        let signalObs = bus.onSignal { signal in
            shortcutSignals.append(signal)
            if case .serviceLost = signal { events.append("signal") }
        }
        let appearanceObs = bus.observe { signal in
            if case .invalidated = signal { events.append("invalidated") }
        }
        let uriObs = bus.onResponse(handle: "/request/chooser") { (response: PortalFileChooserResponse) in staleURIs.append(response) }
        let shortcutObs = bus.onResponse(handle: "/request/shortcuts") { (response: PortalShortcutResponse) in shortcutResponses.append(response) }
        defer {
            lossObs.cancel()
            signalObs.cancel()
            appearanceObs.cancel()
            uriObs.cancel()
            shortcutObs.cancel()
        }

        let request = PortalFileChooserRequest(open: PlatformOpenPanelRequest(), host: .modal, token: "token")
        XCTAssertNotNil(bus.expect(request) { events.append("reply:\($0 == nil ? "nil" : "value")") })
        XCTAssertNotNil(bus.expectAppearance { events.append("appearance:\($0 == nil ? "nil" : "value")") })
        XCTAssertEqual(bus.appearanceReaderCount, 1)

        bus.receive(2, id: 0, code: 0, text: "file:///stale.txt")
        bus.receive(8, id: 0, code: 0, text: "stale-bound")
        bus.receive(10, id: 0, code: 1, text: "/session/stale")
        bus.receive(8, id: 0, code: 0, text: "stale-changed")

        bus.receive(4, id: 1, code: 0, text: "")

        XCTAssertEqual(readerCountDuringLoss, 0)
        XCTAssertEqual(bus.appearanceReaderCount, 0)
        XCTAssertEqual(events, ["loss", "signal", "reply:nil", "appearance:nil", "invalidated"])
        XCTAssertNil(bus.expectAppearance { _ in })

        bus.receive(3, id: 0, code: 0, text: "/request/chooser")
        bus.receive(5, id: 0, code: 0, text: "/request/shortcuts")
        bus.receive(12, id: 0, code: 0, text: "/session/1")

        XCTAssertEqual(staleURIs, [PortalFileChooserResponse(code: 0, uris: [])])
        XCTAssertEqual(shortcutResponses, [PortalShortcutResponse(code: 0, session: nil, shortcuts: nil)])
        XCTAssertEqual(shortcutSignals, [.serviceLost, .changed(session: "/session/1", shortcuts: [])])
    }

    func testARestartDrainsNetworkAndScreenCastReadersAndAllowsNewReads() {
        let bus = connected()
        var networkAnswers: [PortalNetworkStatus?] = []
        var screenCastAnswers: [UInt32?] = []
        var wakes = 0
        let previousWake = HostMainQueue.wake
        HostMainQueue.wake = { wakes += 1 }
        defer { HostMainQueue.wake = previousWake }

        XCTAssertEqual(bus.expectNetwork { networkAnswers.append($0) }, 1)
        XCTAssertEqual(bus.expectScreenCast { screenCastAnswers.append($0) }, 1)
        XCTAssertEqual(bus.networkReaderCount, 1)
        XCTAssertEqual(bus.screenCastReaderCount, 1)

        bus.receive(4, id: 0, code: 0, text: "")

        XCTAssertEqual(bus.networkReaderCount, 0)
        XCTAssertEqual(bus.screenCastReaderCount, 0)
        XCTAssertEqual(networkAnswers, [nil])
        XCTAssertEqual(screenCastAnswers, [nil])
        XCTAssertEqual(wakes, 1)
        XCTAssertEqual(bus.expectNetwork { networkAnswers.append($0) }, 2)
        XCTAssertEqual(bus.expectScreenCast { screenCastAnswers.append($0) }, 2)
    }

    func testALostConnectionDrainsNetworkAndScreenCastReadersUnderLockAndRejectsNewReads() {
        let bus = connected()
        var events: [String] = []
        var networkCountDuringLoss: Int?
        var screenCastCountDuringLoss: Int?
        var wakes = 0
        let previousWake = HostMainQueue.wake
        HostMainQueue.wake = { wakes += 1 }
        defer { HostMainQueue.wake = previousWake }

        let lossObs = bus.onServiceLoss { [weak bus] in
            networkCountDuringLoss = bus?.networkReaderCount
            screenCastCountDuringLoss = bus?.screenCastReaderCount
            events.append("loss")
        }
        defer { lossObs.cancel() }

        XCTAssertEqual(bus.expectNetwork { events.append("network:\($0 == nil ? "nil" : "value")") }, 1)
        XCTAssertEqual(bus.expectScreenCast { events.append("screencast:\($0 == nil ? "nil" : "value")") }, 1)
        XCTAssertEqual(bus.networkReaderCount, 1)
        XCTAssertEqual(bus.screenCastReaderCount, 1)

        bus.receive(4, id: 1, code: 0, text: "")

        XCTAssertEqual(networkCountDuringLoss, 0)
        XCTAssertEqual(screenCastCountDuringLoss, 0)
        XCTAssertEqual(bus.networkReaderCount, 0)
        XCTAssertEqual(bus.screenCastReaderCount, 0)
        XCTAssertEqual(events, ["network:nil", "screencast:nil", "loss"])
        XCTAssertEqual(wakes, 1)
        XCTAssertNil(bus.expectNetwork { _ in })
        XCTAssertNil(bus.expectScreenCast { _ in })

        var disconnectedNetwork: [PortalNetworkStatus?] = []
        var disconnectedScreenCast: [UInt32?] = []
        bus.readNetworkStatus { disconnectedNetwork.append($0) }
        bus.availableSourceTypes { disconnectedScreenCast.append($0) }
        XCTAssertEqual(disconnectedNetwork, [nil])
        XCTAssertEqual(disconnectedScreenCast, [nil])
        XCTAssertEqual(bus.networkReaderCount, 0)
        XCTAssertEqual(bus.screenCastReaderCount, 0)
    }

    func testALostConnectionClearsHighContrastAndNotifiesOnce() {
        let bus = connected()
        var events: [String] = []
        var contrastDuringLoss: Bool?
        var contrastDuringInvalidated: Bool?

        let contrastObs = bus.observeContrast { [weak bus] in
            events.append("contrast:\(bus?.highContrast == true ? "true" : "false")")
        }
        let lossObs = bus.onServiceLoss { [weak bus] in
            contrastDuringLoss = bus?.highContrast
            events.append("loss")
        }
        let appearanceObs = bus.observe { [weak bus] signal in
            if case .invalidated = signal {
                contrastDuringInvalidated = bus?.highContrast
                events.append("invalidated")
            }
        }
        defer {
            contrastObs.cancel()
            lossObs.cancel()
            appearanceObs.cancel()
        }

        XCTAssertFalse(bus.highContrast)
        bus.follow(contrast: true)
        XCTAssertTrue(bus.highContrast)

        bus.receive(4, id: 1, code: 0, text: "")

        XCTAssertEqual(contrastDuringLoss, false)
        XCTAssertEqual(contrastDuringInvalidated, false)
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(events, ["contrast:true", "loss", "invalidated", "contrast:false"])

        bus.receive(4, id: 1, code: 0, text: "")
        XCTAssertEqual(events.filter { $0.hasPrefix("contrast:") }.count, 2)

        let lowContrastBus = connected()
        var lowContrastChanges = 0
        let lowObs = lowContrastBus.observeContrast { lowContrastChanges += 1 }
        defer { lowObs.cancel() }

        lowContrastBus.receive(4, id: 1, code: 0, text: "")
        XCTAssertFalse(lowContrastBus.highContrast)
        XCTAssertEqual(lowContrastChanges, 0)
    }

    func testARestartKeepsHighContrastAndDoesNotNotifyContrastObservers() {
        let bus = connected()
        var contrastChanges = 0
        let contrastObs = bus.observeContrast { contrastChanges += 1 }
        defer { contrastObs.cancel() }

        bus.follow(contrast: true)
        XCTAssertTrue(bus.highContrast)
        XCTAssertEqual(contrastChanges, 1)

        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertTrue(bus.highContrast)
        XCTAssertEqual(contrastChanges, 1)
    }

    func testLateAppearanceReplyAfterDisconnectLeavesHighContrastFalseAndDoesNotNotifyOrReply() {
        let bus = connected()
        var contrastChanges = 0
        var answers: [PortalAppearanceSnapshot?] = []
        let contrastObs = bus.observeContrast { contrastChanges += 1 }
        defer { contrastObs.cancel() }

        guard let id = bus.expectAppearance({ answers.append($0) }) else { return XCTFail("not connected") }
        let snapshot = PortalAppearanceSnapshot(colorScheme: 1, accentColor: PortalRGB(red: 0.25, green: 0.5, blue: 1.0), enableAnimations: true)

        bus.receive(4, id: 1, code: 0, text: "")
        XCTAssertEqual(answers, [nil])
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(contrastChanges, 0)

        bus.finishAppearance(id: id, found: true, snapshot: snapshot, highContrast: true)
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(contrastChanges, 0)
        XCTAssertEqual(answers, [nil])
        XCTAssertEqual(bus.appearanceReaderCount, 0)
    }

    func testDuplicateAndUnknownAppearanceRepliesDoNotChangeHighContrastOrNotify() {
        let bus = connected()
        var contrastChanges = 0
        var answers: [PortalAppearanceSnapshot?] = []
        let contrastObs = bus.observeContrast { contrastChanges += 1 }
        defer { contrastObs.cancel() }

        guard let id = bus.expectAppearance({ answers.append($0) }) else { return XCTFail("not connected") }
        let snapshot = PortalAppearanceSnapshot(colorScheme: 2, accentColor: nil, enableAnimations: false)

        bus.finishAppearance(id: id, found: true, snapshot: snapshot, highContrast: false)
        XCTAssertEqual(answers, [snapshot])
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(contrastChanges, 0)

        bus.finishAppearance(id: id, found: true, snapshot: snapshot, highContrast: true)
        XCTAssertEqual(answers, [snapshot])
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(contrastChanges, 0)

        bus.finishAppearance(id: id + 99, found: true, snapshot: snapshot, highContrast: true)
        XCTAssertEqual(answers, [snapshot])
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(contrastChanges, 0)

        guard let highID = bus.expectAppearance({ answers.append($0) }) else { return XCTFail("not connected") }
        bus.finishAppearance(id: highID, found: true, snapshot: snapshot, highContrast: true)
        XCTAssertTrue(bus.highContrast)
        XCTAssertEqual(contrastChanges, 1)

        bus.finishAppearance(id: highID, found: true, snapshot: snapshot, highContrast: false)
        bus.finishAppearance(id: highID + 99, found: false, snapshot: nil, highContrast: false)
        XCTAssertTrue(bus.highContrast)
        XCTAssertEqual(contrastChanges, 1)
        XCTAssertEqual(answers, [snapshot, snapshot])
    }

    func testPendingAppearanceReplyAfterRestartUpdatesHighContrastNotifiesAndDeliversSnapshot() {
        let bus = connected()
        var events: [String] = []
        var answers: [PortalAppearanceSnapshot?] = []
        let contrastObs = bus.observeContrast { [weak bus] in
            events.append("contrast:\(bus?.highContrast == true ? "true" : "false")")
        }
        defer { contrastObs.cancel() }

        guard let id = bus.expectAppearance({ snapshot in
            answers.append(snapshot)
            events.append("reply:\(snapshot == nil ? "nil" : "value")")
        }) else { return XCTFail("not connected") }
        let snapshot = PortalAppearanceSnapshot(colorScheme: 1, accentColor: PortalRGB(red: 0.1, green: 0.2, blue: 0.3), enableAnimations: true)

        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertEqual(bus.appearanceReaderCount, 1)
        XCTAssertFalse(bus.highContrast)
        XCTAssertTrue(events.isEmpty)

        bus.finishAppearance(id: id, found: true, snapshot: snapshot, highContrast: true)
        XCTAssertTrue(bus.highContrast)
        XCTAssertEqual(bus.appearanceReaderCount, 0)
        XCTAssertEqual(answers, [snapshot])
        XCTAssertEqual(events, ["contrast:true", "reply:value"])
    }

    func testOnTimeAppearanceReplyWithFoundFalseResetsHighContrastAndDeliversNil() {
        let bus = connected()
        bus.follow(contrast: true)
        XCTAssertTrue(bus.highContrast)

        var events: [String] = []
        var answers: [PortalAppearanceSnapshot?] = []
        let contrastObs = bus.observeContrast { [weak bus] in
            events.append("contrast:\(bus?.highContrast == true ? "true" : "false")")
        }
        defer { contrastObs.cancel() }

        guard let id = bus.expectAppearance({ snapshot in
            answers.append(snapshot)
            events.append("reply:\(snapshot == nil ? "nil" : "value")")
        }) else { return XCTFail("not connected") }
        let snapshot = PortalAppearanceSnapshot(colorScheme: 1, accentColor: nil, enableAnimations: true)

        bus.finishAppearance(id: id, found: false, snapshot: snapshot, highContrast: true)
        XCTAssertFalse(bus.highContrast)
        XCTAssertEqual(bus.appearanceReaderCount, 0)
        XCTAssertEqual(answers, [nil])
        XCTAssertEqual(events, ["contrast:false", "reply:nil"])
    }

    private final class Answers: @unchecked Sendable {
        private let lock = NSLock()
        private var answers: [PortalProxyReply] = []
        var all: [PortalProxyReply] { lock.withLock { answers } }
        func add(_ answer: PortalProxyReply) { lock.withLock { answers.append(answer) } }
    }

    private func connected() -> HostPortalBus {
        let bus = HostPortalBus()
        bus.receive(0, id: 0, code: 0, text: ":1.1")
        return bus
    }
}

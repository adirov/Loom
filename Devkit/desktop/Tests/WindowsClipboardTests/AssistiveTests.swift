#if LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import HostInput
import PlatformServices
import PlatformWindows
import XCTest
@testable import WindowsClipboard

private final class InertSettings: WindowsSettingsSource {
    func currentSettings() -> WindowsSystemSettingsSnapshot { WindowsSystemSettingsSnapshot() }
    func observeChanges(_ handler: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
}

final class AssistiveTests: XCTestCase {
    func testHostAssistiveTracksObserversAndForwardsAnnouncements() {
        var isRunning = false
        var starts = 0
        var stops = 0
        var trigger: (() -> Void)?
        var spoken: [(UInt64, String)] = []
        var handle: UInt64 = 42

        let source = HostAssistive(
            screenReader: { isRunning },
            start: { changed in
                starts += 1
                trigger = changed
            },
            stop: {
                stops += 1
                trigger = nil
            },
            announce: { window, text in
                spoken.append((window, text))
            },
            window: { handle }
        )

        XCTAssertEqual(source.currentAssistiveState(), WindowsAssistiveState(screenReaderEnabled: false, switchControlEnabled: false))
        XCTAssertEqual(starts, 0)
        XCTAssertEqual(stops, 0)

        var firstCalls = 0
        var secondCalls = 0
        let first = source.observeChanges { firstCalls += 1 }
        XCTAssertEqual(starts, 1)
        let second = source.observeChanges { secondCalls += 1 }
        XCTAssertEqual(starts, 1)

        isRunning = true
        XCTAssertEqual(source.currentAssistiveState(), WindowsAssistiveState(screenReaderEnabled: true, switchControlEnabled: false))
        trigger?()
        XCTAssertEqual(firstCalls, 1)
        XCTAssertEqual(secondCalls, 1)

        first.cancel()
        XCTAssertEqual(stops, 0)
        trigger?()
        XCTAssertEqual(firstCalls, 1)
        XCTAssertEqual(secondCalls, 2)

        second.cancel()
        XCTAssertEqual(stops, 1)
        XCTAssertNil(trigger)

        let third = source.observeChanges { firstCalls += 1 }
        XCTAssertEqual(starts, 2)
        trigger?()
        XCTAssertEqual(firstCalls, 2)
        third.cancel()
        XCTAssertEqual(stops, 2)

        source.announce("New message")
        handle = 99
        source.announce("Sent")
        XCTAssertEqual(spoken.map(\.0), [42, 99])
        XCTAssertEqual(spoken.map(\.1), ["New message", "Sent"])
    }

    func testWindowsPlatformReportsScreenReaderChangesAndSanitizesAnnouncements() {
        var isRunning = false
        var trigger: (() -> Void)?
        var spoken: [(UInt64, String)] = []
        let source = HostAssistive(
            screenReader: { isRunning },
            start: { trigger = $0 },
            stop: { trigger = nil },
            announce: { spoken.append(($0, $1)) },
            window: { 77 }
        )
        let appearance = WindowsAppearanceCenter(source: InertSettings(), deliver: { $0() })
        let accessibility = WindowsAccessibility(appearance: appearance, assistive: source, deliver: { $0() })

        var changes = 0
        let token = accessibility.observeAssistiveTechnology { changes += 1 }
        defer { token.cancel() }

        XCTAssertFalse(accessibility.voiceOverEnabled)
        accessibility.announce("Ignored while inactive")
        XCTAssertTrue(spoken.isEmpty)

        trigger?()
        XCTAssertEqual(changes, 0)

        isRunning = true
        trigger?()
        XCTAssertTrue(accessibility.voiceOverEnabled)
        XCTAssertEqual(changes, 1)

        trigger?()
        XCTAssertEqual(changes, 1)

        accessibility.announce("   ")
        XCTAssertTrue(spoken.isEmpty)
        accessibility.announce("  Hello\0 world  ")
        XCTAssertEqual(spoken.count, 1)
        XCTAssertEqual(spoken[0].0, 77)
        XCTAssertEqual(spoken[0].1, "Hello world")

        isRunning = false
        trigger?()
        XCTAssertFalse(accessibility.voiceOverEnabled)
        XCTAssertEqual(changes, 2)
    }

    func testPlatformWiresInjectedAssistiveSource() {
        var isRunning = true
        var spoken: [String] = []
        let source = HostAssistive(
            screenReader: { isRunning },
            start: { _ in },
            stop: {},
            announce: { _, text in spoken.append(text) }
        )
        let appearance = WindowsAppearanceCenter(source: InertSettings(), deliver: { $0() })
        let platform = WindowsPlatform(FakeOwner(), appearance: appearance, assistive: source)
        XCTAssertTrue(platform.accessibility is WindowsAccessibility)
        XCTAssertTrue(platform.accessibility.voiceOverEnabled)
        platform.accessibility.announce("Connected")
        XCTAssertEqual(spoken, ["Connected"])
        isRunning = false
    }

    func testAnAnnouncementReachesTheApp() {
        let heard = expectation(description: "spoken")
        WindowsPlatform.speak = { if $0 == "Sent" { heard.fulfill() } }
        defer { WindowsPlatform.speak = { _ in } }
        HostAssistive(window: { 0 }).announce("Sent")
        wait(for: [heard], timeout: 5)
    }

    #if os(Windows)
    func testNativeHostAssistiveReadsAndObserves() {
        let host = HostAssistive(window: { 0 })
        _ = host.currentAssistiveState()

        for _ in 0..<20 {
            let observation = host.observeChanges {}
            observation.cancel()
        }

        let fired = expectation(description: "assistive change")
        let observation = host.observeChanges { fired.fulfill() }
        HostAssistive.changed()
        wait(for: [fired], timeout: 5)
        observation.cancel()
    }
    #endif
}
#endif

import AppKit
import LoomCore
@testable import LoomUI
import Metal
import XCTest

private final class FakeGlassRenderer: ValueTransformer {
    static var isSupported = true
    static var warmUpInputs = 0
    override func transformedValue(_ value: Any?) -> Any? {
        let input = value as? [Any]
        if input?.first as? String == "glassWarm" {
            Self.warmUpInputs += 1
            return true
        }
        return input?.count == 1 ? Self.isSupported : false
    }
}

final class GlassBackendTests: XCTestCase {
    private func backends(_ environment: [String: String] = [:], supported: Bool = true) -> LoomGlassBackends {
        LoomGlassBackends(environment: environment, find: { _ in
            FakeGlassRenderer.isSupported = supported
            return LoomGlassGPUI(FakeGlassRenderer())
        }, warm: { _ in })
    }

    private func warmUps(_ environment: [String: String], supported: Bool = true, _ body: (LoomGlassBackends) -> Void) -> Int {
        var warmUps = 0
        let backends = LoomGlassBackends(environment: environment, find: { _ in
            FakeGlassRenderer.isSupported = supported
            return LoomGlassGPUI(FakeGlassRenderer())
        }, warm: { _ in warmUps += 1 })
        body(backends)
        return warmUps
    }

    func testSelectingGPUIWarmsItUpOnceAfterTheCurrentTurn() {
        var warmUps = 0
        let backends = LoomGlassBackends(environment: ["TG_LOOM_GLASS_BACKEND": "gpui"], find: { _ in
            FakeGlassRenderer.isSupported = true
            return LoomGlassGPUI(FakeGlassRenderer())
        }, warm: { _ in warmUps += 1 })
        backends.prepare()
        XCTAssertEqual(warmUps, 0)
        awaitMain()
        XCTAssertEqual(warmUps, 1)
        _ = (backends.gpui, backends.active)
        backends.prepare()
        awaitMain()
        XCTAssertEqual(warmUps, 1)
    }

    func testMetalAndAMissingRendererAreNotWarmedUp() {
        XCTAssertEqual(warmUps([:]) { $0.prepare(); awaitMain(); _ = $0.gpui }, 0)
        XCTAssertEqual(warmUps(["TG_LOOM_GLASS_BACKEND": "gpui"], supported: false) { $0.prepare(); awaitMain() }, 0)
    }

    func testEachDeviceIsWarmedUpOnce() throws {
        guard #available(macOS 10.14, *), MTLCreateSystemDefaultDevice() != nil else { throw XCTSkip("no Metal device") }
        FakeGlassRenderer.warmUpInputs = 0
        let gpui = try XCTUnwrap(LoomGlassGPUI(FakeGlassRenderer()))
        let warmUp = LoomGlassWarmUp()
        for expected in [true, false] {
            let done = expectation(description: "warm-up")
            warmUp.start(gpui) { encoded in
                XCTAssertFalse(Thread.isMainThread)
                XCTAssertEqual(encoded, expected)
                done.fulfill()
            }
            wait(for: [done], timeout: 30)
        }
        XCTAssertEqual(FakeGlassRenderer.warmUpInputs, 1)
    }

    func testTheGPUIRendererTakesTheWarmUpWhileTheMainThreadEncodes() throws {
        let environment = ProcessInfo.processInfo.environment
        try XCTSkipIf(environment["LOOM_GPUI_BUNDLE"] == nil, "needs LOOM_GPUI_BUNDLE")
        guard #available(macOS 10.14, *), let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("no Metal device") }
        let backends = LoomGlassBackends(environment: environment.merging(["TG_LOOM_GLASS_BACKEND": "gpui"]) { _, new in new }, warm: { _ in })
        let gpui = try XCTUnwrap(backends.gpui)
        let descriptor = LoomMetalGlassPipelines.surfaceDescriptor(GlassProgramWarmup.side, GlassProgramWarmup.side)
        descriptor.storageMode = .private
        let frame = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
        let queue = try XCTUnwrap(device.makeCommandQueue())
        let program = Data(try XCTUnwrap(GlassProgramWarmup.encoded()))
        let done = expectation(description: "warm-up")
        LoomGlassWarmUp().start(gpui) { encoded in
            XCTAssertTrue(encoded)
            done.fulfill()
        }
        for _ in 0..<5 {
            let commandBuffer = try XCTUnwrap(queue.makeCommandBuffer())
            XCTAssertTrue(gpui.encode(program, over: frame, commandBuffer: commandBuffer))
            commandBuffer.commit()
            commandBuffer.waitUntilCompleted()
            XCTAssertNil(commandBuffer.error)
        }
        wait(for: [done], timeout: 120)
    }

    func testMetalIsTheDefault() {
        let backends = backends()
        XCTAssertEqual(backends.requested, .metal)
        XCTAssertEqual(backends.active, .metal)
        XCTAssertFalse(backends.isRequestedByEnvironment)
    }

    func testTheEnvironmentChoosesTheBackend() {
        XCTAssertEqual(backends(["TG_LOOM_GLASS_BACKEND": "gpui"]).active, .gpui)
        XCTAssertTrue(backends(["TG_LOOM_GLASS_BACKEND": "metal"]).isRequestedByEnvironment)
        XCTAssertFalse(backends(["TG_LOOM_GLASS_BACKEND": "vulkan"]).isRequestedByEnvironment)
    }

    func testTheBackendCanBeSwitchedBothWays() {
        let backends = backends()
        backends.requested = .gpui
        XCTAssertEqual(backends.active, .gpui)
        backends.requested = .metal
        XCTAssertEqual(backends.active, .metal)
        XCTAssertNil(backends.gpui)
    }

    func testMetalIsReportedWhenGPUIIsNotAvailable() {
        let backends = backends(["TG_LOOM_GLASS_BACKEND": "gpui"], supported: false)
        XCTAssertEqual(backends.requested, .gpui)
        XCTAssertEqual(backends.active, .metal)
    }

    func testTheRendererIsLookedUpOnceUntilTheSetupChanges() {
        var lookups = 0
        let backends = LoomGlassBackends(environment: ["TG_LOOM_GLASS_BACKEND": "gpui"]) { _ in
            lookups += 1
            return nil
        }
        _ = (backends.gpui, backends.gpui, backends.active)
        XCTAssertEqual(lookups, 1)
        backends.bundle = Bundle(for: Self.self)
        _ = backends.gpui
        XCTAssertEqual(lookups, 2)
    }
}

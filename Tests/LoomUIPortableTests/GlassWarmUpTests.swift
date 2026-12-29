import Foundation
import LoomCore
import XCTest
@testable import LoomUI

final class GlassWarmUpTests: XCTestCase {
    private func check(_ warmUp: LoomGlassWarmUp, result: Bool, target: @escaping () -> LoomGlassWarmUp.Target?) {
        let done = expectation(description: "Завершение прогрева")
        warmUp.start(target: target) { encoded in
            XCTAssertFalse(Thread.isMainThread)
            XCTAssertEqual(encoded, result)
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
    }

    func testWarmsEachDeviceOnceWithTheEncodedProgramOffMain() throws {
        let warmUp = LoomGlassWarmUp()
        let bytes = Data(try XCTUnwrap(GlassProgramWarmup.encoded()))
        for (registryID, expected) in [(UInt64(1), true), (1, false), (2, true)] {
            check(warmUp, result: expected) {
                XCTAssertFalse(Thread.isMainThread)
                return (registryID, { side in
                    XCTAssertTrue(expected)
                    XCTAssertFalse(Thread.isMainThread)
                    XCTAssertEqual(side, GlassProgramWarmup.side)
                    return { program in
                        XCTAssertFalse(Thread.isMainThread)
                        XCTAssertEqual(program, bytes)
                        return true
                    }
                })
            }
        }
    }

    func testReportsMissingDevice() {
        check(LoomGlassWarmUp(), result: false) { nil }
    }

    func testDoesNotRetryAfterPreparationOrRendererFailure() {
        let warmUp = LoomGlassWarmUp()
        for (registryID, canPrepare) in [(UInt64(1), false), (2, true)] {
            check(warmUp, result: false) {
                (registryID, { _ in
                    guard canPrepare else { return nil }
                    return { _ in false }
                })
            }
            check(warmUp, result: false) {
                (registryID, { _ in
                    XCTFail("Повторная подготовка ресурсов")
                    return nil
                })
            }
        }
    }

    func testRejectsConcurrentRequestsWhileADeviceIsClaimed() {
        let warmUp = LoomGlassWarmUp()
        let preparing = expectation(description: "Подготовка ресурсов")
        let done = expectation(description: "Завершение первого прогрева")
        let release = DispatchSemaphore(value: 0)
        warmUp.start(target: {
            (1, { _ in
                preparing.fulfill()
                XCTAssertEqual(release.wait(timeout: .now() + 10), .success)
                return { _ in true }
            })
        }) { encoded in
            XCTAssertTrue(encoded)
            done.fulfill()
        }
        wait(for: [preparing], timeout: 5)

        let duplicates = expectation(description: "Завершение повторных запросов")
        duplicates.expectedFulfillmentCount = 8
        for _ in 0..<duplicates.expectedFulfillmentCount {
            warmUp.start(target: {
                (1, { _ in
                    XCTFail("Повторная подготовка ресурсов")
                    return nil
                })
            }) { encoded in
                XCTAssertFalse(encoded)
                duplicates.fulfill()
            }
        }
        wait(for: [duplicates], timeout: 5)
        release.signal()
        wait(for: [done], timeout: 5)
    }
}

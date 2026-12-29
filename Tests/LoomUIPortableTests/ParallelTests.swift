import XCTest
@testable import LoomUI

final class ParallelTests: XCTestCase {
    private let queue = DispatchQueue(label: "parallel", attributes: .concurrent)
    private let counts = [0, 1, 2, 9, 200]

    private func square(_ index: Int) -> Int? { index % 7 == 3 ? nil : index * index }

    func testResultsKeepTheirPlaces() {
        for count in counts {
            let expected = (0 ..< count).map(square)
            XCTAssertEqual(LoomParallel.map(count, square), expected)
            XCTAssertEqual(LoomParallel.mapOffMain(count, queue: queue, square), expected)
        }
    }

    func testNothingRunsOnTheMainThreadWhenItMustStayFree() {
        let lock = NSLock()
        for count in counts {
            var calls: [Bool] = []
            _ = LoomParallel.mapOffMain(count, queue: queue) { _ in
                lock.withLock { calls.append(Thread.isMainThread) }
            }
            XCTAssertEqual(calls, Array(repeating: false, count: count))
        }
    }
}

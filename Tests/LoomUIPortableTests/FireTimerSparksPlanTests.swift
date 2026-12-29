@testable import LoomCoreAnimation
import LoomGeometry
import XCTest

final class FireTimerSparksPlanTests: XCTestCase {
    func testOpacity() {
        let spark = LoomFireTimerSpark(position: .zero, velocity: .zero, birth: 0, lifetime: 2)
        XCTAssertEqual(spark.opacity(at: 0), 1, accuracy: 0.0001)
        XCTAssertEqual(spark.opacity(at: 1), 0.25, accuracy: 0.0001)
        XCTAssertEqual(spark.opacity(at: 3), 0, accuracy: 0.0001)
    }
}

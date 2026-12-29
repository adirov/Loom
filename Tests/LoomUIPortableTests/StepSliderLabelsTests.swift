@testable import LoomCore
import XCTest
@testable import LoomUI

final class StepSliderLabelsTests: XCTestCase {
    private let geometry = LoomStepSliderGeometry(size: CGSize(width: 400, height: 70), count: 4, insets: Insets(top: 12, leading: 14, bottom: 12, trailing: 14), titled: true, markerWidths: [], scale: 1)

    func testTheLensLiftsFromTheOldPlaceAndLandsOnTheThumb() {
        var state = LoomStepSliderState()
        _ = state.show(1, count: 4, changed: false, at: 0)
        let rest = state.lensPose(in: geometry, from: nil)
        XCTAssertEqual(rest, LoomThumbLensPose(start: geometry.thumbRect(at: 1), frame: geometry.thumbRect(at: 1), isLifted: false))
        XCTAssertEqual(rest.progress, 0)
        XCTAssertEqual(rest.thumbOpacity(covered: true), 1)

        let from = geometry.thumbRect(at: 1)
        XCTAssertEqual(state.press(at: CGPoint(x: geometry.center(3), y: 47), in: geometry, lifts: true, reduceMotion: false, time: 1), 1)
        let lifted = state.lensPose(in: geometry, from: from)
        XCTAssertEqual(lifted.start, from)
        XCTAssertEqual(lifted.frame, geometry.liftedRect(around: geometry.thumbRect(at: 3)))
        XCTAssertEqual(lifted.progress, 1)
        XCTAssertEqual(lifted.thumbOpacity(covered: true), 0)
        XCTAssertEqual(lifted.thumbOpacity(covered: false), 1)
    }
}

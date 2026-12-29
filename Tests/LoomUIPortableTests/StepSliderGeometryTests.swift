import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class StepSliderGeometryTests: XCTestCase {
    private func track(_ count: Int, titled: Bool = true, markers: [CGFloat] = [], width: CGFloat = 400, scale: CGFloat = 2, leading: CGFloat = 14, trailing: CGFloat = 14) -> LoomStepSliderGeometry {
        LoomStepSliderGeometry(size: CGSize(width: width, height: titled ? 70 : 40), count: count, insets: Insets(top: 12, leading: leading, bottom: 12, trailing: trailing), titled: titled, markerWidths: markers, scale: scale)
    }

    func testTitlesStayInsideTheTrackAndMakeRoomForImages() {
        let geometry = track(4, scale: 1)
        let size = CGSize(width: 40, height: 14)
        XCTAssertEqual(geometry.lineRect, CGRect(x: 30, y: 46, width: 339, height: 2))
        XCTAssertEqual(geometry.squareRect(1), CGRect(x: 138, y: 42, width: 10, height: 10))
        XCTAssertEqual(geometry.dotRect(0), CGRect(x: 28, y: 45, width: 4, height: 4))
        XCTAssertEqual((0..<4).map { geometry.titleRects($0, title: size, image: nil).title.minX }, [14, 123, 236, 346])
        let pictured = geometry.titleRects(1, title: size, image: CGSize(width: 12, height: 10))
        XCTAssertEqual(pictured.image, CGRect(x: 116, y: 13, width: 12, height: 10))
        XCTAssertEqual(pictured.title, CGRect(x: 130, y: 13, width: 40, height: 14))
        XCTAssertEqual(geometry.captionRect(size: size), CGRect(x: 180, y: 12, width: 40, height: 14))
        XCTAssertEqual(geometry.markerRect(0, size: size).minX, 14)
        XCTAssertEqual(geometry.markerRect(1, size: size).maxX, 386)
        XCTAssertEqual(geometry.remainder(after: 1), 226)
        XCTAssertEqual(geometry.remainder(after: 9), 0)
    }

    func testStepsAreReadFromTextAndRecords() {
        let options = LoomStepOption.read(.list([.string("1h"), .record(["title": .string("1d"), "image": .string("day")]), .record(["label": .string("1 week")])]))
        XCTAssertEqual(options.map(\.title), ["1h", "1d", ""])
        XCTAssertEqual(options.map(\.image), ["", "day", ""])
        XCTAssertEqual(options.map(\.label), ["1h", "1d", "1 week"])
        XCTAssertTrue(LoomStepOption.read(.null).isEmpty)
        XCTAssertEqual(LoomStepOption.markers(.list([.int(11), .double(15)])), [11, 15])
        XCTAssertEqual(LoomStepOption.markers(.list([.int(11)])), [])
        XCTAssertEqual(LoomStepOption.markers(.list([.int(11), .string("large")])), [])
    }

    func testTheThumbAndThePressAreaFollowTheLine() {
        let track = track(4)
        XCTAssertEqual(track.thumbRect(at: 0), CGRect(x: 14.5, y: 37, width: 32, height: 20))
        XCTAssertEqual(track.thumbRect(at: 1), CGRect(x: 127.5, y: 37, width: 32, height: 20))
        XCTAssertEqual(track.thumbRect(at: 3), CGRect(x: 353.5, y: 37, width: 32, height: 20))
        XCTAssertGreaterThanOrEqual(track.liftedRect(around: track.thumbRect(at: 0)).minX, 0)
        XCTAssertLessThanOrEqual(track.liftedRect(around: track.thumbRect(at: 3)).maxX, 400)
        XCTAssertEqual(track.liftedRect(around: track.thumbRect(at: 1)), CGRect(x: 120.5, y: 33, width: 46, height: 28))
        XCTAssertEqual(track.pressArea, CGRect(x: 10.5, y: 31, width: 379, height: 32))
        XCTAssertFalse(self.track(0).pressArea.contains(CGPoint(x: 14, y: 47)))
        XCTAssertEqual(track.position(atX: .nan), 0)
        XCTAssertEqual(track.position(atX: .infinity), 3)
        let unpadded = self.track(4, leading: 0, trailing: 0)
        XCTAssertGreaterThanOrEqual(unpadded.thumbRect(at: 0).minX, 0)
        XCTAssertLessThanOrEqual(unpadded.thumbRect(at: 3).maxX, 400)
    }

    func testMarkersInsetTheLine() {
        let track = track(3, titled: false, markers: [8, 11])
        XCTAssertEqual(track.lineRect, CGRect(x: 50, y: 19, width: 297, height: 2))
        XCTAssertEqual(track.per, 148.5)
        let first = track.markerRect(0, size: CGSize(width: 8, height: 14))
        let last = track.markerRect(1, size: CGSize(width: 11, height: 18))
        XCTAssertEqual(first, CGRect(x: 14, y: 13, width: 8, height: 14))
        XCTAssertEqual(last, CGRect(x: 375, y: 11, width: 11, height: 18))
        XCTAssertGreaterThan(track.liftedRect(around: track.thumbRect(at: 0)).minX, first.maxX)
        XCTAssertLessThan(track.liftedRect(around: track.thumbRect(at: 2)).maxX, last.minX)
    }

    func testUnevenPaddingEndsTheLineAndTheTitlesAtTheTrack() {
        let track = track(4, leading: 100, trailing: 0)
        XCTAssertEqual(track.lineRect, CGRect(x: 116.5, y: 46, width: 267, height: 2))
        XCTAssertEqual(track.lineEnd, 383.5)
        XCTAssertEqual(track.remainder(after: 3), 0)
        XCTAssertEqual(track.remainder(after: 0), 267)
        let size = CGSize(width: 40, height: 14)
        XCTAssertEqual((0..<4).map { track.titleRects($0, title: size, image: nil).title.minX }, [100, 185.5, 274.5, 360])
    }

    func testStepsStayOnPixels() {
        XCTAssertEqual([1, 2, 0, .nan].map { track(12, scale: $0).per }, [30, 30.5, 30, 30])
    }

    func testCrowdedStepsKeepTheTrackWithoutMarks() {
        let crowded = track(100_000)
        XCTAssertTrue(crowded.marks.isEmpty)
        XCTAssertEqual(crowded.position(atX: 370), 99_999, accuracy: 0.001)
        XCTAssertEqual(crowded.centerX(at: 99_999), 370, accuracy: 0.001)
        XCTAssertEqual(crowded.titleStride, 1177)
        XCTAssertEqual(track(4).marks, 0..<4)
        XCTAssertEqual(track(4).titleStride, 1)
        let narrow = track(5, width: 20)
        XCTAssertEqual(narrow.titleStride, 5)
        XCTAssertEqual(narrow.lineWidth, 0)
        XCTAssertTrue(narrow.marks.isEmpty)
        XCTAssertEqual(narrow.position(atX: 400), 0)
    }
}

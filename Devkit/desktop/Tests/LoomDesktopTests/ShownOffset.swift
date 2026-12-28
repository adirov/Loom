import Foundation
import XCTest
@testable import LoomCore
@testable import LoomRenderer

extension Screen {
    private func shownPlace(of element: Element) -> LoomRustPlace? {
        guard drawsRustPage, LoomLazyAnchor.isAttached(element, in: runtime) else { return nil }
        let place = hostedPage?.places(runtime).first { $0.element === element }?.place
        XCTAssertNotNil(place)
        return place
    }

    func shownOffset(of element: Element) -> CGPoint {
        shownPlace(of: element)?.offset ?? element.scrollOffset
    }

    func shownEnd(of element: Element) -> CGFloat {
        guard let place = shownPlace(of: element) else { return element.maxScrollOffset }
        return max(0, place.content.height - place.size.height)
    }

    func shownPull(of element: Element) -> CGFloat {
        shownPlace(of: element)?.pull ?? element.overscrollY
    }

    var glidesInRustPage: Bool {
        drawsRustPage && glideOwner.map { $0.kind == .page && $0.time != nil } == true
    }
}

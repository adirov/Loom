@testable import LoomCore
import XCTest

final class LayerOrderTests: XCTestCase {
    func testStacksGetALayerOnlyToPaintSomething() {
        func make(_ kind: NodeKind) -> Element {
            let element = Element(node: 0, kind: kind)
            element.rendered = true
            return element
        }

        let stacks: Set<NodeKind> = [.vstack, .hstack, .zstack, .list, .hlist, .grid, .wrap, .fits], never: Set<NodeKind> = [.spacer, .conditional, .forEach, .group, .bind]
        for kind in NodeKind.allCases {
            let plain = make(kind), painted = make(kind), clipped = make(kind)
            painted.updateStyle { $0.background = .token("paper") }
            clipped.updateStyle { $0.clip = true }
            XCTAssertEqual(plain.needsLayer, !stacks.contains(kind) && !never.contains(kind), "\(kind)")
            XCTAssertEqual(painted.needsLayer, !never.contains(kind), "\(kind)")
            XCTAssertEqual(clipped.needsLayer, !never.contains(kind), "\(kind)")
        }
    }
}

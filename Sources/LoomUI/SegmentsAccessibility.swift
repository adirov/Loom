import Foundation
import LoomCore

extension LoomView {
    func openSegmentMenu(_ element: Element, index: Int) -> Bool {
        guard let target = element.menuOwner, window != nil, let hit = rustPage?.segmentCenter(element, index: index) else { return false }
        return openMenu(target, at: hit.point, local: target === element ? hit.local : nil, segment: target === element ? index : -1)
    }
}

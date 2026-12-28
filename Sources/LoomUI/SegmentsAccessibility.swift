import Foundation
import LoomCore

extension SegmentsLayer {
    func accessibilityItems(view: LoomView, element: Element, parent: AnyObject) -> [LoomSegmentAccessibilityItem] {
        let options = LoomSegmentOption.read(element.style.steps), ids = Set(options.map(\.id))
        accessibilityTabs = accessibilityTabs.filter { ids.contains($0.key) }
        return options.map { option in
            let item = accessibilityTabs[option.id] ?? LoomSegmentAccessibilityItem(id: option.id)
            (item.view, item.element) = (view, element)
            item.setAccessibilityParent(parent); accessibilityTabs[option.id] = item
            return item
        }
    }
}

extension LoomView {
    func openSegmentMenu(_ element: Element, index: Int) -> Bool {
        guard let target = element.menuOwner, window != nil else { return false }
        if let hit = rustPage?.segmentCenter(element, index: index) { return openMenu(target, at: hit.point, local: target === element ? hit.local : nil, segment: target === element ? index : -1) }
        guard let layer = element.renderObject as? SegmentsLayer else { return false }
        let slots = layer.slotFrames
        guard slots.indices.contains(index) else { return false }
        return openMenu(target, at: content.convert(CGPoint(x: slots[index].midX, y: slots[index].midY), from: layer))
    }
}

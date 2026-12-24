import Foundation
import LoomCore

extension LoomView {
    func opensMenu(_ e: Element) -> Bool { e.style.onMenu != nil && !e.style.disabled }

    func menuTarget(_ e: Element) -> Element? { sequence(first: e, next: \.parent).first(where: opensMenu) }

    @discardableResult
    func openMenu(_ e: Element, event: LoomPlatformEvent) -> Bool {
        guard let action = e.style.onMenu, !(runtime.hasBusy && e.isInBusySubtree) else { return false }
        menuEvent = event
        defer { menuEvent = nil }
        runtime.perform(action: action, on: e, arguments: e.style.menuPoint ? menuPointArguments(e, at: convert(event.locationInWindow, from: nil)) : [])
        return true
    }

    func takesSecondaryPress(_ event: LoomPlatformEvent) -> Bool {
        releasePointerLock()
        let point = convert(event.locationInWindow, from: nil)
        return onHostSecondaryPointer?(event, point) == true || openContextMenu(event, at: point)
    }
}

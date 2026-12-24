import Foundation
import LoomCore

extension LoomView {
    func contextMenuElement(at point: CGPoint) -> Element? {
        guard let found = hitTextInteraction(at: point, matching: { self.opensMenu($0) || (self.textMenu != nil && self.textMenuKind($0) != nil) },
                                             whenOccluded: opensMenu)?.0 else { return nil }
        if opensMenu(found), found.style.yieldsToControls, controlAbove(found, at: point, scrollOnly: false) { return nil }
        return found
    }

    func preservesResponderForSelectionOnlyMenu(at point: CGPoint, passiveOnly: Bool = false) -> Bool {
        guard let selectionOnlyTextMenu, let element = contextMenuElement(at: point), element.style.onMenu == nil else { return false }
        if passiveOnly {
            guard element.kind == .text, !element.style.selectable, !element.style.disabled,
                  hit(runtime.root, point, { $0 === element || isInteractive($0) })?.0 === element else { return false }
        }
        return selectionOnlyTextMenu(element)
    }
}

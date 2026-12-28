import CLoomBridge
import Foundation
import LoomCore

extension LoomView {
    func textMenuKind(_ e: Element) -> LoomTextMenuKind? {
        LoomTextMenuKind.of(e) {
            TextSystem.hasMarkup(e) && (e.textLayout as? TextBox).map { !$0.links.isEmpty || $0.quotes.contains { $0.link != nil } } == true
        }
    }

    func contextMenuElement(at point: CGPoint) -> Element? {
        guard let found = hitTextInteraction(at: point, matching: { $0.opensMenu || (self.textMenu != nil && self.textMenuKind($0) != nil) },
                                             whenOccluded: \.opensMenu)?.0 else { return nil }
        if loomRustControls ? loom_text_menu_yields(found.opensMenu, found.style.yieldsToControls) : (found.opensMenu && found.style.yieldsToControls), controlAbove(found, at: point, scrollOnly: false) { return nil }
        return found
    }

    func preservesResponderForSelectionOnlyMenu(at point: CGPoint, passiveOnly: Bool = false) -> Bool {
        guard let selectionOnlyTextMenu, let element = contextMenuElement(at: point), element.style.onMenu == nil else { return false }
        if passiveOnly {
            let direct = hit(runtime.root, point, { $0 === element || isInteractive($0) })?.0 === element
            guard loomRustControls ? loom_text_menu_passive(element.kind == .text, element.style.selectable, element.style.disabled, direct)
                : (element.kind == .text && !element.style.selectable && !element.style.disabled && direct) else { return false }
        }
        return selectionOnlyTextMenu(element)
    }

    func openTextMenu(_ e: Element, event: LoomPlatformEvent, at p: CGPoint) -> Bool {
        guard textMenu != nil, textSelectionPermitted, let kind = textMenuKind(e), let box = textBox(e) else { return false }
        let local = textPoint(e, box, root: p)
        guard loomRustControls ? loom_selection_hit(local.x, local.y, box.size.width, box.size.height) : (local.x >= 0 && local.y >= 0 && local.x <= box.size.width && local.y <= box.size.height) else { return false }
        let link = box.linkHit(at: local).map { (target: $0.target, range: $0.range, header: $0.header) }
        return openTextMenu(e, kind, box.copied, link: link, event: event) { box.wordRange(at: local, nativeParagraph: $0) }
    }

    public func nativeParagraphWordRange(at point: CGPoint) -> NSRange? {
        guard textSelectionPermitted, usesNativeParagraphTextInteraction,
              let (_, box, local) = hitTextBox(at: point, matching: { !$0.style.disabled }), box.key.host != nil else { return nil }
        return box.wordRange(at: local, nativeParagraph: true)
    }
}

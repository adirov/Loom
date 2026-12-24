import Foundation
import LoomCore

extension LoomView {
    func textMenuKind(_ e: Element) -> LoomTextMenuKind? {
        guard e.kind == .text, !e.style.hidden else { return nil }
        if e.style.onLink != nil { return .anywhere }
        if TextSystem.hasMarkup(e), let box = e.textLayout as? TextBox, !box.links.isEmpty || box.quotes.contains(where: { $0.link != nil }) {
            var p = e.parent
            while let x = p {
                if x.style.onLink != nil { return .anywhere }
                p = x.parent
            }
        }
        return e.style.selectable ? .linksOrSelection : nil
    }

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

    func openTextMenu(_ e: Element, event: LoomPlatformEvent, at p: CGPoint) -> Bool {
        guard textMenu != nil, textSelectionPermitted, let kind = textMenuKind(e), let box = textBox(e) else { return false }
        let local = textPoint(e, box, root: p)
        guard local.x >= 0, local.y >= 0, local.x <= box.size.width, local.y <= box.size.height else { return false }
        let link = box.linkHit(at: local).map { (target: $0.target, range: $0.range, header: $0.header) }
        return openTextMenu(e, kind, box.copied, link: link, event: event) { box.wordRange(at: local, nativeParagraph: $0) }
    }

    public func nativeParagraphWordRange(at point: CGPoint) -> NSRange? {
        guard textSelectionPermitted, usesNativeParagraphTextInteraction,
              let (element, _) = hit(runtime.root, point, { $0.kind == .text && !$0.style.disabled }),
              let box = textBox(element), box.key.host != nil else { return nil }
        return box.wordRange(at: textPoint(element, box, root: point), nativeParagraph: true)
    }
}

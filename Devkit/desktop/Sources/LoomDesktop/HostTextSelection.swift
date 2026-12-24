import Foundation
import LoomCore

struct HostTextSelection {
    struct Shown {
        let selection: TextSelection
        let rects: [CGRect]
        let isRectangular: Bool
        let ink: Ink
    }

    let shown: () -> Shown?
    let press: (_ p: CGPoint, _ clicks: Int, _ extending: Bool, _ reachesText: Bool, _ control: () -> Element?) -> Bool
    let drag: (_ p: CGPoint, _ clicks: Int) -> Bool
    let release: (_ p: CGPoint, _ clicks: Int, _ extending: Bool, _ pressed: Element?) -> Bool
    let clear: () -> Void
    let covers: (CGPoint) -> Bool
    let offersCopy: () -> Bool
    let copy: ((String) -> Void) -> Bool
    let copyText: (String) -> Bool
    let offersMenu: (Element) -> Bool
    let openMenu: (Element, CGPoint) -> Bool
    let menuCopy: (Element, CGPoint) -> (text: String, isLink: Bool)?
}

#if os(Linux) || os(Windows)
import LoomUI

extension HostTextSelection {
    private final class Kept {
        var shown: (range: NSRange, string: NSString, selection: TextSelection)?

        func selection(_ next: LoomShownTextSelection) -> TextSelection {
            if let shown, shown.range == next.range, shown.string === next.string, shown.selection.element === next.element { return shown.selection }
            let head = next.string.substring(to: next.range.location).utf8.count
            let made = TextSelection(next.element, next.string as String, head..<(head + next.string.substring(with: next.range).utf8.count))
            shown = (next.range, next.string, made)
            return made
        }
    }

    init(_ view: LoomView) {
        let kept = Kept()
        self.init(
            shown: { [weak view] in
                guard let next = view?.shownTextSelection, let ink = Ink(next.color) else { return nil }
                return Shown(selection: kept.selection(next), rects: next.rects, isRectangular: next.isRectangular, ink: ink)
            },
            press: { [weak view] p, clicks, extending, reachesText, control in view?.pressText(at: p, clicks: clicks, extending: extending, reachesText: reachesText, control: control) == true },
            drag: { [weak view] p, clicks in view?.dragText(to: p, clicks: clicks) == true },
            release: { [weak view] p, clicks, extending, pressed in view?.releaseText(at: p, clicks: clicks, extending: extending, over: pressed) == true },
            clear: { [weak view] in view?.clearTextSelection() },
            covers: { [weak view] in view?.selectsText(at: $0) == true },
            offersCopy: { [weak view] in view?.offersTextCopy == true },
            copy: { [weak view] in view?.copyTextSelection(orElse: $0) == true },
            copyText: { [weak view] in view?.copyText?($0) == true },
            offersMenu: { [weak view] in view?.offersTextMenu($0) == true },
            openMenu: { [weak view] in view?.openTextMenu($0, at: $1) == true },
            menuCopy: { [weak view] in view?.textMenuCopy($0, at: $1) }
        )
    }
}

extension Screen {
    func text(of element: Element) -> LoomSurfaceText? {
        guard element.kind == .text, type.hosted(element) == nil else { return nil }
        let placed = type.placed(element), block = placed.block
        if let held = heldText, held.block === block, held.width == placed.width, held.origin == placed.origin { return held.text }
        let made = placed.surfaceText(of: element, type)
        heldText = made.map { (block, placed.width, placed.origin, $0) }
        return made
    }

    func element(at point: CGPoint, where match: (Element) -> Bool) -> Element? { hit(point, match)?.element }

    func point(_ point: CGPoint, in element: Element) -> CGPoint? { window(element).inverse?.apply(point) }

    func concealsText(at point: CGPoint) -> Bool? { spoiler(at: point) != nil }
}

private extension Typesetter.Placed {
    func surfaceText(of e: Element, _ type: Typesetter) -> LoomSurfaceText? {
        let text = text, layout = block.layout
        guard !text.isEmpty else { return nil }
        let size = CGSize(width: ceil(block.size.width), height: ceil(block.size.height))
        let shift = LoomSurfaceText.origin(of: size, in: e), dx = origin.x - shift.x, dy = origin.y - shift.y
        let lines = type.shapedLines(Typesetter.Key(e.style, content, width: width), of: layout)
        let origins = lines.indices.map { CGPoint(x: dx + CGFloat(block.lead($0, width: width, align: align)), y: dy + CGFloat(block.baselines[$0])) }
        let bytes = text.utf8, units = text.utf16
        func range(_ mark: Mark) -> NSRange {
            let start = bytes.index(bytes.startIndex, offsetBy: mark.start), end = bytes.index(bytes.startIndex, offsetBy: mark.end)
            return NSRange(location: units.distance(from: units.startIndex, to: start), length: units.distance(from: start, to: end))
        }
        var links: [(range: NSRange, target: String)] = []
        for mark in content.marks {
            guard let target = mark.link, mark.start < mark.end else { continue }
            let next = range(mark)
            if let last = links.last, NSMaxRange(last.range) == next.location, last.target == target {
                links[links.count - 1].range.length += next.length
            } else {
                links.append((next, target))
            }
        }
        return LoomHostTextLayout(lines: lines, origins: origins, size: size, lineHeight: lineHeight, string: text, paletteIdentity: 0, supported: true, links: links)
            .map { LoomSurfaceText($0, headers: headers.map { ($0.text, $0.target, $0.frame.offsetBy(dx: -shift.x, dy: -shift.y)) }) }
    }
}
#endif

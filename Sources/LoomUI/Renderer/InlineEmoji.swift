import Foundation
import LoomCore

struct InlineEmoji {
    typealias Item = (rect: CGRect, id: String, spoiler: Bool)

    struct Picture: Equatable {
        let id: UInt32
        let frame: CGRect
    }

    let block: TextBlock
    let pictures: [Int: Picture]
}

extension Typesetter.Placed {
    func forEachImage(_ marks: [Mark], concealed: Bool = false, draw: (String, CGRect, Mark) -> Void) {
        block.forEachImageRect(marks, concealed: concealed, origin: { CGPoint(x: block.lead($0, width: width, align: align), y: 0) }, draw: draw)
    }
}

extension Painter {
    func emoji(_ items: [InlineEmoji.Item], of e: Element, at origin: CGPoint, tint: Ink?) -> [InlineEmoji.Picture?] {
        guard !items.isEmpty, let pictures = mountEmoji?(items, e, origin, tint ?? state(of: e)?.tint) else { return [] }
        return pictures()
    }

    func emoji(in placed: Typesetter.Placed, of e: Element) -> InlineEmoji? {
        let marks = mountEmoji == nil ? [] : placed.content.marks.filter(\.isEmoji)
        guard !marks.isEmpty else { return nil }
        var items: [InlineEmoji.Item] = [], starts: [Int] = []
        placed.forEachImage(marks, concealed: true) { name, rect, mark in
            items.append((rect, name, mark.shown == 0))
            starts.append(mark.start)
        }
        let known = zip(starts, emoji(items, of: e, at: placed.origin, tint: nil)).compactMap { start, picture in picture.map { (start, $0) } }
        return InlineEmoji(block: placed.block, pictures: Dictionary(known, uniquingKeysWith: { $1 }))
    }

    func draw(_ emoji: InlineEmoji.Picture?, named name: String, of e: Element, _ c: Canvas, _ rect: CGRect) {
        if let emoji {
            if emoji.id != 0 { _ = c.image(emoji.id, emoji.frame, picture: emoji.frame, Radii(), time: time, tint: nil) }
        } else if name.contains(":"), images.holds(name) {
            draw(name, c, rect, Radii(), mode: "stretch", current: palette.ink(e.effectiveForeground, "text"), tint: nil)
        }
    }
}

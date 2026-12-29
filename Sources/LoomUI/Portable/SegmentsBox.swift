import Foundation
import LoomCore

final class SegmentsBox {
    typealias Key = LoomSegmentsLabels

    let key: Key
    let boxes: [TextBox]
    let sizes: [CGSize]

    init(key: Key, boxes: [TextBox]) {
        self.key = key
        self.boxes = boxes
        self.sizes = boxes.enumerated().map { index, box in
            LoomSegmentsGeometry.itemSize(text: box.size, iconCount: key.icons.indices.contains(index) ? key.icons[index].count : 0)
        }
    }

    func size(_ style: ElementStyle, maxWidth: CGFloat) -> CGSize? {
        LoomSegmentsGeometry.size(style, labelWidths: sizes.map(\.width), hasIcons: key.icons.contains { !$0.isEmpty }, maxWidth: maxWidth)
    }
}

extension TextSystem {
    func segmentsBox(_ e: Element) -> SegmentsBox {
        let key = SegmentsBox.Key(e, themed: theme.compactSegmentStyle)
        if let b = e.textLayout as? SegmentsBox, b.key == key { return b }
        let font = key.font(e.effectiveFont)
        let boxes = key.titles.map { box(for: TextKey(text: $0, font: font, lineLimit: 1, align: .start, strike: false, underline: false)) }
        let b = SegmentsBox(key: key, boxes: boxes)
        e.textLayout = b
        return b
    }
}

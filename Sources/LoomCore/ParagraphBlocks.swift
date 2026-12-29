import CLoomBridge
import Foundation

struct LoomParagraphBlocks {
    let items: [LoomLayoutBlock]

    init(_ blocks: [LoomParagraphBlock]) {
        items = blocks.map {
            LoomLayoutBlock(start: $0.range.location, length: $0.range.length, id: $0.id,
                            padding: $0.padding, trailing: $0.trailingInset, header: $0.headerSize.height,
                            headerWidth: $0.headerSize.width, measured: true)
        }
    }
}

struct BlockLayout {
    let options: LoomBlockOptions
    private let blocks: [LoomLayoutBlock]
    private(set) var flow: LoomBlockFlow
    private var boxes: [LoomBlockBackdrop] = []

    init(_ blocks: [LoomLayoutBlock], options: LoomBlockOptions) {
        self.blocks = blocks
        self.options = options
        flow = loom_block_begin(options, blocks, blocks.count)
    }

    mutating func advance(_ count: Int, width: CGFloat = 0, rtl: Bool = false) {
        guard loom_block_advance(&flow, options, blocks, blocks.count, count, width, rtl) else {
            flow.done = true
            return
        }
        if flow.merged { boxes.removeLast() }
        if flow.changed { boxes.append(flow.backdrop) }
    }

    var backgrounds: [LoomParagraphShape.Block] {
        boxes.map {
            let frame = CGRect(x: 0, y: $0.y, width: flow.boxWidth, height: $0.height)
            return .init(index: $0.index, firstLine: NSRange(location: $0.start, length: $0.length), frame: frame)
        }
    }
}

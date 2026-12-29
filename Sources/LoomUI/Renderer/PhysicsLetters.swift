#if !LOOM_ANDROID_DEMO
import CLoomBridge
import CLoomHost
import Foundation
import Loom2D
import LoomCore

struct WeakPhysicsLetters {
    weak var value: DesktopPhysicsLetters?
}

final class DesktopPhysicsLetters: LoomPhysicsLetters {
    static var maxLetters: Int { LoomTextPathLayout.maxPhysicsLetters }

    let frames: [CGRect]
    private var pieces: [LoomTextPiece]
    private var transforms: [P2LetterTransform]
    private weak var element: Element?
    private weak var type: Typesetter?
    private let block: TextBlock
    private let text: String
    private let align: Align
    private let width: Double
    private let origin: CGPoint
    private var ended = false
    private var onEnd: (() -> Void)?

    var isActive: Bool {
        guard !ended, let element, let type, element.kind == .text else { return false }
        let current = type.placed(element)
        return current.block === block && current.string == text && current.align == align && current.width == width && current.origin == origin
    }

    init?(element: Element, type: Typesetter, onEnd: (() -> Void)? = nil) {
        guard element.kind == .text else { return nil }
        let placed = type.placed(element), block = placed.block, string = placed.string
        var pieces: [LoomTextPiece] = [], frames: [CGRect] = [], overflowed = false
        placed.forEachLetterPiece(text: string, includeSpaces: false) { line, from, next, _, piece in
            overflowed = pieces.count >= Self.maxLetters
            guard !overflowed, piece.id != 0, piece.count > 0 else {
                if piece.id != 0 { loom_text_free(piece.id) }
                return !overflowed
            }
            let extent = block.extent(line, from..<next)
            let lead = block.lead(line, width: placed.width, align: placed.align)
            frames.append(loom_letter_frame(placed.origin.x, placed.origin.y, lead, block.baselines[line],
                                            extent.left, extent.right, block.ascent, block.descent).cgFrame)
            pieces.append(piece)
            return true
        }
        guard !overflowed, !pieces.isEmpty else {
            for piece in pieces { loom_text_free(piece.id) }
            return nil
        }
        self.element = element
        self.type = type
        self.block = block
        self.text = string
        self.align = placed.align
        self.width = placed.width
        self.origin = placed.origin
        self.pieces = pieces
        self.frames = frames
        self.transforms = Array(repeating: P2LetterTransform(dx: 0, dy: 0, cos: 1, sin: 0), count: pieces.count)
        self.onEnd = onEnd
    }

    deinit { end() }

    func setTransform(_ index: Int, _ transform: P2LetterTransform) {
        guard !ended, transforms.indices.contains(index) else { return }
        transforms[index] = transform
    }

    func end() {
        guard !ended else { return }
        ended = true
        for piece in pieces { loom_text_free(piece.id) }
        pieces = []
        transforms = []
        onEnd?()
        onEnd = nil
    }

    func draw(_ placed: Typesetter.Placed, _ c: Canvas, _ visible: Area) -> Bool {
        guard isActive else { return false }
        c.backgrounds(of: placed)
        for i in pieces.indices {
            let t = transforms[i]
            let pose = loom_letter_turn(LoomPaintBounds(frames[i]), t.dx, t.dy, t.cos, t.sin)
            c.drawTurnedPiece(pieces[i], of: placed, away: .translation(pose.x, pose.y),
                              turn: Affine(a: pose.a, b: pose.b, c: pose.c, d: pose.d),
                              back: .translation(pose.tx, pose.ty), visible: visible)
        }
        return true
    }
}
#endif

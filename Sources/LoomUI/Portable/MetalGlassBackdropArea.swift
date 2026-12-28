enum MetalGlassBackdropArea {
    static let margin = 64
    static let side = 8192

    static func contains(_ area: [Int], _ canvas: [Int]) -> Bool {
        canvas[0] >= area[0] && canvas[1] >= area[1] && canvas[0] + canvas[2] <= area[0] + area[2] && canvas[1] + canvas[3] <= area[1] + area[3]
    }

    static func grown(_ area: [Int], to canvas: [Int], within root: [Int], reaching: Bool = false) -> [Int] {
        var box = [min(area[0], canvas[0]), min(area[1], canvas[1]), max(area[0] + area[2], canvas[0] + canvas[2]), max(area[1] + area[3], canvas[1] + canvas[3])]
        if (box[2] - box[0]) * (box[3] - box[1]) > 4 * canvas[2] * canvas[3] {
            box = [canvas[0], canvas[1], canvas[0] + canvas[2], canvas[1] + canvas[3]]
        }
        let pad = max(margin, max(box[2] - box[0], box[3] - box[1]) / (reaching ? 1 : 4))
        let x = max(0, box[0] - pad), y = max(0, box[1] - pad)
        let grown = [x, y, min(root[0], box[2] + pad) - x, min(root[1], box[3] + pad) - y]
        return grown[2] <= side && grown[3] <= side && contains(grown, canvas) ? grown : canvas
    }
}

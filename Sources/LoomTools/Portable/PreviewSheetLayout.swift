import CLoomBridge
import Foundation

public struct PreviewSheetLayout {
    public struct Pixels: Equatable {
        public let width: Int
        public let height: Int
        public var count: Int { width * height }

        public init(width: Int, height: Int) {
            self.width = width
            self.height = height
        }
    }

    public static let pixelBudget = Int(loom_code_sheet_budget())

    public let width: Int
    public let height: Int
    private let grid: LoomCodeSheet
    private let cells: [LoomCodeCell]

    public init?(_ tiles: [Pixels]) {
        guard !tiles.isEmpty else { return nil }
        var cells = tiles.map { LoomCodeCell(width: Int64($0.width), height: Int64($0.height), label: .init(), picture: .init()) }
        let count = cells.count
        grid = loom_code_sheet(&cells, count)
        guard grid.width > 0 else { return nil }
        width = Int(grid.width)
        height = Int(grid.height)
        self.cells = cells
    }

    private func labelFrame(_ index: Int) -> LoomCodeFrame {
        cells.indices.contains(index) ? cells[index].label : loom_code_sheet_label(grid, index)
    }

    public func label(_ index: Int) -> CGRect {
        labelFrame(index).rect
    }

    public func picture(_ index: Int) -> CGRect {
        cells[index].picture.rect
    }

    public func topDownLabel(_ index: Int) -> CGRect {
        loom_code_sheet_flip(grid, labelFrame(index)).rect
    }

    public func topDownPicture(_ index: Int) -> CGRect {
        loom_code_sheet_flip(grid, cells[index].picture).rect
    }

    public static func fits(_ size: CGSize, scale: CGFloat, after tiles: [Pixels]) -> Bool {
        loom_code_sheet_fits(size.width, size.height, scale, Int64(tiles.reduce(0) { $0 + $1.count }))
    }
}

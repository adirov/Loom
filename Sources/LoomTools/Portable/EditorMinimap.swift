import CLoomBridge
import Foundation

enum EditorMinimap {
    static let defaultWidth = CGFloat(loom_code_map_width())

    enum Role: UInt8 {
        case normal, keyword, view, string, comment
    }

    struct Raster {
        private let text: String
        private let width: CGFloat
        private let info: LoomCodeMapInfo
        var lineCount: Int { info.lines }
        var logicalHeight: Int { info.height }
        var pixelWidth: Int { info.pixel_width }
        var pixelHeight: Int { info.pixel_height }
        var scaleX: CGFloat { info.scale_x }
        var scaleY: CGFloat { info.scale_y }

        init(text: String, boundsWidth: CGFloat) {
            self.text = text
            width = boundsWidth
            info = loom_code_map_info(text, text.utf8.count, boundsWidth)
        }

        func forEachRow(_ body: (CGRect, Role) -> Void) {
            var rows = [LoomCodeMapBar](repeating: LoomCodeMapBar(), count: lineCount)
            let count = loom_code_map_rows(text, text.utf8.count, width, &rows, lineCount)
            for row in rows.prefix(count) {
                body(row.frame.rect, Role(rawValue: row.role) ?? .normal)
            }
        }
    }

    struct Layout {
        private let layout: LoomCodeMapLayout
        var scaleY: CGFloat { layout.scale }
        var contentHeight: CGFloat { layout.content }

        init(renderedLines: Int, bounds: CGSize) {
            layout = loom_code_map_layout(max(0, renderedLines), bounds.width, bounds.height)
        }

        func diagnosticRect(line: Int) -> CGRect? {
            guard line > 0 else { return nil }
            return loom_code_map_diagnostic(layout, line).rect
        }

        func sliderRect(documentHeight: CGFloat, visible: CGRect) -> CGRect {
            let frame = LoomCodeFrame(x: visible.minX, y: visible.minY, width: visible.width, height: visible.height)
            return loom_code_map_slider(layout, documentHeight, frame).rect
        }

        func scrollOffset(pointY: CGFloat, documentHeight: CGFloat, visibleHeight: CGFloat) -> CGFloat {
            loom_code_map_offset(layout, pointY, documentHeight, visibleHeight)
        }
    }
}

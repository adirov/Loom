import Foundation

struct InlineAttachmentBox: Equatable {
    let size: CGSize
    let baselineOffset: CGFloat

    var bounds: CGRect { CGRect(x: 0, y: -baselineOffset, width: size.width, height: size.height) }
    var baseline: CGPoint { CGPoint(x: 0, y: -baselineOffset) }

    func frame(line: CGRect, glyph: CGPoint, inset: CGFloat, top: CGFloat) -> CGRect {
        CGRect(x: line.minX + glyph.x + inset, y: line.minY + glyph.y - size.height + top, width: size.width, height: size.height)
    }
}

struct InlineAttachmentRun {
    let range: NSRange
    let text: String

    static func replacing(_ runs: [InlineAttachmentRun], from start: Int, _ replace: (NSRange, String) -> Void) {
        for run in runs.reversed() {
            replace(NSRange(location: run.range.location - start, length: run.range.length), String(repeating: run.text, count: run.range.length))
        }
    }

    static func plain(_ text: String, in range: NSRange, _ runs: [InlineAttachmentRun]) -> String {
        let result = NSMutableString(string: (text as NSString).substring(with: range))
        replacing(runs, from: range.location) { result.replaceExactly(in: $0, with: $1) }
        return result as String
    }
}

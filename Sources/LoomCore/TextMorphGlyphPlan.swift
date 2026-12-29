import Foundation

package enum TextMorphTiming {
    package static let easeTiming = LoomTiming.bezier(0.22, 1, 0.36, 1)
}

package struct TextMorphGlyph: Equatable {
    package let location: Int
    package let line: Int
    package let ink: CGPoint
    package let frame: CGRect
    package let cell: CGRect
    package let style: Int

    package init(location: Int, line: Int, ink: CGPoint, frame: CGRect, cell: CGRect, style: Int) {
        self.location = location
        self.line = line
        self.ink = ink
        self.frame = frame
        self.cell = cell
        self.style = style
    }
}

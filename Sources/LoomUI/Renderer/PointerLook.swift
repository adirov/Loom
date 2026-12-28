import Foundation
import LoomCore

struct PointerLook: Equatable {
    var bar: ObjectIdentifier?
    var colored: ObjectIdentifier?
    var content: ObjectIdentifier?
    var chart: ObjectIdentifier?
    var chartPoint: CGPoint?
    var tilt: CGPoint?
    var tooltip: CGPoint?
    var tooltipText: String?

    init(_ painter: Painter, at point: CGPoint?, tooltip: (text: String, at: CGPoint)?) {
        bar = painter.bar.shown.map(ObjectIdentifier.init)
        colored = painter.hoverColored.map(ObjectIdentifier.init)
        content = painter.hoverContent.map(ObjectIdentifier.init)
        if let e = painter.hoveredChart { (chart, chartPoint) = (ObjectIdentifier(e), painter.chartPointer) }
        tilt = painter.tilts.isEmpty || painter.tilts.isFrozen || painter.tilts.isSuspended ? nil : point
        self.tooltip = tooltip?.at
        tooltipText = tooltip?.text
    }
}

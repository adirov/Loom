import Foundation
import LoomCore

extension CALayer: InspectionOutlineLayer {}

extension LoomView {
    @_spi(LoomTools) public static func withSoftwareSnapshot<T>(_ body: () throws -> T) rethrows -> T {
        #if !LOOM_NO_SWIFT_ENGINE
        let playback = (LoomSampledKeyframes.enabled, PieChartLayer.reduceMotion)
        (LoomSampledKeyframes.enabled, PieChartLayer.reduceMotion) = (false, { true })
        defer { (LoomSampledKeyframes.enabled, PieChartLayer.reduceMotion) = playback }
        #endif
        let glass = (LoomGlassTemplates.available, LoomGlassTemplates.cache, LoomMetalGlass.stills)
        let segmentsLens = LoomSegmentsLens.enabled
        (LoomGlassTemplates.available, LoomGlassTemplates.cache, LoomMetalGlass.stills) = (false, [:], true)
        LoomSegmentsLens.enabled = { false }
        defer {
            (LoomGlassTemplates.available, LoomGlassTemplates.cache, LoomMetalGlass.stills) = glass
            LoomSegmentsLens.enabled = segmentsLens
        }
        return try body()
    }

    func drawInspectionOutlines(_ groups: [RenderedInspection.Group]) {
        let host = content.sublayers?.first { $0.name == "loom.inspect" } ?? CALayer()
        if host.superlayer == nil {
            host.name = "loom.inspect"
            host.zPosition = 2000
            content.addSublayer(host)
        }
        LoomLayerTransaction.still {
            host.frame = content.bounds
            RenderedInspection.outline(groups, layers: host.sublayers ?? [], frame: renderedFrame) {
                let layer = CALayer()
                layer.borderWidth = 1
                host.addSublayer(layer)
                return layer
            }
        }
    }
}


extension LoomView {
    @_spi(LoomTools) public func automationSelect(_ element: Element, index: Int) -> Bool {
        guard AutomationActionPolicy.canSelect(isSegments: element.kind == .segments, disabled: element.style.disabled, busy: isBusy(element)) else { return false }
        let count = LoomSegmentOption.read(element.style.steps).count
        pickSegment(element, index, changed: index != LoomSegmentSelection.index(of: element.style.value, count: count, overlapping: element.style.overlapping))
        return true
    }

    @_spi(LoomTools) public func automationMove(_ element: Element, to index: Int) -> String? {
        let row = element.reorderableRow
        let from = row.flatMap { $0.loop.reorderIndex(of: $0.row) }
        let range: ClosedRange<Int>? = if let row, let from { moveRange(row.loop, around: from) } else { nil }
        switch AutomationActionPolicy.moveDecision(reordering: reorder != nil, busy: isBusy(element), hasRow: row != nil, from: from, range: range, index: index) {
        case let .failure(message): return message
        case .noChange: return nil
        case .proceed: break
        }
        guard let row, let from else { return nil }
        let forEach = row.loop
        guard runtime.moveRow(forEach, from: from, to: index) else { return "the loop refused the move" }
        updateForReorder(animation: 0, curve: nil)
        runtime.performMove(forEach, from: from, to: index)
        return nil
    }

    @_spi(LoomTools) public func automationPinShift(_ element: Element) -> CGFloat {
        var shifts: [CGFloat] = []
        var child = element
        var parent = element.parent
        while let x = parent {
            if let shift = x.pinnedShift(of: child) { shifts.append(shift) }
            child = x
            parent = x.parent
        }
        return AutomationActionPolicy.pinShift(shifts)
    }

    @_spi(LoomTools) public func developerTapTarget(at point: CGPoint) -> Element? {
        hit(runtime.root, point) { !($0.style.id.isEmpty || $0.style.secure) && self.isInteractive($0) }?.0
    }

    @_spi(LoomTools) public func automationLayerCounts() -> (layers: Int, flat: Int) {
        func count(_ layer: CALayer) -> (Int, Int) {
            (layer.sublayers ?? []).reduce((1, layer is FlatLayer ? 1 : 0)) { sum, layer in
                let child = count(layer)
                return (sum.0 + child.0, sum.1 + child.1)
            }
        }
        return count(content)
    }
}

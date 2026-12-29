import Foundation

public protocol ChartDisplaying: AnyObject {
    func showPie(_ zoom: ChartPieZoom?)
    func applyInteractiveRange(_ range: ClosedRange<Double>, dragging: Bool)
    func applyInteractiveVisible(_ ids: [String])
}

public protocol ChartPreviewDisplaying: AnyObject {
    var isPieZoomed: Bool { get }
    func showPie(_ zoom: ChartPieZoom?)
    func applyInteractiveVisible(_ ids: [String])
}

public struct ChartCard<Chart: ChartDisplaying, Preview: ChartPreviewDisplaying> {
    private(set) var chart: Chart?
    private(set) var preview: Preview?
    private var chartElement: Element?

    public init(around element: Element, chart: (Element) -> Chart?, preview: (Element) -> Preview?) {
        element.layoutParent?.children.forEach { find(in: $0, chart, preview) }
    }

    private mutating func find(in node: Element, _ makeChart: (Element) -> Chart?, _ makePreview: (Element) -> Preview?) {
        if node.kind.isTransparent {
            node.children.forEach { find(in: $0, makeChart, makePreview) }
        } else if node.kind == .chart, chart == nil {
            chart = makeChart(node)
            chartElement = chart.map { _ in node }
        } else if node.kind == .chartPreview, preview == nil {
            preview = makePreview(node)
        }
    }

    public func show(_ click: ChartClick, on clicked: Chart) {
        let zoom: ChartPieZoom?
        switch click {
        case .closePie: zoom = nil
        case let .openPie(opened): zoom = opened
        case .none, .zoom, .zoomOut: return
        }
        clicked.showPie(zoom)
        preview?.showPie(zoom)
    }

    public func choose(_ range: ClosedRange<Double>, in element: Element, on strip: Preview?, dragging: Bool, runtime: LoomRustSession) {
        let showsPie = strip?.isPieZoomed == true
        let choice = ChartChoice.range(in: element, chart: chartElement, showsPie: showsPie)
        if choice.movesSiblings { chart?.applyInteractiveRange(range, dragging: dragging && !showsPie) }
        if choice.isReported { runtime.writeChartRange(element, range) }
    }

    public func choose(_ ids: [String], in legend: Element, runtime: LoomRustSession) {
        let choice = ChartChoice.series(in: legend)
        if choice.isReported { runtime.writeChartVisible(legend, ids) }
        guard choice.movesSiblings else { return }
        chart?.applyInteractiveVisible(ids)
        preview?.applyInteractiveVisible(ids)
    }
}

extension LoomRustSession {
    public func performChartClick(_ click: ChartClick, on element: Element) {
        switch click {
        case let .zoom(x, index): performChartZoom(element, x: x, index: index)
        case .zoomOut: performChartZoomOut(element)
        case .none, .closePie, .openPie: break
        }
    }
}

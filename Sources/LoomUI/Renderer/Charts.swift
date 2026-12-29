import CLoomHost
import Foundation
import LoomCore

typealias ChartShape = ChartSeriesPath<ChartTrace>
typealias ChartShapes = ChartPlotLayout<ChartTraces>

enum ChartTrace: Equatable {
    case line([CGPoint])
    case polygon([CGPoint])
    case bars([CGRect])
}

enum ChartTraces: ChartPathBuilder {
    static func polyline(_ points: [CGPoint], closed: Bool) -> ChartTrace { closed ? .polygon(points) : .line(points) }
    static func outline(_ line: ChartTrace, step: Bool) -> ChartTrace { line }
    static func underlay(_ line: ChartTrace, end: CGPoint, start: CGPoint) -> ChartTrace? {
        guard case let .line(points) = line else { return nil }
        return .polygon(points + [end, start])
    }
    static func rectangles(_ rects: [CGRect]) -> ChartTrace { .bars(rects) }
    static func rectangle(_ rect: CGRect) -> ChartTrace { .bars([rect]) }
}

struct ChartSteps {
    static let move: UInt8 = 0, line: UInt8 = 1, close: UInt8 = 4
    private(set) var verbs: [UInt8] = []
    private(set) var points: [Float] = []

    init(_ trace: ChartTrace, _ t: Affine) {
        func add(_ verb: UInt8, _ x: CGFloat, _ y: CGFloat) {
            let p = t.apply(Double(x), Double(y)), x = Float(p.x), y = Float(p.y)
            verbs.append(verb)
            points.append(x.isFinite ? x : 0)
            points.append(y.isFinite ? y : 0)
        }
        switch trace {
        case let .line(corners), let .polygon(corners):
            verbs.reserveCapacity(corners.count + 1)
            points.reserveCapacity(corners.count * 2)
            for (i, p) in corners.enumerated() { add(i == 0 ? Self.move : Self.line, p.x, p.y) }
            if case .polygon = trace { verbs.append(Self.close) }
        case let .bars(rects):
            verbs.reserveCapacity(rects.count * 5)
            points.reserveCapacity(rects.count * 8)
            for r in rects {
                add(Self.move, r.minX, r.minY)
                add(Self.line, r.maxX, r.minY)
                add(Self.line, r.maxX, r.maxY)
                add(Self.line, r.minX, r.maxY)
                verbs.append(Self.close)
            }
        }
    }

    func send() {
        #if LOOM_ANDROID_DEMO
        var at = 0
        for verb in verbs {
            if verb == Self.close { loom_path_close(); continue }
            (verb == Self.move ? loom_path_move : loom_path_line)(points[at], points[at + 1])
            at += 2
        }
        #else
        loom_path_trace_part(verbs, 0, verbs.count, points, 0, points.count, LoomPathPlace(a: 1, b: 0, c: 0, d: 1, tx: 0, ty: 0))
        #endif
    }
}

final class ChartOutline {
    let trace: ChartTrace
    let type: ChartType
    let place: Affine
    private(set) var kept: UInt64 = 0
    private(set) lazy var top: CGFloat? = {
        guard case let .polygon(points) = trace else { return nil }
        return points.lazy.map(\.y).min()
    }()

    init(_ trace: ChartTrace, _ type: ChartType, at place: Affine) {
        (self.trace, self.type, self.place) = (trace, type, place)
    }

    func draw(_ color: UInt32, _ paint: () -> Void) {
        if kept == 0, loom_path_again(0, color) { return }
        kept = TracedPath.draw(kept, color) {
            ChartSteps(trace, place).send()
            paint()
        }
    }
}

final class ChartOutlines {
    private(set) var known: [Int: ChartOutline] = [:]

    func outline(_ part: Int, _ trace: ChartTrace, _ type: ChartType, at place: Affine) -> ChartOutline {
        if let made = known[part], made.type == type, made.place == place, made.trace == trace { return made }
        let made = ChartOutline(trace, type, at: place)
        known[part] = made
        return made
    }
}

struct ChartPlot {
    struct Key: Equatable {
        let size: CGSize
        let scale: CGFloat
        let type: ChartType
        let range: ClosedRange<Double>
        let weights: [Double]
        let left: ClosedRange<Double>
        let right: ClosedRange<Double>?
        let mask: [Bool]
        let options: ChartOptions
    }

    let area: CGRect
    let plane: ChartPlotInput
    private let layout = ChartShapes()
    private let shapes: [ChartShape]
    let slices: [ChartPieSlice]
    let leftTicks: [ChartYTick]
    let rightTicks: [ChartYTick]
    var xTicks: [ChartXTick] = []
    let title: String

    init(_ state: ChartInteractionState, scale: CGFloat, size: CGSize) {
        let options = state.options, data = state.data, type = state.type, viewport = state.viewport
        area = ChartHoverState.plotRect(in: CGRect(origin: .zero, size: size), header: options.header)
        title = ChartHeaderLayout(options: options).title(data: data, range: viewport.range, type: type, pieDay: state.pieZoom.map { $0.data.x[$0.selectedIndex] })
        leftTicks = viewport.leftTicks
        rightTicks = viewport.rightTicks
        plane = ChartPlotInput(data: data, type: type, size: area.size, scale: scale, range: viewport.range, left: viewport.left, right: viewport.right, weights: state.motion.weights)
        slices = state.pieSlices
        shapes = data.isEmpty || type == .pie ? [] : layout.makePaths(plane)
    }

    func shapes(hovered: Int?) -> [ChartShape] {
        guard let hovered, plane.type.isBar else { return shapes }
        return layout.makePaths(plane.highlighting(hovered))
    }
}

final class ChartState: ChartDisplaying {
    private var interaction = ChartInteractionState()
    var data: ChartData { interaction.data }
    var options: ChartOptions { interaction.options }
    var mask: [Bool] { interaction.visibleMask }
    var zoom: ChartPieZoom? { interaction.pieZoom }
    var motion: ChartMotion { interaction.motion }
    private(set) var isMoving = false
    var tooltip: CGRect?
    var reducesMotion = false {
        didSet { if oldValue != reducesMotion { needsAim = true } }
    }
    var scale: CGFloat = 2
    var zoomOut = CGRect.zero
    private let cache = ChartDataCache(includeValues: true)
    private var needsAim = true
    private var drawn: (key: ChartPlot.Key, plot: ChartPlot)?
    private(set) var outlines = ChartOutlines()
    private var labels = ChartXLabels()
    private var jumps = false
    private var stepped = 0.0
    private var leaving: (state: ChartState, fade: ChartFade)?

    static func of(_ e: Element) -> ChartState { of(e, reducesMotion: nil) }

    static func of(_ e: Element, reducesMotion: Bool?) -> ChartState {
        let state = e.drawn(by: ChartState())
        if let reducesMotion { state.reducesMotion = reducesMotion }
        state.sync(e)
        return state
    }

    var shownType: ChartType { interaction.type }
    var isZoomed: Bool { interaction.isZoomed }
    var range: ClosedRange<Double> { interaction.targetRange }
    var shownRange: ClosedRange<Double> { interaction.range }
    private var animates: Bool { interaction.animates(reduceMotion: reducesMotion) }

    private func sync(_ e: Element) {
        let s = e.style
        let (data, type, options) = cache.resolve(s)
        guard !interaction.matches(data: data, type: type, options: options, range: s.chartRange, visible: s.chartVisible) else { return }
        let change = interaction.prepare(data: data, type: type, options: options, reduceMotion: reducesMotion)
        if change.reveal { leave(for: options) }
        if change.changedData {
            _ = interaction.clearHover()
            outlines = ChartOutlines()
            drawn = nil
        }
        interaction.configure(change, data: data, type: type, options: options, range: s.chartRange, visible: s.chartVisible)
        needsAim = true
    }

    func applyInteractiveRange(_ range: ClosedRange<Double>, dragging: Bool) {
        guard let change = interaction.select(range, dragging: dragging, reduceMotion: reducesMotion) else { return }
        if change.clearHover { _ = interaction.clearHover() }
        jumps = !change.animate
        needsAim = true
    }

    func applyInteractiveVisible(_ ids: [String]) {
        interaction.pick(ids)
        needsAim = true
    }

    func showPie(_ zoom: ChartPieZoom?) {
        leave(for: options)
        interaction.showPie(zoom)
        needsAim = true
        drawn = nil
    }

    private func leave(for options: ChartOptions) {
        guard ChartFade.runs(options, reduceMotion: reducesMotion) else { return }
        let picture = ChartState()
        picture.interaction = interaction
        _ = picture.interaction.clearHover()
        picture.needsAim = needsAim
        picture.drawn = drawn
        leaving = (picture, ChartFade())
    }

    func fading(at time: Double, still: Bool) -> (picture: ChartState, progress: Double)? {
        guard leaving != nil, ChartFade.runs(options, reduceMotion: still), let progress = leaving?.fade.progress(at: time), let picture = leaving?.state else {
            leaving = nil
            return nil
        }
        return (picture, progress)
    }

    func plot(_ size: CGSize) -> ChartPlot {
        aim(ChartHoverState.plotRect(in: CGRect(origin: .zero, size: size), header: options.header).height)
        let key = ChartPlot.Key(size: size, scale: scale, type: shownType, range: shownRange, weights: motion.weights, left: motion.left, right: motion.right, mask: mask, options: options)
        if let drawn, drawn.key == key { return drawn.plot }
        if shownType == .pie { _ = interaction.cutPie() } else { interaction.dropPie() }
        var plot = ChartPlot(interaction, scale: scale, size: size)
        if shownType != .pie {
            plot.xTicks = labels.ticks(x: data.x, plotWidth: plot.area.width, sideInset: plot.area.minX, xFormat: options.xFormat,
                                       stepInterval: data.stepInterval, range: plot.plane.range, type: shownType)
        }
        drawn = (key, plot)
        interaction.markRendered()
        return plot
    }

    private func aim(_ height: CGFloat) {
        guard needsAim || interaction.scaleHeight != height else { return }
        let animate = !jumps && interaction.scaleHeight == height && animates
        _ = interaction.aim(plotHeight: height, animate: animate)
        jumps = false
        needsAim = false
    }

    func frame(_ size: CGSize, at time: Double) -> ChartPlot {
        _ = plot(size)
        if isMoving { interaction.advance(by: time - stepped) }
        stepped = time
        return plot(size)
    }

    func follow(_ point: CGPoint?, in area: CGRect) -> ChartHoverOverlay? {
        if point != interaction.restsAt { hover(at: point, in: area) } else { _ = interaction.lookAgain(plotRect: area, presentedRange: nil) }
        if !animates { interaction.settle() }
        isMoving = interaction.isMoving
        return interaction.pointer.isOnChart ? interaction.overlay(plotRect: area) : nil
    }

    func hover(at point: CGPoint?, in area: CGRect) {
        _ = interaction.hover(at: point, plotRect: area, presentedRange: nil)
    }

    func click(at point: CGPoint, in size: CGSize) -> ChartClick {
        ChartPointerState.click(at: point, zoomOutButton: zoomOut, options: options, showsPie: zoom != nil, tooltipFrame: tooltip, data: data, type: shownType) { refreshes in
            if refreshes { hover(at: point, in: plot(size).area) }
            return interaction.pointer.index
        }
    }
}

final class ChartPreview: ChartPreviewDisplaying {
    var state = ChartPreviewState()
    var scale: CGFloat = 2
    private(set) var outlines = ChartOutlines()
    private let cache = ChartDataCache(includeValues: true)
    private var key: ChartPreviewPlotKey<Bool>?
    private var small: (plane: ChartPlotInput, shapes: [ChartShape])?

    static func of(_ e: Element) -> ChartPreview {
        let preview = e.drawn(by: ChartPreview())
        preview.sync(e)
        return preview
    }

    static func area(_ size: CGSize) -> CGRect { ChartPreviewLayout.previewRect(in: CGRect(origin: .zero, size: size)) }

    private func sync(_ e: Element) {
        let s = e.style
        let (data, type, options) = cache.resolve(s)
        guard !state.matches(data: data, type: type, options: options, range: s.chartRange, visible: s.chartVisible) else { return }
        guard state.configure(data: data, type: type, options: options, range: s.chartRange, visible: s.chartVisible) else { return }
        outlines = ChartOutlines()
        key = nil
    }

    var isPieZoomed: Bool { state.isPieZoomed }

    func applyInteractiveVisible(_ ids: [String]) { state.applyInteractiveVisible(ids) }

    func showPie(_ zoom: ChartPieZoom?) {
        state.showPie(zoom)
        key = nil
    }

    func miniature(_ size: CGSize) -> (plane: ChartPlotInput, shapes: [ChartShape])? {
        switch state.plotStep(replacing: &key, size: size, scale: scale, space: false, themeIdentity: 0) {
        case .keep: break
        case .clear: small = nil
        case let .draw(input): small = (input, ChartShapes().makePaths(input))
        }
        return small
    }
}

extension ChartCard where Chart == ChartState, Preview == ChartPreview {
    init(around element: Element) { self.init(around: element, chart: ChartState.of, preview: ChartPreview.of) }
}

struct ChartLegendTarget: ChartLegendPressTarget {
    let legend: ChartLegend
    let frames: [CGRect]

    var series: [ChartSeries] { legend.state.series }

    func hitChip(at point: CGPoint) -> Int? { ChartLegendLayout.hit(at: point, frames: frames) }
    func toggle(index: Int) -> [String]? { legend.state.change(index, solo: false, display: legend) }
    func solo(index: Int) -> [String]? { legend.state.change(index, solo: true, display: legend) }
}

final class ChartLegend: ChartLegendDisplaying {
    let state = ChartLegendState()
    private var given: (series: Value, visible: Value, options: Value)?
    private var shaking: (index: Int, start: Double?)?

    static func of(_ e: Element) -> ChartLegend {
        let legend = e.drawn(by: ChartLegend())
        legend.sync(e.style)
        return legend
    }

    private func sync(_ s: ElementStyle) {
        if let given, given == (s.series, s.chartVisible, s.chartOptions) { return }
        given = (s.series, s.chartVisible, s.chartOptions)
        state.configure(series: s.series, visible: s.chartVisible, options: s.chartOptions)
    }

    func frames(_ type: Typesetter, width: CGFloat) -> [CGRect] {
        guard state.series.count > 1, width > 1 else { return [] }
        return type.chips(state.series.map(\.name), width: width).frames
    }

    func renderLegend() { loom_host_redraw() }

    func shakeChip(at index: Int) {
        shaking = (index, nil)
        loom_host_redraw()
    }

    var isShaking: Bool { shaking != nil }

    func shift(_ index: Int, at time: Double) -> CGFloat {
        guard let shaking, shaking.index == index else { return 0 }
        let start = shaking.start ?? time, values = ChartLegendChip.shakeOffsets
        let place = (time - start) / ChartLegendChip.shakeDuration * Double(values.count - 1), step = Int(place)
        guard step < values.count - 1 else {
            self.shaking = nil
            return 0
        }
        self.shaking = (index, start)
        return CGFloat(values[step] + (values[step + 1] - values[step]) * (place - Double(step)))
    }
}

extension Typesetter {
    static let chip = Face(family: Palette.system, size: Double(ChartLegendChip.fontSize), weight: Palette.weight("medium"))

    func chips(_ titles: [String], width: CGFloat) -> (frames: [CGRect], height: CGFloat) {
        ChartLegendLayout.frames(width: width, titles: titles) { line($0, Self.chip, Ink(0, 0, 0)).size.width }
    }

    func measureChart(_ e: Element, width: CGFloat) -> CGSize? {
        func measure(_ title: String) -> CGFloat { line(title, Self.chip, Ink(0, 0, 0)).size.width }
        if e.kind == .chartLegend { return ChartLegendState.measure(series: e.style.series, maxWidth: width, textWidth: measure) }
        return ChartLegendState.measureChart(options: e.style.chartOptions, maxWidth: width, textWidth: measure)
    }
}

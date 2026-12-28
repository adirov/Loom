import Foundation
import LoomCore
import LoomCoreAnimationCA

final class ChartLayer: LoomLayer, ChartDisplaying {
    private final class HeaderLayer: CALayer {
        var layoutTitle: (() -> Void)?

        override func layoutSublayers() {
            super.layoutSublayers()
            let layoutTitle = self.layoutTitle
            self.layoutTitle = nil
            layoutTitle?()
        }
    }

    private static let plotQueue = DispatchQueue(label: "loom.chart-plot", qos: .userInteractive, autoreleaseFrequency: .workItem)

    private let dataCache = ChartDataCache()
    weak var chartRenderer: Renderer?
    private var state = ChartInteractionState()
    var data: ChartData { state.data }
    var options: ChartOptions { state.options }
    private(set) var palette = ChartPalette(theme: .light)
    private var theme: LoomTheme = .light
    weak var frameDriver: LoomFrameDriver?
    private var visibleMask: [Bool] { state.visibleMask }
    private var pieZoom: ChartPieZoom? { state.pieZoom }
    var hoveredIndex: Int? { state.pointer.index }
    var hoveredPieSlice: Int? { state.pointer.pieSlice }
    private var cachedPieSlices: [ChartPieSlice] { state.pieSlices }
    private var zoomOutButtonFrame: CGRect = .zero

    private var motion: ChartMotion { state.motion }
    private let clock = ChartMotionClock()

    private let headerLayer = HeaderLayer()
    private var titleLayer: CALayer?
    private var titleLaidOut = false
    private var zoomOutLayers: (button: CALayer, label: CALayer)?
    private let axesLayer = LoomActionlessDelegate.layer()
    private let baselineLayer = LoomActionlessDelegate.layer()
    private var gridLayers: [CALayer] = []
    private var leftTickLayers: [CALayer] = []
    private var rightTickLayers: [CALayer] = []
    private var xTickLayers: [CALayer] = []
    private var axes = ChartAxesState<CGColorSpace, (image: CGImage, size: CGSize)>()
    private let plotLayer = LoomActionlessDelegate.layer()
    private var seriesShapes: [CAShapeLayer] = []
    private var areaGradients: [CAGradientLayer] = []
    private var areaMasks: [CAShapeLayer] = []
    private var highlights: [CAShapeLayer] = []
    private var pieLabelLayers: [CALayer] = []
    private var overlayLayer: CALayer?
    private var hoverLineLayer: CALayer?
    private var bulletLayers: [CAShapeLayer] = []
    private var tooltipLayer: CALayer?
    private var skeletonLayer: ChartSkeletonLayer?
    private var errorLayer: CALayer?

    private lazy var plot = ChartPlotRenderer<CoreGraphicsChartPaths>(queue: ChartLayer.plotQueue) { [weak self] paths, request in
        self?.presentLatePlot(paths, request: request)
    }
    private var seriesColors: [CGColor] = []

    private var viewport: ChartPlotViewport { state.viewport }
    private var lastTooltipKey: TooltipKey<CGColorSpace>?
    private(set) var plotRedraws = 0
    var axesRedraws: Int { axes.redraws }

    override func commonInit() {
        super.commonInit()
        delegate = LoomActionlessDelegate.shared
        headerLayer.delegate = LoomActionlessDelegate.shared
        plotLayer.masksToBounds = true
        axesLayer.addSublayer(baselineLayer)
        addSublayer(plotLayer)
        addSublayer(axesLayer)
        addSublayer(headerLayer)
    }

    var isAnimating: Bool { clock.isRunning }

    var isEffectivelyZoomed: Bool { state.isZoomed }

    var effectiveType: ChartType { state.type }

    var effectiveRange: ClosedRange<Double> { state.range }

    func reset() {
        stopTicking()
        dataCache.clear()
        state = ChartInteractionState()
        frameDriver = nil
        removeAnimation(forKey: "chartTransition")
        plot.reset()
        axes = ChartAxesState()
        lastTooltipKey = nil
        plotRedraws = 0
        clearPool(&seriesShapes)
        clearPool(&areaGradients)
        areaMasks.removeAll()
        clearPool(&highlights)
        seriesColors.removeAll()
        clearPool(&pieLabelLayers)
        clearPool(&bulletLayers)
        clearPool(&gridLayers)
        clearPool(&leftTickLayers)
        clearPool(&rightTickLayers)
        clearPool(&xTickLayers)
        skeletonLayer?.stop()
        for layer in [tooltipLayer, skeletonLayer, errorLayer, overlayLayer, titleLayer, zoomOutLayers?.button] { layer?.removeFromSuperlayer() }
        tooltipLayer = nil
        skeletonLayer = nil
        errorLayer = nil
        overlayLayer = nil
        hoverLineLayer = nil
        headerLayer.layoutTitle = nil
        titleLayer = nil
        titleLaidOut = false
        zoomOutLayers = nil
        zoomOutButtonFrame = .zero
    }

    override var rasterSpace: CGColorSpace {
        didSet { if rasterSpace !== oldValue { setNeedsLayout() } }
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let s = e.style
        self.theme = theme
        self.palette = ChartPalette(theme: theme)
        let next = chartRenderer?.resolveChart(s, cache: dataCache) ?? dataCache.resolve(s)
        let change = state.prepare(data: next.data, type: next.type, options: next.options, reduceMotion: ChartLayer.reduceMotion())
        if change.changedData {
            clearHover()
            lastTooltipKey = nil
            axes.invalidate()
            plot.reset()
        }
        state.configure(change, data: next.data, type: next.type, options: next.options, range: s.chartRange, visible: s.chartVisible)
        seriesColors = next.data.series.enumerated().map { palette.seriesColor($0.element, index: $0.offset, theme: theme) }
        if change.reveal { animateTransition() }
        syncTargets(animate: change.animate)
        autoreleasepool { renderNow() }
        settleHover()
    }

    func updateRange(_ value: Value) {
        guard let animate = state.updateRange(value, reduceMotion: ChartLayer.reduceMotion()) else { return }
        syncTargets(animate: animate)
        renderNow()
        settleHover()
    }

    func applyInteractiveRange(_ newRange: ClosedRange<Double>, dragging: Bool = false) {
        guard let change = state.select(newRange, dragging: dragging, reduceMotion: ChartLayer.reduceMotion()) else { return }
        if change.clearHover { clearHover() }
        syncTargets(animate: change.animate, syncWeights: false)
        if change.dragPlot {
            renderPlot(plotRect: plotRect(), offMain: true)
        } else {
            renderNow()
        }
        settleHover()
    }

    func applyInteractiveVisible(_ ids: [String]) {
        state.pick(ids)
        syncTargets(animate: state.animates(reduceMotion: ChartLayer.reduceMotion()))
        renderNow()
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        if bounds.width > 0 && bounds.height > 0 {
            renderNow()
        }
    }

    func hover(at point: CGPoint?) {
        let pr = plotRect()
        showHover(state.hover(at: point, plotRect: pr, presentedRange: plot.presentedViewport?.range), plotRect: pr)
    }

    private func settleHover() {
        let pr = plotRect()
        guard let update = state.lookAgain(plotRect: pr, presentedRange: plot.presentedViewport?.range) else { return }
        showHover(update, plotRect: pr)
    }

    private func showHover(_ update: ChartPointerState.HoverUpdate, plotRect pr: CGRect) {
        switch update {
        case .unchanged:
            break
        case .cleared:
            hideHover(plotRect: pr)
        case .pie(let hover):
            updatePieMotion(hover)
            renderPlotAndOverlay(plotRect: pr)
        case .cartesian(let redrawsBars):
            renderOverlayAndTooltip(plotRect: pr, viewport: redrawsBars ? nil : plot.presentedViewport)
            if redrawsBars {
                renderPlot(plotRect: pr)
            }
        }
    }

    private func updatePieMotion(_ hover: ChartMotion.PieHover) {
        if state.popSlice(hover, reduceMotion: ChartLayer.reduceMotion()) { startTicking() }
    }

    private func clearHover() {
        if state.clearHover() { hideHover(plotRect: plotRect()) }
    }

    private func hideHover(plotRect pr: CGRect) {
        LoomLayerTransaction.begin(animated: false)
        hoverLineLayer?.isHidden = true
        for b in bulletLayers { b.isHidden = true }
        tooltipLayer?.isHidden = true
        lastTooltipKey = nil
        LoomLayerTransaction.commit()
        if ChartHoverClearPolicy.redrawPlot(effectiveType) {
            if effectiveType == .pie {
                updatePieMotion(ChartMotion.PieHover(sliceCount: cachedPieSlices.count, slice: nil))
            }
            renderPlot(plotRect: pr)
        }
    }

    func click(at point: CGPoint) -> ChartClick {
        let click = ChartPointerState.click(at: point, zoomOutButton: zoomOutButtonFrame, options: options, showsPie: pieZoom != nil,
                                             tooltipFrame: tooltipLayer.flatMap { $0.isHidden ? nil : $0.frame },
                                             data: data, type: effectiveType) { refreshHover in
            if refreshHover { hover(at: point) }
            return hoveredIndex
        }
        if let owner { ChartCard(around: owner).show(click, on: self) }
        return click
    }

    func showPie(_ zoom: ChartPieZoom?) {
        animateTransition()
        if zoom == nil { clearHover() }
        state.showPie(zoom)
        syncTargets(animate: options.animated && !ChartLayer.reduceMotion())
        renderNow()
        settleHover()
    }

    func plotRect() -> CGRect {
        ChartHoverState.plotRect(in: bounds, header: options.header)
    }

    private func animateTransition() {
        guard ChartFade.runs(options, reduceMotion: ChartLayer.reduceMotion()) else { return }
        let fade = CATransition()
        fade.type = .fade
        fade.duration = ChartFade.duration
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        add(fade, forKey: "chartTransition")
    }

    private func syncTargets(animate: Bool, syncWeights: Bool = true) {
        if state.aim(plotHeight: plotRect().height, animate: animate, syncWeights: syncWeights) {
            startTicking()
        } else {
            stopTicking()
        }
    }

    private func startTicking() {
        if !clock.start(on: frameDriver, now: CACurrentMediaTime, step: { [weak self] in self?.stepAnimation(now: $0) }) { snapAnimations() }
    }

    private func stopTicking() {
        clock.halt()
    }

    private func snapAnimations() {
        state.settle()
        stopTicking()
    }

    func stepAnimation(now: CFTimeInterval) {
        state.advance(by: clock.elapsed(at: now))
        if !state.isMoving { stopTicking() }
        renderNow()
        if state.restsAt != nil { settleHover() }
    }

    private func renderNow() {
        guard bounds.width > 1, bounds.height > 1 else { return }
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }

        show(options.stage)
        switch options.stage {
        case .error: return showErrorState()
        case .skeleton: return showSkeletonState()
        case .plot: break
        }

        let pr = plotRect()
        if state.scaleHeight != pr.height { syncTargets(animate: false) }
        headerLayer.frame = CGRect(x: 0, y: 0, width: bounds.width, height: ChartHeaderLayout.height)
        axesLayer.frame = bounds
        let plotClip = ChartHoverState.plotClip(pr)
        plotLayer.frame = plotClip
        plotLayer.bounds.origin = CGPoint(x: plotClip.minX - pr.minX, y: plotClip.minY - pr.minY)
        overlayLayer?.frame = pr

        renderPlot(plotRect: pr)
        if !plot.isRenderingCurrentEpoch { renderChrome(plotRect: pr, viewport: viewport) }
        state.markRendered()
    }

    private func show(_ stage: ChartStage) {
        headerLayer.isHidden = stage != .plot || !options.header
        axesLayer.isHidden = stage != .plot
        plotLayer.isHidden = stage != .plot
        overlayLayer?.isHidden = stage != .plot
        errorLayer?.isHidden = stage != .error
        skeletonLayer?.isHidden = stage != .skeleton
        if stage != .skeleton { skeletonLayer?.stop() }
        guard stage != .plot else { return }
        plot.forget()
        tooltipLayer?.isHidden = true
    }

    private func showErrorState() {
        let layer = errorLayer ?? {
            let l = LoomActionlessDelegate.layer()
            addSublayer(l)
            errorLayer = l
            return l
        }()
        let scale = max(1, contentsScale)
        if let rendered = ChartTextCache.label(options.error, size: 13, weight: .regular, color: palette.secondary, scale: scale, space: rasterSpace, maxWidth: ChartErrorLayout.maxWidth(in: bounds)) {
            layer.contents = rendered.image
            layer.contentsScale = scale
            layer.frame = ChartErrorLayout.labelFrame(in: bounds, size: rendered.size)
        }
    }

    private func showSkeletonState() {
        let skel = skeletonLayer ?? {
            let s = ChartSkeletonLayer()
            addSublayer(s)
            skeletonLayer = s
            return s
        }()
        skel.frame = bounds
        skel.contentsScale = max(1, contentsScale)
        skel.configure(options, palette: palette, reduceMotion: ChartLayer.reduceMotion())
    }

    private func renderHeaderTitle(range: ClosedRange<Double>, scale: CGFloat) {
        titleLaidOut = true
        let titleText = ChartHeaderLayout(options: options).title(data: data, range: range, type: effectiveType,
                                                                  pieDay: pieZoom.map { $0.data.x[$0.selectedIndex] })

        if let rendered = ChartTextCache.label(titleText, size: 14, weight: .bold, color: palette.text, scale: scale, space: rasterSpace) {
            let titleLayer = self.titleLayer ?? LoomActionlessDelegate.layer()
            if self.titleLayer == nil {
                headerLayer.insertSublayer(titleLayer, at: 0)
                self.titleLayer = titleLayer
            }
            titleLayer.isHidden = false
            titleLayer.contents = rendered.image
            titleLayer.contentsScale = scale
            titleLayer.frame = ChartHeaderLayout.titleFrame(width: bounds.width, size: rendered.size)
        } else {
            titleLayer?.isHidden = true
        }
    }

    private func renderHeader(range: ClosedRange<Double>) {
        let header = ChartHeaderLayout(options: options)
        let scale = max(1, contentsScale)
        headerLayer.isHidden = !options.header
        guard options.header else {
            headerLayer.layoutTitle = nil
            return
        }
        if titleLaidOut {
            renderHeaderTitle(range: range, scale: scale)
        } else {
            headerLayer.layoutTitle = { [weak self] in
                guard let self, self.options.stage == .plot else { return }
                LoomLayerTransaction.begin(animated: false)
                self.renderHeaderTitle(range: range, scale: scale)
                LoomLayerTransaction.commit()
            }
            headerLayer.setNeedsLayout()
        }
        if isEffectivelyZoomed {
            if let rendered = ChartTextCache.label(header.zoomLabel, size: 12, weight: .semibold, color: theme.color(nil, default: header.zoomInk), scale: scale, space: rasterSpace) {
                let (zoomOutLayer, zoomOutTextLayer) = zoomOutLayers ?? makeZoomOutLayers()
                zoomOutLayer.isHidden = false
                let frames = ChartHeaderLayout.zoomFrames(size: rendered.size)
                zoomOutButtonFrame = frames.button
                zoomOutLayer.frame = frames.button
                zoomOutLayer.backgroundColor = header.glass ? palette.zoomOutBackground : nil
                zoomOutLayer.borderColor = header.glass ? palette.zoomOutBorder : nil
                zoomOutLayer.borderWidth = header.borderWidth
                zoomOutTextLayer.contents = rendered.image
                zoomOutTextLayer.contentsScale = scale
                zoomOutTextLayer.frame = frames.label
            }
        } else {
            zoomOutLayers?.button.isHidden = true
            zoomOutButtonFrame = .zero
        }
    }

    private func makeZoomOutLayers() -> (button: CALayer, label: CALayer) {
        let button = LoomActionlessDelegate.layer()
        button.cornerRadius = ChartHeaderLayout.buttonRadius
        let label = LoomActionlessDelegate.layer()
        button.addSublayer(label)
        headerLayer.addSublayer(button)
        zoomOutLayers = (button, label)
        return (button, label)
    }

    private func renderAxes(plotRect pr: CGRect, viewport: ChartPlotViewport) {
        let scale = max(1, contentsScale)
        switch axes.update(data: data, type: effectiveType, options: options, visible: visibleMask, viewport: viewport,
                           plotRect: pr, themeIdentity: theme.identity, space: rasterSpace, scale: scale) {
        case .none:
            return
        case .hide:
            baselineLayer.isHidden = true
            hide([gridLayers, leftTickLayers, rightTickLayers, xTickLayers])
        case let .draw(vertical, labelFormat):
            if let vertical { updateYAxis(vertical) }
            if let labelFormat { updateXAxis(plotRect: pr, range: viewport.range, format: labelFormat, scale: scale) }
        }
    }

    private func updateXAxis(plotRect pr: CGRect, range: ClosedRange<Double>, format: ChartXFormat, scale: CGFloat) {
        ensurePool(&xTickLayers, count: axes.ticks.count, parent: axesLayer)
        let usedCount = axes.placeLabels(data: data, plotXMin: data.plotXMin(for: effectiveType), plotRect: pr, range: range, size: { $0.size }, make: { value in
            ChartTextCache.label(ChartMath.formatXLabel(value, format: format), size: 11, weight: .regular, color: palette.secondary, scale: scale, space: rasterSpace)
        }, place: { slot, image, frame in
            let layer = xTickLayers[slot]
            layer.isHidden = false
            layer.contents = image.image
            layer.contentsScale = scale
            layer.frame = frame
        })
        for i in usedCount..<xTickLayers.count { xTickLayers[i].isHidden = true }
    }

    private func updateYAxis(_ axis: ChartVerticalAxis<CGColorSpace>) {
        let axes = axis.drawing(seriesCount: seriesColors.count)
        ensurePool(&gridLayers, count: axes.lines.count, parent: axesLayer, below: baselineLayer)
        for (index, frame) in axes.lines.enumerated() {
            let layer = gridLayers[index]
            layer.isHidden = false
            layer.backgroundColor = palette[axes.line]
            layer.frame = frame
        }
        baselineLayer.isHidden = false
        baselineLayer.backgroundColor = palette[axes.baselineLine]
        baselineLayer.frame = axes.baseline

        updateVerticalTickLayers(&leftTickLayers, column: axes.left, scale: axis.scale)
        updateVerticalTickLayers(&rightTickLayers, column: axes.right, scale: axis.scale)
    }

    private func updateVerticalTickLayers(_ layers: inout [CALayer], column: ChartValueAxes.Column, scale: CGFloat) {
        let color = column.seriesIndex.map { seriesColors[$0] } ?? palette.secondary
        ensurePool(&layers, count: column.ticks.count, parent: axesLayer)
        for (index, tick) in column.ticks.enumerated() {
            let layer = layers[index]
            guard let label = ChartTextCache.label(tick.label, size: 11, weight: .regular, color: color, scale: scale, space: rasterSpace, currencyIcon: column.currency),
                  let frame = column.labelFrame(tick, size: label.size) else {
                layer.isHidden = true
                continue
            }
            layer.isHidden = false
            layer.contents = label.image
            layer.contentsScale = scale
            layer.frame = frame
        }
    }

    private func renderPlotAndOverlay(plotRect pr: CGRect) {
        renderPlot(plotRect: pr)
        renderOverlayAndTooltip(plotRect: pr)
    }

    private func renderChrome(plotRect pr: CGRect, viewport: ChartPlotViewport) {
        renderHeader(range: viewport.range)
        renderAxes(plotRect: pr, viewport: viewport)
        renderOverlayAndTooltip(plotRect: pr, viewport: viewport)
    }

    private func presentPlot(_ paths: [ChartPlotPath], request: ChartPlotRequest) {
        let plan = request.plan
        let frame = plan.frame
        ensurePool(&seriesShapes, count: paths.count, parent: plotLayer)

        if plan.hasArea { ensureAreaPool(count: paths.count) }
        if plan.hasHighlight { ensurePool(&highlights, count: paths.count, parent: plotLayer) }
        for index in plan.visibleAreaCount(pathCount: paths.count)..<areaGradients.count { areaGradients[index].isHidden = true }
        for index in plan.visibleHighlightCount(pathCount: paths.count)..<highlights.count { highlights[index].isHidden = true }
        for (index, part) in paths.enumerated() {
            let color = seriesColors[part.seriesIndex]
            let shape = seriesShapes[index]
            shape.isHidden = false
            shape.frame = frame
            shape.path = part.path
            shape.fillColor = part.stroke ? nil : color
            shape.strokeColor = part.stroke ? color : nil
            if part.stroke {
                let step = plan.strokeStyle == .step
                shape.lineWidth = ChartPlotPresentationPlan.strokeWidth
                shape.lineJoin = step ? .miter : .round
                shape.lineCap = step ? .butt : .round
            }
            shape.opacity = plan.seriesOpacity(forSeries: part.seriesIndex)

            if plan.hasArea {
                let gradient = areaGradients[index]
                gradient.isHidden = part.underlay == nil
                if let underlay = part.underlay {
                    gradient.frame = frame
                    gradient.colors = [color.copy(alpha: ChartPlotPresentationPlan.areaTopAlpha) ?? color, color.copy(alpha: 0) ?? color]
                    gradient.opacity = plan.areaOpacity(forSeries: part.seriesIndex)
                    let mask = areaMasks[index]
                    mask.frame = frame
                    mask.path = underlay
                }
            }
            if plan.hasHighlight {
                let shape = highlights[index]
                shape.isHidden = part.highlight == nil
                if let highlight = part.highlight {
                    shape.frame = frame
                    shape.path = highlight
                    shape.fillColor = color
                }
            }
        }
        plotRedraws += 1
    }

    private func presentLatePlot(_ paths: [ChartPlotPath], request: ChartPlotRequest) {
        LoomLayerTransaction.begin(animated: false)
        presentPlot(paths, request: request)
        renderChrome(plotRect: request.rect, viewport: request.viewport)
        LoomLayerTransaction.commit()
    }

    private func renderPlot(plotRect pr: CGRect, offMain: Bool = false) {
        let scale = max(1, contentsScale)
        switch plot.step(data: data, type: effectiveType, options: options, plotRect: pr, scale: scale,
                         viewport: viewport, motion: motion, hoveredIndex: hoveredIndex, themeIdentity: theme.identity) {
        case .keep:
            return
        case .clear:
            hide([seriesShapes, areaGradients, highlights, pieLabelLayers])
        case .pie:
            hide([areaGradients, highlights])
            renderPiePlot(plotRect: pr, scale: scale)
            plotRedraws += 1
        case let .series(request):
            for label in pieLabelLayers { label.isHidden = true }
            state.dropPie()
            if let paths = plot.draw(request, offMain: offMain) { presentPlot(paths, request: request) }
        }
    }

    private func renderPiePlot(plotRect pr: CGRect, scale: CGFloat) {
        let slices = state.cutPie()
        ensurePool(&seriesShapes, count: slices.count, parent: plotLayer)
        ensurePool(&pieLabelLayers, count: slices.count, parent: plotLayer)

        for (i, piece) in ChartPiePlot.pieces(slices, size: pr.size, pops: motion.piePop).enumerated() {
            let path = CGMutablePath()
            path.move(to: piece.center)
            path.addArc(center: piece.center, radius: piece.radius, startAngle: CGFloat(piece.startAngle), endAngle: CGFloat(piece.endAngle), clockwise: false)
            path.closeSubpath()

            let shape = seriesShapes[i]
            shape.isHidden = false
            shape.frame = CGRect(origin: .zero, size: pr.size)
            shape.path = path
            shape.fillColor = palette.seriesColor(data.series[piece.seriesIndex], index: piece.seriesIndex, theme: theme)
            shape.strokeColor = nil
            shape.opacity = 1

            let labelLayer = pieLabelLayers[i]
            if let label = piece.label,
               let img = ChartTextCache.label(label.text, size: label.fontSize, weight: .bold, color: LoomTheme.rgb(0xFFFFFF), scale: scale, space: rasterSpace) {
                labelLayer.isHidden = false
                labelLayer.contents = img.image
                labelLayer.contentsScale = scale
                let origin = label.origin(size: img.size)
                labelLayer.frame = CGRect(origin: CGPoint(x: floor(origin.x), y: floor(origin.y)), size: img.size)
            } else {
                labelLayer.isHidden = true
            }
        }
    }

    private func renderOverlayAndTooltip(plotRect pr: CGRect, viewport displayed: ChartPlotViewport? = nil) {
        let overlay = state.overlay(plotRect: pr, viewport: displayed)

        if let crosshairFrame = overlay?.crosshair {
            let hoverLineLayer = self.hoverLineLayer ?? makeHoverLine(plotRect: pr)
            hoverLineLayer.isHidden = false
            hoverLineLayer.backgroundColor = palette.hoverLine
            hoverLineLayer.frame = crosshairFrame
        } else {
            hoverLineLayer?.isHidden = true
        }

        if let bullets = overlay?.bullets, !bullets.isEmpty, let overlayLayer {
            ensurePool(&bulletLayers, count: bullets.count, parent: overlayLayer)
            let ellipse = CGRect(origin: .zero, size: CGSize(width: ChartPlotOverlay.bulletDiameter, height: ChartPlotOverlay.bulletDiameter))
            for (index, bullet) in bullets.enumerated() {
                let b = bulletLayers[index]
                let s = data.series[bullet.seriesIndex]
                b.isHidden = false
                b.frame = bullet.frame
                b.path = CGPath(ellipseIn: ellipse, transform: nil)
                b.fillColor = palette.card
                b.strokeColor = palette.seriesColor(s, index: bullet.seriesIndex, theme: theme)
                b.lineWidth = ChartPlotOverlay.bulletLineWidth
            }
        } else {
            for b in bulletLayers { b.isHidden = true }
        }

        if let target = overlay?.tooltip {
            renderTooltip(target, plotRect: pr)
        } else {
            tooltipLayer?.isHidden = true
        }
    }

    private func makeHoverLine(plotRect: CGRect) -> CALayer {
        let overlay = LoomActionlessDelegate.layer()
        overlay.frame = plotRect
        insertSublayer(overlay, below: headerLayer)
        overlayLayer = overlay

        let line = LoomActionlessDelegate.layer()
        overlay.addSublayer(line)
        hoverLineLayer = line
        return line
    }

    private func renderTooltip(_ target: ChartTooltipTarget, plotRect pr: CGRect) {
        let scale = max(1, contentsScale)
        let tKey = TooltipKey(
            index: target.index,
            pieSum: target.pieSum,
            type: effectiveType,
            zoomed: isEffectivelyZoomed,
            options: options,
            visibleMask: visibleMask,
            themeIdentity: theme.identity,
            scale: scale,
            space: rasterSpace
        )
        let tip = tooltipLayer ?? {
            let l = LoomActionlessDelegate.layer()
            l.zPosition = 20
            l.shadowColor = LoomTheme.rgb(0x000000)
            l.shadowRadius = 8
            l.shadowOffset = CGSize(width: 0, height: 2)
            addSublayer(l)
            tooltipLayer = l
            return l
        }()
        var size = tip.bounds.size
        tKey.update(replacing: &lastTooltipKey, data: data, draw: drawTooltipBitmap) { rendered in
            tip.shadowOpacity = palette.tooltipShadowOpacity
            tip.contents = rendered?.image
            tip.contentsScale = scale
            size = rendered?.size ?? .zero
        }
        tip.isHidden = tip.contents == nil
        guard !tip.isHidden else { return }
        tip.frame = target.frame(size: size, plotRect: pr, containerWidth: bounds.width, scale: scale)
    }

    private func drawTooltipBitmap(_ content: ChartTooltip, scale: CGFloat, space: CGColorSpace) -> (image: CGImage, size: CGSize)? {
        let isGlass = options.style.isGlass
        let rowFont = ChartTextCache.font(size: 12, weight: .regular)
        let valueFont = isGlass ? LoomFont.monospacedDigitSystemFont(ofSize: 12, weight: .bold) : ChartTextCache.font(size: 12, weight: .bold)
        let drawing = ChartTooltipDrawing(content, glass: isGlass) { text, bold in
            bold ? ceil(valueFont.width(of: text)) : ChartTextCache.measureWidth(text, size: 12, weight: .regular)
        }
        let layout = drawing.layout
        guard let box = ChartTooltipBox(size: layout.size, scale: scale),
              let bitmap = LoomBitmap(width: box.pixelWidth, height: box.pixelHeight, space: space) else { return nil }
        let ctx = bitmap.context
        ctx.translateBy(x: 0, y: CGFloat(box.pixelHeight))
        ctx.scaleBy(x: scale, y: -scale)

        let bgPath = CGPath(roundedRect: box.outline, cornerWidth: layout.cornerRadius, cornerHeight: layout.cornerRadius, transform: nil)
        ctx.setFillColor(palette.tooltipBackground)
        ctx.addPath(bgPath)
        ctx.fillPath()
        ctx.setStrokeColor(palette.tooltipBorder)
        ctx.setLineWidth(1)
        ctx.addPath(bgPath)
        ctx.strokePath()

        func color(_ ink: ChartTooltipDrawing.Ink) -> CGColor {
            ink.color(text: palette.text, secondary: palette.secondary, faded: { $0.copy(alpha: CGFloat($1)) ?? $0 },
                      series: { palette.seriesColor(data.series[$0], index: $0, theme: theme) })
        }
        for mark in drawing.marks {
            switch mark {
            case let .text(text, bold, ink, baseline):
                ChartTextCache.draw(text, font: bold ? valueFont : rowFont, color: color(ink), in: ctx, at: baseline)
            case let .currency(currency, ink, origin):
                ChartTextCache.drawCurrencyIcon(currency, in: ctx, origin: origin, color: color(ink))
            }
        }
        guard let image = bitmap.makeImage() else { return nil }
        return (image, layout.size)
    }

    private func ensureAreaPool(count: Int) {
        while areaGradients.count < count {
            let gradient = CAGradientLayer()
            gradient.delegate = LoomActionlessDelegate.shared
            gradient.startPoint = CGPoint(x: 0.5, y: 0)
            gradient.endPoint = CGPoint(x: 0.5, y: 1)
            let mask = CAShapeLayer()
            mask.delegate = LoomActionlessDelegate.shared
            mask.fillColor = LoomTheme.rgb(0xFFFFFF)
            gradient.mask = mask
            plotLayer.insertSublayer(gradient, at: 0)
            areaGradients.append(gradient)
            areaMasks.append(mask)
        }
    }

    private func hide(_ pools: [[CALayer]]) {
        for layers in pools { for layer in layers { layer.isHidden = true } }
    }

    private func clearPool<Layer: CALayer>(_ pool: inout [Layer]) {
        for layer in pool { layer.removeFromSuperlayer() }
        pool.removeAll()
    }

    private func ensurePool<Layer: CALayer>(_ pool: inout [Layer], count: Int, parent: CALayer, below sibling: CALayer? = nil) {
        while pool.count < count {
            let layer = Layer()
            layer.delegate = LoomActionlessDelegate.shared
            if let sibling { parent.insertSublayer(layer, below: sibling) } else { parent.addSublayer(layer) }
            pool.append(layer)
        }
        for index in count..<pool.count { pool[index].isHidden = true }
    }

    static func reduceMotion() -> Bool {
        LoomMotionPreferences.reduceMotion
    }
}

final class ChartSkeletonLayer: CALayer {
    private static let motionKey = "chartShimmer"

    private let shimmer = CAGradientLayer()
    private let maskShape = CAShapeLayer()
    private var lastKey: ChartSkeletonLayout?

    override init() {
        super.init()
        delegate = LoomActionlessDelegate.shared
        shimmer.delegate = LoomActionlessDelegate.shared
        maskShape.delegate = LoomActionlessDelegate.shared
        shimmer.startPoint = CGPoint(x: 0, y: 0.5)
        shimmer.endPoint = CGPoint(x: 1, y: 0.5)
        shimmer.locations = ChartSkeletonGradient.still.bends.map(NSNumber.init(value:))
        shimmer.mask = maskShape
        addSublayer(shimmer)
    }

    override init(layer: Any) {
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { nil }

    func configure(_ options: ChartOptions, palette: ChartPalette, reduceMotion: Bool) {
        let key = ChartSkeletonLayout(size: bounds.size, options: options, isDark: palette.isDark, reduceMotion: reduceMotion)
        guard lastKey != key else { return }
        lastKey = key

        shimmer.frame = bounds
        maskShape.frame = bounds
        shimmer.colors = [palette.skeletonBase, palette.skeletonShine, palette.skeletonBase]

        let path = CGMutablePath()
        key.roundedRects(width: bounds.width, measureTextWidth: { ChartTextCache.measureWidth($0, size: 14, weight: .medium) }) { rect, radius in
            path.addRoundedRect(in: rect, cornerWidth: radius, cornerHeight: radius)
        }
        maskShape.path = path
        maskShape.fillColor = LoomTheme.rgb(0xFFFFFF)

        shimmer.removeAnimation(forKey: Self.motionKey)
        if key.animated {
            let anim = CABasicAnimation("locations", from: ChartSkeletonGradient.start.bends, to: ChartSkeletonGradient.end.bends, seconds: ChartSkeletonGradient.duration)
            anim.repeatCount = .infinity
            anim.isRemovedOnCompletion = false
            shimmer.add(anim, forKey: Self.motionKey)
        }
    }

    func stop() {
        lastKey = nil
        shimmer.removeAnimation(forKey: Self.motionKey)
    }
}

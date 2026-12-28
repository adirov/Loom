import Foundation

struct Reader {
    private var tokens: ArraySlice<Substring>

    init(_ line: Substring) { tokens = line.split(separator: " ")[...] }

    var isEmpty: Bool { tokens.isEmpty }
    mutating func token() -> Substring { tokens.removeFirst() }
    mutating func int() -> Int { Int(token())! }
    mutating func flag() -> Bool { token() == "1" }
    mutating func number() -> Double { numbers()[0] }
    mutating func range() -> ClosedRange<Double> {
        let lower = number()
        return lower...number()
    }
    mutating func maybe<T>(_ read: (inout Reader) -> T) -> T? {
        guard tokens.first == "-" else { return read(&self) }
        tokens.removeFirst()
        return nil
    }
    mutating func bytes() -> [UInt8] {
        let digits = token().utf8.dropFirst().map { $0 < 58 ? $0 - 48 : $0 - 87 }
        return stride(from: 0, to: digits.count, by: 2).map { digits[$0] << 4 | digits[$0 + 1] }
    }
    mutating func text() -> String { String(decoding: bytes(), as: UTF8.self) }
    mutating func numbers() -> [Double] {
        let all = bytes()
        return stride(from: 0, to: all.count, by: 8).map { start in
            Double(bitPattern: all[start..<(start + 8)].reduce(0) { $0 << 8 | UInt64($1) })
        }
    }
    mutating func flags() -> [Bool] { token().utf8.dropFirst().map { $0 == 49 } }
    mutating func texts() -> [String] { (0..<int()).map { _ in text() } }
    mutating func kind() -> ChartType { ChartType.allCases[int()] }
    mutating func format() -> ChartXFormat { [.auto, .day, .hour, .minutes5, .timeOfDay][int()] }
    mutating func window() -> Range<Int> {
        let lower = int()
        return lower..<int()
    }
}

struct Writer {
    private(set) var bytes: [UInt8] = []
    private static let digits = Array("0123456789abcdef".utf8)

    private mutating func hex<Integer: FixedWidthInteger>(_ value: Integer) {
        for shift in stride(from: Integer.bitWidth - 4, through: 0, by: -4) { bytes.append(Self.digits[Int(truncatingIfNeeded: value >> shift) & 15]) }
    }
    mutating func line() { bytes[bytes.count - 1] = 10 }
    mutating func add(_ value: Double) {
        if value.isNaN { bytes += Array("nan".utf8) } else { hex(value.bitPattern) }
        bytes.append(32)
    }
    mutating func add(_ values: [Double]) {
        add(values.count)
        values.forEach { add($0) }
    }
    mutating func add(_ value: Int) { bytes += Array("\(value) ".utf8) }
    mutating func add(_ value: Bool) { add(value ? 1 : 0) }
    mutating func add(_ text: String) {
        bytes.append(115)
        text.utf8.forEach { hex($0) }
        bytes.append(32)
    }
    mutating func add(_ range: ClosedRange<Double>?) {
        add(range != nil)
        if let range { add([range.lowerBound, range.upperBound]) }
    }
    mutating func add(_ range: Range<Int>) {
        add(range.lowerBound)
        add(range.upperBound)
    }
    mutating func add(_ point: CGPoint) {
        add(Double(point.x))
        add(Double(point.y))
    }
    mutating func add(_ rect: CGRect) {
        for value in [rect.origin.x, rect.origin.y, rect.width, rect.height] { add(Double(value)) }
    }
    mutating func add(_ scale: ChartVerticalScale) {
        add([scale.start, scale.step])
        for value in [scale.count, scale.intervals, scale.fractionDigits] { add(value) }
        add(scale.range)
    }
    mutating func add(_ ticks: [ChartYTick]) {
        add(ticks.count)
        for tick in ticks {
            add([tick.value, tick.normalizedY])
            add(tick.label)
        }
    }
    mutating func add(_ path: Plain.Path) {
        switch path {
        case let .line(points, closed):
            add(closed ? "band" : "line")
            add(points.count)
            points.forEach { add($0) }
        case let .outline(points, _):
            add("outline")
            add(points.count)
            points.forEach { add($0) }
        case let .rects(rects):
            add("bars")
            add(rects.count)
            rects.forEach { add($0) }
        }
    }
    mutating func add(_ counting: PieChartCountUp) {
        for (_, count) in counting.counts.sorted(by: { $0.key < $1.key }) {
            add(count.value)
            add(Double(count.time))
        }
    }
    mutating func add(_ ink: ChartTooltipDrawing.Ink) {
        switch ink {
        case .text: add("text")
        case .softText: add("soft")
        case .secondary: add("secondary")
        case let .series(index): add("series\(index)")
        }
    }
}

let zero = ChartData(x: [], series: [])
var data = zero
var layout = ChartPlotLayout<Plain>()

func width(_ text: String, _ bold: Bool) -> CGFloat {
    text.utf8.reduce(0) { $0 + CGFloat($1 & 31) * 0.37 } + (bold ? 1.25 : 0)
}

func run(_ input: inout Reader, _ out: inout Writer) {
    switch input.token() {
    case "data":
        let x = input.numbers(), names = input.texts()
        data = ChartData(x: x, series: names.map { ChartSeries(id: $0, name: $0, color: nil, darkColor: nil, values: input.numbers()) })
        layout = ChartPlotLayout()
        out.add([data.stepInterval, data.xMin, data.xMax])
        for series in data.series {
            let spread = series.minMax(in: 0..<series.values.count)
            out.add([spread?.min ?? 0, spread?.max ?? 0])
        }
    case "align":
        let x = Value.list(input.numbers().map(Value.double))
        let series = input.texts().map { name in
            Value.record(LoomRecord(fields: ["id": .string(name), "values": .list(input.numbers().map(Value.double))]))
        }
        let parsed = ChartData.parse(x: x, series: .list(series))
        out.add(parsed.x)
        out.add(parsed.stepInterval)
        parsed.series.forEach { out.add($0.values) }
    case "number":
        let value = input.number(), rate = input.number()
        out.add(ChartMath.formatScaleNumber(value))
        out.add(ChartMath.formatDetailNumber(value))
        out.add(ChartMath.formatCurrencyDetail(value, currency: "TON"))
        out.add(ChartMath.formatUsd(value, currency: "TON", rate: rate))
        out.add(ChartMath.formatUsd(value, currency: "XTR", rate: rate))
    case "label":
        let value = input.number()
        out.add(ChartMath.formatXLabel(value, format: input.format()))
        out.add(ChartMath.formatDetailDate(value, zoomed: input.flag()))
    case "scale":
        let left = ChartMath.verticalScale(range: input.range(), plotHeight: CGFloat(input.number()), percent: input.flag())
        let right = ChartMath.verticalScale(range: input.range(), plotHeight: CGFloat(input.number()))
        let aligned = ChartMath.alignedVerticalScales(left: left, right: right, leftVisible: input.flag(), rightVisible: input.flag())
        let shown = input.maybe { $0.range() }, currency = input.text(), rate = input.maybe { $0.number() }
        for scale in [left, right, aligned.left, aligned.right] {
            out.add(scale)
            out.add(ChartMath.verticalTicks(scale: scale, displayedRange: shown ?? scale.range, currency: currency, rate: rate))
        }
    case "axis":
        let width = CGFloat(input.number()), inset = CGFloat(input.number()), format = input.format(), step = input.number()
        let range = input.range(), kind = input.kind(), dual = input.flag()
        let ticks = ChartMath.horizontalTicks(x: data.x, plotWidth: width, sideInset: inset, xFormat: format, stepInterval: step, range: range, type: kind)
        out.add(ticks.count)
        for tick in ticks {
            out.add(tick.index)
            out.add(tick.x)
            out.add(tick.label)
        }
        out.add(ChartMath.formatRangeTitle(x: data.x, range: range, xFormat: format, stepInterval: step, type: kind, dualAxis: dual))
    case "window":
        let range = input.range(), leading = input.number()
        for bleed in [0, 1] { out.add(ChartMath.visibleIndexWindow(x: data.x, range: range, bleed: bleed, leadingInterval: leading)) }
        out.add(ChartMath.verticalScaleWindow(x: data.x, range: range, leadingInterval: leading))
    case "limits":
        let kind = input.kind(), visible = input.flags(), weights = input.maybe { $0.numbers() }, window = input.window(), dual = input.flag()
        let limits = ChartMath.visibleYRange(data: data, type: kind, visible: visible, weights: weights, window: window, dualAxis: dual)
        out.add(limits.left)
        out.add(limits.right)
        for series in data.series {
            let spread = series.minMax(in: window)
            out.add(spread != nil)
            out.add([spread?.min ?? 0, spread?.max ?? 0])
        }
    case "columns":
        let window = input.window(), lower = input.number(), upper = input.number(), columns = input.int()
        for series in data.series {
            for endpoints in [false, true] {
                var samples: [Int] = []
                ChartMath.pixelColumnSamples(x: data.x, y: series.values, window: window, lowerX: lower, upperX: upper, columns: columns,
                                             preserveColumnEndpoints: endpoints, into: &samples)
                out.add(samples.count)
                samples.forEach { out.add($0) }
            }
        }
        out.add(columns)
    case "stack":
        let weights = input.numbers(), window = input.window(), budget = input.int()
        let result = ChartMath.decimateStacked(x: data.x, series: data.series, weights: weights, window: window, maxBuckets: budget, normalized: input.flag())
        out.add(result.xs)
        result.bands.forEach { out.add($0) }
    case "bars":
        let weights = input.numbers(), window = input.window(), budget = input.int()
        let bars = ChartMath.decimateBars(x: data.x, series: data.series, weights: weights, window: window, maxBuckets: budget, stepInterval: input.number())
        out.add(bars.count)
        for bar in bars {
            out.add([bar.x, bar.width])
            out.add(bar.index)
            out.add(bar.values)
        }
    case "paths":
        let kind = input.kind(), size = CGSize(width: input.number(), height: input.number()), scale = CGFloat(input.number())
        let range = input.range(), left = input.range(), right = input.maybe { $0.range() }, weights = input.numbers()
        let preview = input.flag()
        while !input.isEmpty {
            let paths = layout.makePaths(ChartPlotInput(data: data, type: kind, size: size, scale: scale, range: range, left: left, right: right,
                                                        weights: weights, hoveredIndex: input.maybe { $0.int() }, preview: preview))
            out.add(paths.count)
            for path in paths {
                out.add(path.seriesIndex)
                out.add(path.path)
                out.add(path.stroke)
                if case let .line(floor, _)? = path.underlay { floor.forEach { out.add($0) } }
                if case let .rects(rects)? = path.highlight { out.add(rects[0]) }
            }
        }
    case "hit":
        let hit = ChartMath.hitTestCartesian(x: data.x, range: input.range(), normalizedX: input.number(), stepInterval: input.number(),
                                             stepMidpointOffset: input.flag(), leadingInterval: input.number())
        out.add(hit?.index ?? -1)
        out.add([hit?.x ?? 0, hit?.normalizedX ?? 0])
    case "pie":
        let visible = input.flags(), weights = input.maybe { $0.numbers() }, range = input.range(), selected = input.maybe { $0.int() }
        let slices = ChartMath.pieSlices(data: data, visible: visible, weights: weights, range: range, selectedIndex: selected)
        out.add(slices.count)
        for slice in slices {
            out.add(slice.seriesIndex)
            out.add([slice.sum, slice.fraction, slice.startAngle, slice.endAngle])
            out.add(slice.percentText)
        }
        let center = CGPoint(x: 100, y: 90)
        while !input.isEmpty {
            out.add(ChartMath.hitTestPie(point: CGPoint(x: input.number(), y: input.number()), center: center, radius: 80, slices: slices) ?? -1)
        }
    case "place":
        let layout = ChartPieLayout(size: CGSize(width: input.number(), height: input.number()))
        let start = input.number(), end = input.number(), fraction = input.number()
        let slice = ChartPieSlice(seriesIndex: 0, sum: 0, fraction: fraction, startAngle: start, endAngle: end, percentText: "")
        let sector = layout.sector(slice, sliceCount: input.int(), pop: input.number())
        out.add([layout.sliceRadius, sector.center.x, sector.center.y].map(Double.init))
        if let label = sector.label { out.add([label.center.x, label.center.y, label.fontSize].map(Double.init)) }
    case "strip":
        typealias Strip = ChartPreviewInteraction
        let x = CGFloat(input.number()), left = CGFloat(input.number()), area = CGRect(x: left, y: 0, width: CGFloat(input.number()), height: 40)
        var range = input.range()
        let clicks = input.int(), paged = input.flag(), pages = input.maybe { $0.int() }, least = input.number()
        let hits: [Strip.Hit] = [.lowerHandle, .upperHandle, .pan, .recenter]
        out.add(hits.firstIndex(of: Strip.hit(at: x, in: area, range: range, paged: paged))!)
        let start = Strip.begin(at: x, in: area, range: range, clicks: clicks, paged: paged, pageCount: pages)
        out.add(start == nil ? 0 : 1)
        if let next = start?.range { out.add(next); range = next }
        switch start?.drag {
        case let .lowerHandle(offset)?: out.add([1, offset])
        case let .upperHandle(offset)?: out.add([2, offset])
        case let .pan(initial, anchor)?: out.add([3, initial.lowerBound, initial.upperBound, anchor])
        case nil: out.add([0])
        }
        while let drag = start?.drag, !input.isEmpty {
            if let next = Strip.continueDrag(drag, to: CGFloat(input.number()), in: area, range: range, minRange: least, pageCount: pages) {
                out.add(next)
                range = next
            } else {
                out.add(-1)
            }
        }
        while !input.isEmpty { _ = input.number() }
    case "tip":
        let kind = input.kind(), visible = input.flags(), zoomed = input.flag(), index = input.int(), sum = input.number()
        var options = ChartOptions()
        options.dualAxis = input.flag()
        options.xFormat = input.format()
        options.currency = input.text()
        options.rate = input.number()
        options.zoomable = input.flag()
        options.zoomToPie = input.flag()
        options.strings.total = input.text()
        let glass = input.flag()
        guard let tip = ChartHoverOverlay.tooltipText(data: data, type: kind, options: options, visibleMask: visible, zoomed: zoomed, index: index, pieSum: sum) else {
            return out.add(false)
        }
        out.add(tip.title)
        out.add([tip.showsArrow, tip.showsShares].filter { $0 }.count)
        for row in tip.rows {
            for text in [row.share, row.label, row.value, row.currency] { out.add(text) }
        }
        let titleWidth = CGFloat(tip.title.isEmpty ? 0 : 70.5)
        var measured = 0
        let drawing = ChartTooltipDrawing(tip, glass: glass) { text, bold in
            measured += 1
            return measured == tip.rows.count + 1 ? titleWidth : width(text, bold)
        }
        let place = drawing.layout
        out.add(CGRect(origin: CGPoint(x: place.titleX, y: place.titleY), size: place.size))
        out.add([place.cornerRadius, place.arrowX, place.labelX, place.shareTrailing, place.valueTrailing, place.rowY(0), place.rowY(3)].map(Double.init))
        for (order, mark) in drawing.marks.enumerated() {
            switch mark {
            case let .text(text, bold, ink, baseline):
                out.add(order == 0 && !tip.title.isEmpty ? "title" : text)
                out.add(bold)
                out.add(ink)
                out.add(baseline)
            case let .currency(text, ink, origin):
                out.add(text)
                out.add(ink)
                out.add(origin)
            }
        }
    case "origin":
        out.add(Double(ChartTooltipLayout.originX(anchor: input.number(), width: input.number(), containerWidth: input.number())))
    case "range":
        let lower = input.number(), upper = input.number()
        out.add(ChartRange.parse(.list([.double(lower), .double(upper)]), minRange: input.number()))
    case "select":
        var selection = ChartRangeSelection()
        while !input.isEmpty {
            if input.flag() { selection.select(input.range()) } else { selection.configure(input.range(), zoomed: input.flag(), changedData: input.flag()) }
            out.add(selection.range)
        }
    case "page":
        let index = input.int(), count = input.int()
        out.add(ChartMath.pieZoomWindow(around: index, count: count))
        out.add(ChartMath.pagedRange(index: index, count: count))
        out.add(ChartMath.pagedIndex(center: input.number(), count: count))
    case "parse":
        let text = input.text(), kind = ChartType.parse(text), style = ChartVisualStyle.parse(text)
        out.add(ChartType.allCases.firstIndex(of: kind)!)
        out.add([kind.startsAtZero, kind.isBar, style.isGlass, style == .glassFill].map { $0 ? 1 : 0 })
        out.add([ChartXFormat.auto, .day, .hour, .minutes5, .timeOfDay].firstIndex(of: ChartXFormat.parse(text))!)
    case "count":
        typealias Model = PieChartModel<Int, Int, Int>
        var counting = PieChartCountUp(), hover = PieChartHover(), model = Model()
        let pie = PieChartLayout(size: CGSize(width: input.number(), height: input.number()), strokeWidth: CGFloat(input.number()))
        out.add(pie.chartFrame)
        out.add([pie.innerRadius, pie.baseRadius, pie.totalLimit].map(Double.init))
        out.add(pie.totalFrame(CGSize(width: 31.5, height: 12.25)))
        while !input.isEmpty {
            let next = Model(items: input.texts().map { Model.Item(id: $0, count: input.int(), color: input.int()) }), time = input.number()
            let selected = input.maybe { $0.text() }, later = input.numbers()
            counting.begin(next, from: model, at: time)
            hover.retarget(next.items.map(\.id), selected: selected, at: time)
            model = next
            out.add(hover.frames)
            for time in later {
                out.add(counting.advance(model, to: time))
                out.add(counting.steps)
                out.add(hover.frame(at: time))
                out.add(hover.isRunning(at: time))
                out.add(counting)
                let (sectors, total) = pie.sectors(model, counting: counting.counts) { hover.shrink($0, frame: hover.frame(at: time)) }
                out.add(Double(total))
                for sector in sectors {
                    let label = pie.label(sector.middle, sector.radius)
                    out.add(sector.index)
                    out.add(sector.count)
                    out.add([sector.start, sector.end, sector.radius, label.0].map(Double.init))
                    out.add(label.1)
                    out.add(pie.percentage(sector.count, total: total) ?? "")
                    out.add(pie.tooltipOrigin(sector))
                }
                for step in 0..<12 {
                    let point = CGPoint(x: 100 + Double(step * 7), y: 100 - Double(step * step))
                    out.add(pie.sector(at: point, in: sectors)?.index ?? -1)
                }
            }
            if later.count % 2 == 1 { hover.finish(at: time) }
        }
    case "recount":
        typealias Model = PieChartModel<Int, Int, Int>
        func items(_ input: inout Reader) -> Model { Model(items: input.texts().map { Model.Item(id: $0, count: input.int(), color: 0) }) }
        var counting = PieChartCountUp()
        counting.begin(items(&input), from: Model(), at: 0)
        while !input.isEmpty {
            out.add(counting.advance(items(&input), to: input.number()))
            out.add(counting.steps)
            out.add(counting)
        }
    case "tracks":
        for track in PieChartParticles.tracks {
            out.add(track.direction)
            out.add(track.total)
            for life in track.cycle { out.add([Double(life.velocity), Double(life.alpha), Double(life.scale), life.duration]) }
            for step in -40..<400 {
                let (life, distance) = track.at(Double(step) * 0.731)
                out.add([Double(life.velocity), Double(distance)])
                out.add(track.point(distance))
            }
        }
    case "ease":
        let value = input.number()
        out.add(LoomPieChartSimulation.easeInOut(value))
        out.add(PieChartShade.amount(at: value))
    case "key":
        let kind = input.kind(), weights = input.numbers(), left = input.range(), right = input.maybe { $0.range() }, hovered = input.maybe { $0.int() }
        func key(_ weights: [Double], _ left: ClosedRange<Double>) -> ChartPlotKey {
            ChartPlotKey(size: CGSize(width: 10, height: 10), scale: 2, type: kind, dualAxis: false, style: .glass, range: 0...1, left: left, right: right,
                         weights: weights, hoveredIndex: hovered, themeIdentity: 0, dataCount: data.count, seriesCount: data.series.count)
        }
        let first = key(weights, left)
        out.add(String(first.weightsStamp))
        out.add(first == key(weights.map { $0 + 0.0001 }, left))
        out.add(first == key(weights, left.lowerBound...(left.upperBound + 0.0004)))
        let plan = ChartPlotPresentationPlan(drawing: ChartPlotInput(data: data, type: kind, size: CGSize(width: 3, height: 4), scale: 1, range: 0...1, left: left,
                                                                     right: right, weights: weights,
                                                                     hoveredIndex: ChartPlotPresentationPlan.hoveredBarIndex(type: kind, hoveredIndex: hovered)))
        out.add(plan.frame)
        out.add([plan.hasArea, plan.hasHighlight, plan.strokeStyle == .step].map { $0 ? 1 : 0 })
        out.add(plan.visibleAreaCount(pathCount: 3) * 10 + plan.visibleHighlightCount(pathCount: 3))
        for index in weights.indices { out.add([Double(plan.seriesOpacity(forSeries: index)), Double(plan.areaOpacity(forSeries: index))]) }
    default:
        fatalError("unknown step")
    }
}

func resolve(_ token: Substring) -> String {
    let parts = token.dropFirst().split(separator: ":", omittingEmptySubsequences: false)
    func number(_ index: Int) -> Double { Double(bitPattern: UInt64(parts[index], radix: 16)!) }
    switch token.first {
    case "@":
        let kind: ChartFormatters.DateKind = parts[0] == "time" ? .time : parts[0] == "day" ? .monthDay : .mediumDate
        let text = ChartFormatters.formatDate(Date(timeIntervalSince1970: number(1)), kind: kind)
        return text.isEmpty ? ChartMath.formatScaleNumber(number(1)) : text
    case "#":
        return ChartFormatters.withTickFormatter(isTON: parts[2] == "0", fractionDigits: Int(parts[1])!) {
            ($0.string(from: NSNumber(value: number(0))) ?? "") + parts[3]
        }
    default:
        return ChartFormatters.formatRange(from: Date(timeIntervalSince1970: number(0)), to: Date(timeIntervalSince1970: number(1)))
    }
}

#if !os(Windows)
for stop in [SIGTRAP, SIGILL] { signal(stop) { _ in _exit(3) } }
#endif
let arguments = CommandLine.arguments
if arguments[1] == "--bench" {
    bench(Array(arguments[2...]))
} else {
    let lines = String(decoding: FileManager.default.contents(atPath: arguments[2])!, as: UTF8.self).split(separator: "\n")
    var out = Writer()
    for line in lines {
        if arguments[1] == "--resolve" {
            out.add(resolve(line))
        } else {
            var input = Reader(line)
            run(&input, &out)
        }
        out.line()
    }
    precondition(FileManager.default.createFile(atPath: arguments[3], contents: Data(out.bytes)))
}

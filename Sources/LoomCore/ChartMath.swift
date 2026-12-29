import CLoomBridge
import LoomGeometry
import Foundation

public enum ChartMath {
    public static func visibleIndexWindow(x: [Double], range: ClosedRange<Double>, bleed: Int = 1, leadingInterval: Double = 0) -> Range<Int> {
        let window = loom_charts_window(x, x.count, range.lowerBound, range.upperBound, leadingInterval, max(0, bleed))
        return window.first..<window.end
    }

    public static func verticalScaleWindow(
        x: [Double], range: ClosedRange<Double>, leadingInterval: Double = 0
    ) -> Range<Int> {
        let window = loom_charts_scale_window(x, x.count, range.lowerBound, range.upperBound, leadingInterval)
        return window.first..<window.end
    }

    public static func visibleYRange(
        data: ChartData,
        type: ChartType,
        visible: [Bool],
        weights: [Double]? = nil,
        window: Range<Int>,
        dualAxis: Bool
    ) -> (left: ClosedRange<Double>, right: ClosedRange<Double>?) {
        let weights = weights ?? Self.weights(visible, count: data.series.count)
        var limits = [0.0, 0, 0, 0]
        let isKnown = data.kept.fill(&limits) {
            loom_charts_limits($0, type.number, max(0, window.lowerBound), max(0, window.upperBound), dualAxis, weights, weights.count, &$1, $1.count)
        }
        guard isKnown else { return (0...1, dualAxis ? (0...1) : nil) }
        return (limits[0]...limits[1], limits[2] < limits[3] ? limits[2]...limits[3] : nil)
    }

    private static func weights(_ visible: [Bool], count: Int) -> [Double] {
        (0..<count).map { $0 >= visible.count || visible[$0] ? 1 : 0 }
    }

    public static func pixelColumnSamples(
        x: [Double], y: [Double], window: Range<Int>, lowerX: Double, upperX: Double, columns: Int, into indices: inout [Int]
    ) {
        pixelColumnSamples(x: x, y: y, window: window, lowerX: lowerX, upperX: upperX, columns: columns,
                           preserveColumnEndpoints: false, into: &indices)
    }

    static func pixelColumnSamples(
        x: [Double], y: [Double], window: Range<Int>, lowerX: Double, upperX: Double, columns: Int,
        preserveColumnEndpoints: Bool, into indices: inout [Int]
    ) {
        indices.removeAll(keepingCapacity: true)
        let lo = max(0, window.lowerBound)
        let hi = min(x.count, y.count, window.upperBound)
        guard lo < hi else { return }
        let span = upperX - lowerX
        guard columns > 0, span > 0, span.isFinite, hi - lo > columns else {
            indices.append(contentsOf: lo..<hi)
            return
        }

        let runs = columnRuns(x: x, window: lo..<hi, lower: lowerX, upper: upperX, columns: columns)
        indices = columnSamples(y: y, runs: runs, endpoints: preserveColumnEndpoints)
    }

    package static func pixelColumnRuns(
        x: [Double], window: Range<Int>, lowerX: Double, upperX: Double, columns: Int, into runs: inout [Range<Int>]
    ) {
        runs = columnRuns(x: x, window: window.clamped(to: x.indices), lower: lowerX, upper: upperX, columns: columns).map { $0.first..<$0.end }
    }

    private static func columnRuns(x: [Double], window: Range<Int>, lower: Double, upper: Double, columns: Int) -> [LoomChartRun] {
        guard columns > 0, window.count > columns else { return [] }
        var runs = [LoomChartRun](repeating: LoomChartRun(), count: window.count)
        let count = loom_charts_runs(x, x.count, window.lowerBound, window.upperBound, lower, upper, columns, &runs, runs.count)
        return Array(runs.prefix(count))
    }

    package static func pixelColumnSamples(
        y: [Double], runs: [Range<Int>], preserveColumnEndpoints: Bool = false, into indices: inout [Int]
    ) {
        indices = columnSamples(y: y, runs: runs.map { LoomChartRun(first: $0.lowerBound, end: $0.upperBound) }, endpoints: preserveColumnEndpoints)
    }

    private static func columnSamples(y: [Double], runs: [LoomChartRun], endpoints: Bool) -> [Int] {
        var samples = [Int](repeating: 0, count: runs.count * (endpoints ? 4 : 2) + 2)
        let count = loom_charts_samples(y, y.count, runs, runs.count, endpoints, &samples, samples.count)
        return Array(samples.prefix(count))
    }

    public static func decimateBars(
        x: [Double],
        series: [ChartSeries],
        weights: [Double],
        window: Range<Int>,
        maxBuckets: Int,
        stepInterval: Double
    ) -> [ChartBarBucket] {
        let first = max(0, window.lowerBound), end = max(first, min(x.count, window.upperBound))
        let buckets = max(8, maxBuckets), width = 3 + series.count
        var numbers = [Double](repeating: 0, count: min(end - first, buckets) * width)
        let isKnown = ChartData(x: x, series: series).kept.fill(&numbers) {
            loom_charts_buckets($0, first, end, buckets, stepInterval, weights, weights.count, &$1, $1.count)
        }
        guard isKnown else { return [] }
        return stride(from: 0, to: numbers.count, by: width).map {
            ChartBarBucket(x: numbers[$0], width: numbers[$0 + 1], index: Int(numbers[$0 + 2]), values: Array(numbers[($0 + 3)..<($0 + width)]))
        }
    }

    public static func decimateStacked(
        x: [Double],
        series: [ChartSeries],
        weights: [Double],
        window: Range<Int>,
        maxBuckets: Int,
        normalized: Bool
    ) -> (xs: [Double], bands: [[Double]]) {
        let first = max(0, window.lowerBound), end = max(first, min(x.count, window.upperBound))
        let buckets = max(16, maxBuckets), width = min(end - first, buckets)
        var numbers = [Double](repeating: 0, count: 1 + (series.count + 1) * width)
        let isKnown = ChartData(x: x, series: series).kept.fill(&numbers) {
            loom_charts_bands($0, first, end, buckets, normalized, weights, weights.count, &$1, $1.count)
        }
        guard isKnown, numbers[0] > 0 else { return ([], []) }
        let rows = (0...series.count).map { Array(numbers[(1 + $0 * width)...].prefix(Int(numbers[0]))) }
        return (rows[0], Array(rows.dropFirst()))
    }

    public static func verticalScale(
        range: ClosedRange<Double>,
        plotHeight: CGFloat,
        percent: Bool = false
    ) -> ChartVerticalScale {
        let scale = loom_charts_scale(range.lowerBound, range.upperBound, plotHeight, percent)
        return ChartVerticalScale(start: scale.start, step: scale.step, count: scale.count, intervals: scale.intervals,
                                  fractionDigits: scale.fraction_digits)
    }

    public static func alignedVerticalScales(
        left: ChartVerticalScale,
        right: ChartVerticalScale,
        leftVisible: Bool,
        rightVisible: Bool
    ) -> (left: ChartVerticalScale, right: ChartVerticalScale) {
        let axes = loom_charts_align(left.count, right.count, leftVisible, rightVisible)
        guard axes.intervals > 0 else { return (left, right) }
        var pair = (left, right)
        (pair.0.count, pair.1.count) = (axes.left, axes.right)
        (pair.0.intervals, pair.1.intervals) = (axes.intervals, axes.intervals)
        return pair
    }

    private enum Format: UInt8 { case detail, scale, ton, converted, usd, tonUsd, fixed }

    private static func number(_ value: Double, _ format: Format, parameter: Double = 1) -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let count = loom_charts_number(format.rawValue, value, parameter, &bytes, bytes.count)
        if count > bytes.count {
            bytes = [UInt8](repeating: 0, count: count)
            _ = loom_charts_number(format.rawValue, value, parameter, &bytes, count)
        }
        return String(decoding: bytes.prefix(count), as: UTF8.self)
    }

    public static func verticalTicks(
        scale: ChartVerticalScale,
        displayedRange: ClosedRange<Double>,
        currency: String = "",
        rate: Double? = nil
    ) -> [ChartYTick] {
        let isTON = currency == "TON"
        var room = [LoomChartValueTick](repeating: LoomChartValueTick(), count: max(0, scale.count))
        let axis = LoomChartValueAxis(start: scale.start, step: scale.step, lower: displayedRange.lowerBound, upper: displayedRange.upperBound, rate: rate ?? 1,
                                      fraction_digits: max(0, scale.fractionDigits), unit: isTON ? 1 : currency.isEmpty ? 0 : 2, converts: rate != nil)
        let shown = loom_charts_value_ticks(axis, &room, room.count), ticks = room[..<shown.count]
        if rate != nil { return ticks.map { ChartYTick(value: $0.value, normalizedY: $0.place, label: number($0.shown, .converted)) } }
        return ChartFormatters.withTickFormatter(isTON: isTON, fractionDigits: shown.fraction_digits) { formatter in
            ticks.map {
                var label = formatter.string(from: NSNumber(value: $0.shown)) ?? ""
                if $0.suffix > 0 { label += $0.suffix == 1 ? "K" : "M" }
                return ChartYTick(value: $0.value, normalizedY: $0.place, label: label)
            }
        }
    }

    static func fixed(_ value: Double, digits: Int) -> String { number(value, .fixed, parameter: Double(digits)) }

    public static func formatScaleNumber(_ value: Double) -> String { number(value, .scale) }

    public static func formatDetailNumber(_ value: Double) -> String { number(value, .detail) }

    public static func formatCurrencyDetail(_ value: Double, currency: String) -> String {
        number(value, currency == "TON" ? .ton : .detail)
    }

    public static func formatUsd(_ value: Double, currency: String, rate: Double) -> String {
        number(value, currency == "TON" ? .tonUsd : .usd, parameter: rate)
    }

    public static func resolvedXFormat(_ xFormat: ChartXFormat, x: [Double], stepInterval: Double) -> ChartXFormat {
        ChartXFormat.allCases[Int(loom_charts_x_format(x, x.count, xFormat.number, stepInterval))]
    }

    public static func horizontalTicks(
        x: [Double],
        plotWidth: CGFloat,
        sideInset: CGFloat = 0,
        xFormat: ChartXFormat,
        stepInterval: Double,
        range: ClosedRange<Double>,
        type: ChartType = .line
    ) -> [ChartXTick] {
        var labels = ChartXLabels()
        return labels.ticks(x: x, plotWidth: plotWidth, sideInset: sideInset, xFormat: xFormat, stepInterval: stepInterval, range: range, type: type)
    }

    public static func horizontalTickIndices(
        x: [Double], plotWidth: CGFloat, sideInset: CGFloat, format: ChartXFormat, stepInterval: Double,
        range: ClosedRange<Double>, type: ChartType, into indices: inout [Int]
    ) {
        let axis = LoomChartAxis(width: plotWidth, inset: sideInset, step: stepInterval, lower: range.lowerBound, upper: range.upperBound,
                                 kind: type.number, daily: format == .day || format == .timeOfDay)
        var count = 32
        repeat {
            indices.removeAll(keepingCapacity: true)
            indices.append(contentsOf: repeatElement(0, count: count))
            count = loom_charts_ticks(x, x.count, axis, &indices, indices.count)
        } while count > indices.count
        indices.removeLast(indices.count - count)
    }

    public static func formatXLabel(_ xValue: Double, format: ChartXFormat) -> String {
        if format == .timeOfDay || (format == .auto && (0...24).contains(xValue)) {
            guard let hour = Int(exactly: xValue.rounded(.towardZero)), (0...24).contains(hour) else {
                return formatScaleNumber(xValue)
            }
            return "\(hour):00"
        }
        guard xValue.isFinite else { return formatScaleNumber(xValue) }
        let text = ChartFormatters.formatDate(Date(timeIntervalSince1970: xValue), kind: format == .hour || format == .minutes5 ? .time : .monthDay)
        return text.isEmpty ? formatScaleNumber(xValue) : text
    }

    public static func formatDetailDate(_ xValue: Double, zoomed: Bool = false) -> String {
        guard xValue.isFinite else { return formatScaleNumber(xValue) }
        let text = ChartFormatters.formatDate(Date(timeIntervalSince1970: xValue), kind: zoomed ? .time : .mediumDate)
        return text.isEmpty ? formatScaleNumber(xValue) : text
    }

    public static func formatDayTitle(_ xValue: Double) -> String {
        ChartFormatters.formatDate(Date(timeIntervalSince1970: xValue), kind: .fullDate)
    }

    public static func formatRangeTitle(
        x: [Double],
        range: ClosedRange<Double>,
        xFormat: ChartXFormat,
        stepInterval: Double,
        type: ChartType = .line,
        dualAxis: Bool = false
    ) -> String {
        let title = loom_charts_range_title(x, x.count, range.lowerBound, range.upperBound, xFormat.number, stepInterval, type.number, dualAxis)
        guard title.known else { return "" }
        return ChartFormatters.formatRange(from: Date(timeIntervalSince1970: title.lower), to: Date(timeIntervalSince1970: title.upper))
    }

    public static func hitTestCartesian(
        x: [Double],
        range: ClosedRange<Double>,
        normalizedX: Double,
        stepInterval: Double,
        stepMidpointOffset: Bool,
        leadingInterval: Double = 0
    ) -> ChartHitResult? {
        let hit = loom_charts_hit(x, x.count, range.lowerBound, range.upperBound, normalizedX, stepInterval, stepMidpointOffset, leadingInterval)
        return hit.x < 0 ? nil : ChartHitResult(index: Int(hit.x), x: x[Int(hit.x)], normalizedX: hit.y)
    }

    public static func pieZoomWindow(around index: Int, count: Int) -> Range<Int> {
        let run = loom_charts_slice_window(Int64(index), max(0, count))
        return run.first..<run.end
    }

    public static func pagedRange(index: Int, count: Int) -> ClosedRange<Double> {
        ChartPreviewInteraction.pagedRange(index: index, count: count)
    }

    public static func pagedIndex(center: Double, count: Int) -> Int {
        ChartPreviewInteraction.pagedIndex(center: center, count: count)
    }

    private static let percentages = (0...100).map { "\($0)%" }

    public static func pieSlices(
        data: ChartData,
        visible: [Bool],
        weights: [Double]? = nil,
        range: ClosedRange<Double>,
        selectedIndex: Int? = nil
    ) -> [ChartPieSlice] {
        let weights = weights ?? Self.weights(visible, count: data.series.count)
        var slices = [LoomChartSlice](repeating: LoomChartSlice(), count: data.series.count)
        let count = withExtendedLifetime(data.kept) {
            loom_charts_slices($0.id, range.lowerBound, range.upperBound, selectedIndex ?? -1, weights, weights.count, &slices, slices.count)
        }
        return slices[..<count].map {
            ChartPieSlice(seriesIndex: $0.series, sum: $0.sum, fraction: $0.fraction, startAngle: $0.start, endAngle: $0.end, percentText: percentages[Int($0.percent)])
        }
    }

    public static func hitTestPie(point: CGPoint, center: CGPoint, radius: CGFloat, slices: [ChartPieSlice]) -> Int? {
        let spot = LoomChartPoint(x: point.x, y: point.y), middle = LoomChartPoint(x: center.x, y: center.y)
        let index = loom_charts_slice_hit(spot, middle, radius, slices.map { LoomChartPoint(x: $0.startAngle, y: $0.endAngle) }, slices.count)
        return index < 0 ? nil : index
    }
}

enum ChartFormatters {
    enum DateKind {
        case monthDay
        case time
        case mediumDate
        case fullDate
    }

    private struct TickKey: Hashable {
        let localeIdentifier: String
        let isTON: Bool
        let fractionDigits: Int
    }

    private static let limit = 64
    private static let lock = NSLock()
    private static var tickCache: [TickKey: NumberFormatter] = [:]

    private static func dateCalendar(in zone: TimeZone) -> Calendar {
        var calendar = LoomLocaleFormatters.calendar(in: zone)
        calendar.locale = Locale(identifier: "en_US_POSIX")
        return calendar
    }

    static func makeDateFormatter(format: String = "", template: String? = nil, style: DateFormatter.Style? = nil, locale: Locale = SystemLocale.dates) -> DateFormatter {
        let zone = LoomLocaleFormatters.formatterZone(.current, at: Date())
        let formatter = DateFormatter()
        formatter.locale = locale
        formatter.calendar = dateCalendar(in: zone)
        formatter.dateFormat = template.map { LoomLocaleFormatters.templatePattern($0, locale: locale) } ?? format
        formatter.timeZone = zone
        if let style { formatter.dateStyle = style }
        return formatter
    }

    private static let monthDayFormatter = makeDateFormatter(template: "MMMd")
    private static let timeFormatter = makeDateFormatter(format: "HH:mm")
    private static let mediumDateFormatter = makeDateFormatter(style: .medium)
    private static let fullDateFormatter = makeDateFormatter(style: .full)

    static func withTickFormatter<T>(isTON: Bool, fractionDigits: Int, locale: Locale = SystemLocale.numbers, _ body: (NumberFormatter) -> T) -> T {
        let key = TickKey(localeIdentifier: locale.identifier, isTON: isTON, fractionDigits: fractionDigits)
        lock.lock()
        defer { lock.unlock() }
        let formatter: NumberFormatter
        if let cached = tickCache[key] {
            formatter = cached
        } else {
            if tickCache.count >= limit { tickCache.removeAll(keepingCapacity: true) }
            let created = NumberFormatter()
            created.locale = locale
            created.numberStyle = .decimal
            created.usesGroupingSeparator = !isTON
            created.groupingSeparator = " "
            created.maximumFractionDigits = fractionDigits
            tickCache[key] = created
            formatter = created
        }
        return body(formatter)
    }

    private static func text(_ formatter: DateFormatter, _ date: Date) -> String {
        let zone = LoomLocaleFormatters.formatterZone(.current, at: date)
        if formatter.timeZone != zone {
            formatter.calendar = dateCalendar(in: zone)
            formatter.timeZone = zone
        }
        return formatter.string(from: date)
    }

    static func formatDate(_ date: Date, kind: DateKind) -> String {
        lock.lock()
        defer { lock.unlock() }
        switch kind {
        case .monthDay: return text(monthDayFormatter, date)
        case .time: return text(timeFormatter, date)
        case .mediumDate: return text(mediumDateFormatter, date)
        case .fullDate: return text(fullDateFormatter, date)
        }
    }

    static func formatRange(from: Date, to: Date) -> String {
        lock.lock()
        defer { lock.unlock() }
        if dateCalendar(in: .current).isDate(from, inSameDayAs: to) {
            return text(fullDateFormatter, from)
        }
        return text(mediumDateFormatter, from) + " - " + text(mediumDateFormatter, to)
    }
}

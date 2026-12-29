import Foundation

public struct ChartAccessibility: Equatable {
    public enum Period: CaseIterable {
        case shorter
        case longer
        case whole

        public var name: String {
            switch self {
            case .shorter: return "Shorter Period"
            case .longer: return "Longer Period"
            case .whole: return "Reset Range"
            }
        }

        public func range(from range: ClosedRange<Double>, minRange: Double) -> ClosedRange<Double> {
            let span: Double
            switch self {
            case .shorter: span = max(minRange, (range.upperBound - range.lowerBound) * 0.7)
            case .longer: span = min(1, (range.upperBound - range.lowerBound) / 0.7)
            case .whole: return 0...1
            }
            let middle = (range.lowerBound + range.upperBound) * 0.5
            let lower = max(0, min(1 - span, middle - span * 0.5))
            return lower...(lower + span)
        }
    }

    public enum Step: Equatable {
        case page(Int)
        case period(Period)
        case series(Int)
    }

    public static func previewSteps(zoomed: Bool, localized: (String) -> String?) -> [(name: String, step: Step)] {
        guard zoomed else { return Period.allCases.map { ($0.name, .period($0)) } }
        return [("Previous", -1), ("Next", 1)].map { word, offset in (LoomAppText("VoiceOver.Common.\(word)", word).text(localized), .page(offset)) }
    }

    public static func seriesSteps(_ series: [ChartSeries]) -> [(name: String, step: Step)] {
        series.enumerated().map { ($0.element.name, .series($0.offset)) }
    }

    public let label: String
    public let value: String

    package init(unmounted e: Element) {
        switch e.kind {
        case .chartPreview: self.init(range: ChartRange.parse(e.style.chartRange))
        case .chartLegend: self.init(names: ChartLegendLayout.titles(from: e.style.series))
        default: self.init(options: ChartOptions.parse(e.style.chartOptions), type: ChartType.parse(e.style.chartType), seriesCount: nil)
        }
    }

    public init(options: ChartOptions, type: ChartType, seriesCount: Int?) {
        label = options.title.isEmpty ? "Chart" : options.title
        switch options.stage {
        case .error: value = options.error
        case .skeleton: value = "Loading"
        case .plot: value = seriesCount.map { "\(type.rawValue), \($0) series" } ?? type.rawValue
        }
    }

    public init(range: ClosedRange<Double>) {
        let lower = Int((range.lowerBound * 100).rounded())
        let upper = Int((range.upperBound * 100).rounded())
        label = "Chart range"
        value = "\(lower)%–\(upper)%"
    }

    public init(names: [String]) {
        label = "Chart series"
        value = names.joined(separator: ", ")
    }

    public init(series: [ChartSeries], visible: [Bool]) {
        self.init(names: zip(series, visible).compactMap { $1 ? $0.name : nil })
    }
}

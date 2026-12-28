import CLoomBridge
import Foundation

public enum ChartType: String, CaseIterable, Hashable {
    case line
    case area
    case stackedArea
    case bars
    case stackedBars
    case percent
    case step
    case pie

    public static func parse(_ raw: String) -> ChartType {
        switch raw {
        case "line", "lines", "twoAxis", "two_axis": return .line
        case "area", "filled", "lineArea": return .area
        case "stackedArea", "stacked_area": return .stackedArea
        case "bars", "groupedBars", "grouped_bars": return .bars
        case "stackedBars", "stacked_bars", "bar": return .stackedBars
        case "percent", "percentArea", "percent_area": return .percent
        case "step", "stepBars", "step_bars", "hourlyStep", "twoAxisStep": return .step
        case "pie": return .pie
        default: return .line
        }
    }

    public var startsAtZero: Bool {
        switch self {
        case .bars, .stackedBars, .stackedArea, .percent: return true
        case .line, .area, .step, .pie: return false
        }
    }

    public var isBar: Bool {
        self == .bars || self == .stackedBars
    }

    public var usesTrailingBuckets: Bool {
        isBar || self == .step
    }

    var number: UInt32 { UInt32(Self.allCases.firstIndex(of: self) ?? 0) }

    public func leadingInterval(step: Double) -> Double { usesTrailingBuckets ? step : 0 }
}

public enum ChartXFormat: String, Hashable, CaseIterable {
    case auto
    case day
    case hour
    case minutes5
    case timeOfDay

    var number: UInt32 { UInt32(Self.allCases.firstIndex(of: self) ?? 0) }

    public static func parse(_ raw: String) -> ChartXFormat {
        switch raw {
        case "day", "daily", "date": return .day
        case "hour", "hourly": return .hour
        case "minutes5", "min5", "5min": return .minutes5
        case "timeOfDay", "hourOfDay", "hours": return .timeOfDay
        default: return .auto
        }
    }
}

public enum ChartVisualStyle: String, Hashable {
    case glass
    case classic
    case glassFill

    public static func parse(_ raw: String) -> ChartVisualStyle {
        switch raw {
        case "classic": return .classic
        case "glassFill", "glass_fill": return .glassFill
        default: return .glass
        }
    }

    public var isGlass: Bool { self != .classic }
}

public struct LoomChartStrings: Hashable {
    public var zoomOut: String = "Zoom Out"
    public var total: String = "Total"
    public var all: String = "All"
    public var revenueTon: String = "Revenue (TON)"
    public var revenueXtr: String = "Revenue"
    public var revenueUsd: String = "Revenue in USD"

    public static func parse(_ v: Value) -> LoomChartStrings {
        guard case let .record(r) = v else { return LoomChartStrings() }
        var out = LoomChartStrings()
        if let s = r["zoomOut"]?.asString, !s.isEmpty { out.zoomOut = s }
        if let s = r["total"]?.asString, !s.isEmpty { out.total = s }
        if let s = r["all"]?.asString, !s.isEmpty { out.all = s }
        if let s = r["revenueTon"]?.asString, !s.isEmpty { out.revenueTon = s }
        if let s = r["revenueXtr"]?.asString, !s.isEmpty { out.revenueXtr = s }
        if let s = r["revenueUsd"]?.asString, !s.isEmpty { out.revenueUsd = s }
        return out
    }
}

public struct ChartOptions: Hashable {
    public var dualAxis: Bool = false
    public var xFormat: ChartXFormat = .auto
    public var currency: String = ""
    public var rate: Double = 0
    public var zoomable: Bool = false
    public var zoomed: Bool = false
    public var zoomToPie: Bool = false
    public var header: Bool = true
    public var title: String = ""
    public var style: ChartVisualStyle = .glass
    public var animated: Bool = true
    public var loading: Bool = false
    public var skeletonSeries: Int = 0
    public var error: String = ""
    public var minRange: Double = 0.05
    public var paged: Bool = false
    public var strings: LoomChartStrings = LoomChartStrings()

    public init() {}

    public static func parse(_ v: Value) -> ChartOptions {
        guard case let .record(r) = v else { return ChartOptions() }
        var out = r["_base"].map(ChartOptions.parse) ?? ChartOptions()
        if let x = r["dualAxis"] { out.dualAxis = x.isTruthy }
        if let x = r["xFormat"]?.asString { out.xFormat = ChartXFormat.parse(x) }
        if let x = r["currency"]?.asString { out.currency = x }
        if let x = r["rate"]?.asDouble, x.isFinite { out.rate = x }
        if let x = r["zoomable"] { out.zoomable = x.isTruthy }
        if let x = r["zoomed"] { out.zoomed = x.isTruthy }
        if let x = r["zoomToPie"] { out.zoomToPie = x.isTruthy }
        if let x = r["header"] { out.header = x.isTruthy }
        if let x = r["title"]?.asString { out.title = x }
        if let x = r["style"]?.asString { out.style = ChartVisualStyle.parse(x) }
        if let x = r["animated"] { out.animated = x.isTruthy }
        if let x = r["loading"] { out.loading = x.isTruthy }
        if let x = r["skeletonSeries"]?.asInt { out.skeletonSeries = max(0, min(ChartData.seriesLimit, x)) }
        if let x = r["error"]?.asString { out.error = x }
        if let x = r["minRange"]?.asDouble, x.isFinite { out.minRange = max(0.005, min(1, x)) }
        if let x = r["paged"] { out.paged = x.isTruthy }
        if let x = r["strings"], case .record = x { out.strings = LoomChartStrings.parse(x) }
        return out
    }
}

public enum ChartRange {
    public static func parse(_ v: Value, minRange: Double = 0.005) -> ClosedRange<Double> {
        var lo = 0.0
        var hi = 1.0
        switch v {
        case let .list(items) where items.count >= 2:
            lo = items[0].asDouble ?? 0
            hi = items[1].asDouble ?? 1
        case let .record(r):
            lo = (r["lower"] ?? r["min"] ?? r["start"])?.asDouble ?? 0
            hi = (r["upper"] ?? r["max"] ?? r["end"])?.asDouble ?? 1
        default:
            return 0.0...1.0
        }
        let range = loom_charts_range(lo, hi, minRange)
        return range.x...range.y
    }
}

public struct ChartRangeSelection {
    private var external = 0.0...1.0
    private var interaction: ClosedRange<Double>?
    private var savedOverview: ClosedRange<Double>?
    private var wasZoomed = false

    public var range: ClosedRange<Double> { interaction ?? external }

    public mutating func configure(_ range: ClosedRange<Double>, zoomed: Bool, changedData: Bool) {
        if zoomed != wasZoomed {
            if zoomed {
                savedOverview = interaction
                interaction = nil
            } else {
                interaction = savedOverview
                savedOverview = nil
            }
        } else if changedData || range != external {
            interaction = nil
        }
        wasZoomed = zoomed
        external = range
    }

    public mutating func select(_ range: ClosedRange<Double>) {
        interaction = range
    }
}

public enum ChartVisibility {
    public static func parse(_ v: Value, series: [ChartSeries]) -> [Bool] {
        guard !series.isEmpty else { return [] }
        switch v {
        case .null:
            return [Bool](repeating: true, count: series.count)
        case let .list(items):
            if items.isEmpty { return [Bool](repeating: true, count: series.count) }
            if case .bool = items[0] {
                return series.indices.map { i in i < items.count ? items[i].isTruthy : true }
            }
            var ids = Set<String>()
            ids.reserveCapacity(items.count)
            for item in items {
                if let s = item.asString { ids.insert(s) }
            }
            if ids.isEmpty { return [Bool](repeating: true, count: series.count) }
            let mask = series.map { ids.contains($0.id) }
            return mask.contains(true) ? mask : [Bool](repeating: true, count: series.count)
        case let .record(rec):
            let mask = series.map { s in rec[s.id]?.isTruthy ?? true }
            return mask.contains(true) ? mask : [Bool](repeating: true, count: series.count)
        default:
            return [Bool](repeating: true, count: series.count)
        }
    }

    public static func visibleIds(series: [ChartSeries], mask: [Bool]) -> [String] {
        var ids: [String] = []
        ids.reserveCapacity(series.count)
        for (i, s) in series.enumerated() where i < mask.count && mask[i] {
            ids.append(s.id)
        }
        return ids
    }
}

public struct ChartBarBucket: Equatable {
    public var x: Double
    public var width: Double
    public var index: Int
    public var values: [Double]
}

public struct ChartVerticalScale: Equatable {
    var start = 0.0
    var step = 1.0
    var count = 0
    var intervals = 1
    var fractionDigits = 2

    public var range: ClosedRange<Double> { start...(start + step * Double(intervals)) }
}

public struct ChartYTick: Equatable {
    public var value: Double
    public var normalizedY: Double
    public var label: String
}

public struct ChartXTick: Equatable {
    public var x: Double
    public var index: Int
    public var label: String
}

public struct ChartHitResult: Equatable {
    public var index: Int
    public var x: Double
    public var normalizedX: Double
}

public struct ChartPieSlice: Equatable {
    public var seriesIndex: Int
    public var sum: Double
    public var fraction: Double
    public var startAngle: Double
    public var endAngle: Double
    public var percentText: String
}

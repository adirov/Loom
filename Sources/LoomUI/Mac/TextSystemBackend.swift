import Foundation
import LoomCore

extension TextSystem {
    private static let knownFieldMetrics = FieldMetricsCache()

    static func fieldMetrics(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat)? {
        knownFieldMetrics.metrics(name: font.fontName, size: font.pointSize) {
            Thread.isMainThread ? LoomCoreTextBackend.singleLineFieldMetrics(font) : nil
        }
    }

    static func controlSize(_ element: Element, maxWidth: CGFloat, theme: LoomTheme) -> CGSize? {
        switch element.kind {
        case .tokenField: return LoomTokenFieldControl.measure(element, maxWidth: maxWidth, theme: theme)
        #if !LOOM_NO_SWIFT_ENGINE
        case .chartLegend: return ChartLegendLayer.measure(element, maxWidth: maxWidth)
        case .chart: return ChartLegendLayer.measureChart(element, maxWidth: maxWidth)
        #endif
        default: return nil
        }
    }

    static func naturalSymbolSize(_ style: borrowing Style, font: FontSpec) -> CGSize? { LoomSymbolStyle.naturalSize(style, font: font) }
}

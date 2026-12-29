import CLoomBridge
import Foundation

public enum LoomEditorWindowStyle {
    public static let headerHeight: CGFloat = 46
    public static let trafficLightInset: CGFloat = 78
}

public enum LoomPreviewFrameStyle: Equatable {
    case none
    case sheet
    case floatingPanel
    case sidePanel
    case widget
}

public enum LoomPreviewDevicePreset: String, CaseIterable, Equatable {
    case fit
    case compact320
    case sheet380
    case panel480
    case wide640
    case floatingPanel
    case sidePanel
    case widgetCompact
    case widgetLarge

    public var title: String {
        switch self {
        case .fit: return "Fit"
        case .compact320: return "320 pt"
        case .sheet380: return "380 pt"
        case .panel480: return "480 pt"
        case .wide640: return "640 pt"
        case .floatingPanel: return "Floating Panel"
        case .sidePanel: return "Side Panel"
        case .widgetCompact: return "Widget Small"
        case .widgetLarge: return "Widget Large"
        }
    }

    public var shortTitle: String {
        switch self {
        case .fit: return "Fit"
        case .compact320: return "320"
        case .sheet380: return "380"
        case .panel480: return "480"
        case .wide640: return "640"
        case .floatingPanel: return "Panel"
        case .sidePanel: return "Side"
        case .widgetCompact: return "Widget S"
        case .widgetLarge: return "Widget L"
        }
    }

    public var symbolName: String {
        switch self {
        case .fit: return "arrow.up.left.and.arrow.down.right"
        case .compact320, .sheet380, .panel480, .wide640: return "rectangle.inset.filled"
        case .floatingPanel: return "macwindow"
        case .sidePanel: return "sidebar.right"
        case .widgetCompact, .widgetLarge: return "square.grid.2x2"
        }
    }

    var stageID: UInt8 {
        switch self {
        case .fit: return 0
        case .compact320: return 1
        case .sheet380: return 2
        case .panel480: return 3
        case .wide640: return 4
        case .floatingPanel: return 5
        case .sidePanel: return 6
        case .widgetCompact: return 7
        case .widgetLarge: return 8
        }
    }

    public var size: CGSize? {
        let device = loom_code_device(stageID)
        return device.sized ? CGSize(width: device.width, height: device.height) : nil
    }

    public var frameStyle: LoomPreviewFrameStyle {
        let styles: [LoomPreviewFrameStyle] = [.none, .sheet, .floatingPanel, .sidePanel, .widget]
        return styles[Int(loom_code_device(stageID).style)]
    }
}

public final class LoomEditorLayoutStore {
    public static var shared = LoomEditorLayoutStore()

    private let defaults: UserDefaults
    private let prefix: String

    public init(defaults: UserDefaults = .standard, prefix: String = "LoomDeveloperWindow.v3.") {
        self.defaults = defaults
        self.prefix = prefix
    }

    private func key(_ name: String) -> String { prefix + name }

    private func clampedCGFloat(forKey name: String, default fallback: CGFloat, in range: ClosedRange<CGFloat>) -> CGFloat {
        let value = defaults.double(forKey: key(name))
        return value > 0 ? min(range.upperBound, max(range.lowerBound, CGFloat(value))) : fallback
    }

    private func setClampedCGFloat(_ value: CGFloat, forKey name: String, in range: ClosedRange<CGFloat>) {
        defaults.set(Double(min(range.upperBound, max(range.lowerBound, value))), forKey: key(name))
    }

    public var sidebarWidth: CGFloat {
        get { clampedCGFloat(forKey: "sidebarWidth", default: 260, in: 228...360) }
        set { setClampedCGFloat(newValue, forKey: "sidebarWidth", in: 228...360) }
    }

    public var sidebarCollapsed: Bool {
        get { defaults.bool(forKey: key("sidebarCollapsed")) }
        set { defaults.set(newValue, forKey: key("sidebarCollapsed")) }
    }

    public var editorFraction: CGFloat {
        get { clampedCGFloat(forKey: "editorFraction", default: 0.48, in: 0.24...0.76) }
        set { setClampedCGFloat(newValue, forKey: "editorFraction", in: 0.24...0.76) }
    }

    public var bottomPanelHeight: CGFloat {
        get { clampedCGFloat(forKey: "bottomPanelHeight", default: 210, in: 120...480) }
        set { setClampedCGFloat(newValue, forKey: "bottomPanelHeight", in: 120...480) }
    }

    public var bottomPanelCollapsed: Bool {
        get { defaults.bool(forKey: key("bottomPanelCollapsed")) }
        set { defaults.set(newValue, forKey: key("bottomPanelCollapsed")) }
    }

    public var selectedBottomTab: String {
        get { defaults.string(forKey: key("selectedBottomTab")) ?? "state" }
        set { defaults.set(newValue, forKey: key("selectedBottomTab")) }
    }

    public var minimapVisible: Bool {
        get { defaults.bool(forKey: key("minimapVisible")) }
        set { defaults.set(newValue, forKey: key("minimapVisible")) }
    }

    public var previewPreset: LoomPreviewDevicePreset {
        get { defaults.string(forKey: key("previewPreset")).flatMap(LoomPreviewDevicePreset.init(rawValue:)) ?? .fit }
        set { defaults.set(newValue.rawValue, forKey: key("previewPreset")) }
    }

    public var previewZoom: CGFloat {
        get { clampedCGFloat(forKey: "previewZoom", default: 1.0, in: 0.5...2.0) }
        set { setClampedCGFloat(newValue, forKey: "previewZoom", in: 0.5...2.0) }
    }
}

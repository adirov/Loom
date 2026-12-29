import CLoomBridge
import Foundation

struct PreviewStageLayout: Equatable {
    let stage: CGRect
    let header: CGRect
    let body: CGRect
    let bodyBounds: CGRect
    let preview: CGRect
    let corner: CGFloat
    let bodyCorner: CGFloat

    init(bounds: CGSize, preset: LoomPreviewDevicePreset, previewWidth: CGFloat?, zoom: CGFloat) {
        let layout = loom_code_stage(bounds.width, bounds.height, preset.stageID, previewWidth ?? 0, previewWidth != nil, zoom)
        stage = layout.stage.rect
        header = layout.header.rect
        body = layout.body.rect
        bodyBounds = layout.bodyBounds.rect
        preview = layout.preview.rect
        corner = layout.corner
        bodyCorner = layout.bodyCorner
    }

    static func zoom(_ value: CGFloat) -> CGFloat {
        loom_code_zoom(value)
    }

    static func preset(forWidth width: CGFloat?, current: LoomPreviewDevicePreset) -> LoomPreviewDevicePreset? {
        let id = loom_code_preset(width ?? 0, width != nil, current.stageID)
        return LoomPreviewDevicePreset.allCases.first { $0.stageID == id }
    }

    static func inspectorLabel(size: CGSize, target: CGRect, in bounds: CGSize) -> CGRect {
        loom_code_inspector_label(size.width, target.origin.x, target.origin.y, target.size.width, target.size.height, bounds.width, bounds.height).rect
    }

    static func performanceLabel(width: CGFloat, in bounds: CGSize) -> CGRect {
        loom_code_performance_label(width, bounds.width, bounds.height).rect
    }
}

extension LoomCodeFrame {
    var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

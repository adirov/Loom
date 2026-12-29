import Foundation
import LoomCore

typealias LoomPipelineHost = LoomPageLayers

final class LoomPipeline {
    let textSystem: TextSystem
    let layoutEngine: LoomHostLayout
    let renderer: LoomPipelineHost
    var scale: CGFloat { renderer.scale }

    static let shapingQueue = DispatchQueue(label: "loom.text.shape", qos: .userInitiated)
    private static var startedTextPreparation = false
    private let mediaDataObserver: NSObjectProtocol

    init(document: Document, theme: LoomTheme, renderer: LoomPipelineHost, trust: LoomTrust, images: LoomImageSource?, hostedLayers: LoomHostedLayerFactory?,
         hostTextRegistry: LoomHostText?, fractionalFrames: Bool, scale: CGFloat?, pagers: Bool) {
        LoomPipeline.prepareText(for: document)
        textSystem = TextSystem(theme: theme, hostTextRegistry: hostTextRegistry)
        (textSystem.hostTextTrust, textSystem.images) = (trust, images)
        layoutEngine = LoomHostLayout(measurer: textSystem)
        self.renderer = renderer
        renderer.fractionalFrames = LoomPipelinePolicy.usesFractionalFrames(requested: fractionalFrames, document: document)
        layoutEngine.fractionalFrames = renderer.fractionalFrames
        if let scale { renderer.scale = scale; layoutEngine.scale = scale }
        textSystem.scale = renderer.scale
        (renderer.textSystem, renderer.pagers, renderer.trust) = (textSystem, pagers, trust)
        (renderer.images, renderer.hostedLayers) = (images, hostedLayers)
        mediaDataObserver = NotificationCenter.default.addObserver(forName: LoomMediaData.didChange, object: nil, queue: nil) { [weak renderer] notification in
            guard let renderer, let id = LoomPipelineMediaNotification.changedDataID(
                hasHostedLayers: renderer.hostedLayers != nil, userInfoValue: notification.userInfo?[LoomMediaData.changedIDKey]) else { return }
            renderer.reloadHostedMedia(dataID: id)
        }
    }

    deinit { NotificationCenter.default.removeObserver(mediaDataObserver) }

    static func prepareText(for document: Document) {
        guard let emphasized = LoomPipelinePolicy.textPreparationPlan(alreadyStarted: startedTextPreparation, document: document) else { return }
        startedTextPreparation = true
        shapingQueue.async { TextSystem.prepareGlyphDrawing(emphasized: emphasized) }
    }

    @discardableResult
    func setScale(_ scale: CGFloat, root: Element) -> Bool {
        guard LoomPipelinePolicy.shouldUpdateScale(current: renderer.scale, next: scale) else { return false }
        (renderer.scale, layoutEngine.scale, textSystem.scale) = (scale, scale, scale)
        return true
    }

    func recolor(_ theme: LoomTheme, root: Element) -> LoomRecolorResult {
        (textSystem.theme, renderer.theme) = (theme, theme)
        (renderer.hostView as? LoomView)?.invalidateRenderedText()
        return LoomRecolorResult()
    }

    func retheme(_ next: LoomTheme, runtime: LoomRustSession, keepsLayout: Bool, beforeRenderer: () -> Void = {}) {
        textSystem.theme = next
        textSystem.reset()
        beforeRenderer()
        renderer.theme = next
    }

    static func touchSubtree(_ e: Element) {
        e.forEachDescendant { $0.touched = true }
        e.touched = true
    }
}

extension LoomThemeChange {
    init(from old: LoomTheme, to next: LoomTheme) {
        self.init(sameFonts: next.sameFonts(old), sameFontFamily: next.nativeFonts == old.nativeFonts && next.fontFamily == old.fontFamily,
                  sameImageScale: next.imageScale == old.imageScale, sameSegments: next.compactSegmentStyle == old.compactSegmentStyle,
                  sameFilter: next.colorFilter == old.colorFilter)
    }
}

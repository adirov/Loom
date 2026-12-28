import Foundation
import LoomCore

#if LOOM_NO_SWIFT_ENGINE
typealias LoomPipelineHost = LoomPageLayers
#else
typealias LoomPipelineHost = Renderer
#endif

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
        #if !LOOM_NO_SWIFT_ENGINE
        if !hasLivePage { root.invalidateSubtreeLayout(); renderer.rescale(root) }
        #endif
        return true
    }

    func recolor(_ theme: LoomTheme, root: Element) -> LoomRecolorResult {
        (textSystem.theme, renderer.theme) = (theme, theme)
        #if !LOOM_NO_SWIFT_ENGINE
        if !hasLivePage {
            var result = renderer.recolor()
            result.reshaped += adoptUndrawnText(root, identity: theme.identity)
            return result
        }
        #endif
        (renderer.hostView as? LoomView)?.invalidateRenderedText()
        return LoomRecolorResult()
    }

    func retheme(_ next: LoomTheme, runtime: LoomRuntime, keepsLayout: Bool, beforeRenderer: () -> Void = {}) {
        textSystem.theme = next
        textSystem.reset()
        beforeRenderer()
        #if LOOM_NO_SWIFT_ENGINE
        renderer.theme = next
        #else
        let plan = LoomPipelinePolicy.rethemePlan(currentImageScale: renderer.theme.imageScale, nextImageScale: next.imageScale, keepsLayout: keepsLayout)
        renderer.theme = next
        guard !hasLivePage else { return }
        let root: Element = runtime.root
        if plan.rescale { renderer.rescale(root) } else { renderer.detach(root) }
        if plan.touchSubtree { LoomPipeline.touchSubtree(root) }
        if plan.invalidateAllLayout { runtime.invalidateAllLayout() }
        LoomPipeline.invalidateThemedText(root, identity: next.identity)
        #endif
    }

    static func touchSubtree(_ e: Element) {
        e.forEachDescendant { $0.touched = true }
        e.touched = true
    }

    #if !LOOM_NO_SWIFT_ENGINE
    private var hasLivePage: Bool {
        guard let view = renderer.hostView as? LoomView else { return false }
        return view.rustDeferredLayout && view.rustOnly && view.rustPage?.isLive == true
    }

    private func adoptUndrawnText(_ root: Element, identity: Int) -> Int {
        var reshaped = 0
        root.forEachDescendant { e in
            guard let b = e.textLayout as? TextBox, textSystem.standsInForRegisteredText(b, e) || LoomPipelinePolicy.shouldInvalidateThemedText(
                themed: b.themed, hasHost: b.key.host != nil, boxPaletteIdentity: b.paletteIdentity, targetIdentity: identity) && !textSystem.adopt(b) else { return }
            e.invalidateLayout()
            e.dirty.insert(.layout)
            reshaped += 1
        }
        return reshaped
    }

    private static func invalidateThemedText(_ root: Element, identity: Int) {
        root.forEachDescendant { e in
            guard let b = e.textLayout as? TextBox, LoomPipelinePolicy.shouldInvalidateThemedText(
                themed: b.themed, hasHost: b.key.host != nil, boxPaletteIdentity: b.paletteIdentity, targetIdentity: identity) else { return }
            e.invalidateLayout()
            e.dirty.insert(.layout)
        }
    }
    #endif
}

extension LoomThemeChange {
    init(from old: LoomTheme, to next: LoomTheme) {
        self.init(sameFonts: next.sameFonts(old), sameFontFamily: next.nativeFonts == old.nativeFonts && next.fontFamily == old.fontFamily,
                  sameImageScale: next.imageScale == old.imageScale, sameSegments: next.compactSegmentStyle == old.compactSegmentStyle,
                  sameFilter: next.colorFilter == old.colorFilter)
    }
}

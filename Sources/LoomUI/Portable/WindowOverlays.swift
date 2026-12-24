import Foundation
import LoomCore

public final class LoomWindowOverlay {
    public let view: LoomView
    public private(set) weak var presenter: LoomView?
    public private(set) var isClosed = false

    init(view: LoomView, presenter: LoomView) {
        self.view = view
        self.presenter = presenter
        view.hostHitTest = { _, _ in nil }
        view.backgroundToken = "clear"
        view.acceptsFocus = false
    }

    func attach() -> Bool {
        guard let presenter, let content = presenter.window?.contentView else { return false }
        view.theme = presenter.theme
        view.frame = content.bounds
        view.autoresizingMask = [.width, .height]
        content.addSubview(view, positioned: .above, relativeTo: nil)
        view.updateNow()
        return true
    }

    public func rect(ofElement id: String, in source: LoomView) -> CGRect? {
        guard let element = source.element(id: id) else { return nil }
        return view.convert(source.rect(of: element), from: source)
    }

    @discardableResult
    public func handOff(elementId: String, to presenter: LoomView, elementId target: String) -> Bool {
        guard let control = view.releaseNativeControl(id: elementId) else { return false }
        return presenter.adoptNative(control, forElementId: target)
    }

    public func syncTheme() {
        if let presenter { view.theme = presenter.theme }
    }

    public func close() {
        guard !isClosed else { return }
        isClosed = true
        view.removeFromSuperview()
        presenter?.windowOverlays.removeAll { $0 === self }
    }
}

extension LoomView {
    @discardableResult
    public func presentWindowOverlay(_ document: Document, initialState: [String: Value] = [:], images: LoomImageSource? = nil,
                                     media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil,
                                     trust overlayTrust: LoomTrust? = nil) -> LoomWindowOverlay? {
        guard window != nil else { return nil }
        let view = LoomView(document: document, theme: theme, initialState: initialState, images: images, media: media, layers: layers,
                            trust: min(overlayTrust ?? trust, trust))
        let overlay = LoomWindowOverlay(view: view, presenter: self)
        guard overlay.attach() else { return nil }
        windowOverlays.append(overlay)
        return overlay
    }

    func closeWindowOverlays() {
        let overlays = windowOverlays
        windowOverlays.removeAll()
        for overlay in overlays { overlay.close() }
    }
}

import Foundation
import LoomCore

extension LoomView {
    func childDocumentControl(of e: Element) -> LoomChildDocumentControl? { natives[ObjectIdentifier(e)] as? LoomChildDocumentControl }

    func syncChildDocumentHooks() {
        if let register = LoomChildDocumentPolicy.mediaRegistration(hasDocuments: !childDocuments.isEmpty, hasFactory: media != nil) {
            if register { renderer.nativeKinds.insert(.media) } else { renderer.nativeKinds.remove(.media) }
        }
        textSystem.measureChildDocument = childDocuments.isEmpty ? nil : { [weak self] element, maxWidth in self?.measureChildDocument(element, maxWidth: maxWidth) }
    }

    func replaceChildDocument(for e: Element) {
        if let control = releaseNativeControl(for: e) {
            control.mountHost.removeFromSuperview()
            releasedNatives.remove(e)
        }
    }

    func redrawAll() {
        discardDrawing(runtime.root)
        update(force: true)
    }
}

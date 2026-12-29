import Foundation
import LoomCore

extension TextSystem: LoomRustMeasurer {
    package func pageMeasurement(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? { measurement(kind, request) }

    func measurement(_ kind: UInt32, _ request: LoomRustReader, keeping kept: LoomRustSpans? = nil) -> [UInt8]? {
        var request = request
        switch kind {
        case 0:
            guard let width = request.double(), request.integer(8) != nil else { return nil }
            var fallback = request, style = Style()
            guard let leaf = request.readLeaf(into: &style, keeping: kept) else { return nil }
            let maxWidth: CGFloat = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
            let size: CGSize, broke: Bool?
            if !style.hasCounter {
                let box = self.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: maxWidth)
                (size, broke) = (box.size, self.textBrokeLines(box))
            } else {
                guard let rows = fallback.rows(), let made = Element.detached(rows, vectors: [], contentOnly: true) else { return nil }
                (size, broke) = withExtendedLifetime(made.ancestors) { (self.measureText(made.element, maxWidth: maxWidth), self.textBrokeLines(made.element)) }
            }
            var out = LoomRustPacket.size(size); out[5] = 3; out.append(broke == true ? 2 : broke == false ? 1 : 0); return out
        case 1: var style = Style(); return request.readLeaf(into: &style).map { LoomRustPacket.size(self.imageSize(style, font: $0.font)) }
        case 10:
            guard let height = request.double(), let leaf = request.hostedLeaf() else { return nil }
            let baseline: CGFloat?
            if leaf.kind == .textField { baseline = self.fieldBaseline(leaf, height: height) }
            else {
                _ = self.measureText(leaf, maxWidth: .greatestFiniteMagnitude)
                baseline = self.firstBaseline(leaf)
            }
            return baseline.map { LoomRustPacket.size(CGSize(width: 0, height: $0)) }
        default: return nil
        }
    }
}

extension LoomHostLayout {
    func placePage(_ runtime: LoomRustSession, in size: CGSize) -> Bool {
        guard let page = detachedPage(runtime, size: size), var reader = page.handle?.observe([.string("openingFrames")]) else { return false }
        return LoomRustPage.adoptFrame(runtime.root, &reader) && reader.isAtEnd
    }
}

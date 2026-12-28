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

extension LoomLayoutState {
    private func query(_ runtime: LoomRuntime, _ request: [Value], size: CGSize? = nil) -> LoomRustReader? {
        guard let text = measurer as? TextSystem else { return nil }
        let slots = runtime.slots.enumerated().map { Value.list([.int($0.offset), $0.element]) }
        return text.query(runtime.document, environment: runtime.environment ?? DefaultEnvironment(), slots: slots, trust: runtime.trust, request: request, size: size, rtl: rightToLeft, runtime: runtime, bindings: LoomRustSession.bindings(runtime))
    }

    func measureOffscreen(_ runtime: LoomRuntime, _ limit: CGSize) -> CGSize {
        var reader = query(runtime, [.string("measure"), .double(limit.width.isFinite ? Double(limit.width) : -1), .double(limit.height.isFinite ? Double(limit.height) : -1)])
        return reader?.size() ?? runtime.root.frame.size
    }

    #if LOOM_NO_SWIFT_ENGINE
    func measurePage(_ runtime: LoomRuntime, _ limit: CGSize) -> CGSize { measureOffscreen(runtime, limit) }
    func placePage(_ runtime: LoomRuntime, in size: CGSize) -> Bool {
        guard var reader = query(runtime, [.string("openingFrames")], size: size) else { return false }
        return LoomRustPage.adoptFrame(runtime.root, &reader) && reader.isAtEnd
    }
    #endif
}

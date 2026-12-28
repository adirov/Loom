import CLoomMacDisplay
import Foundation
import LoomBridge
import LoomCore

protocol LoomRustMeasurer: AnyObject { func measurement(_ kind: UInt32, _ request: LoomRustReader, keeping kept: LoomRustSpans?) -> [UInt8]? }

extension TextSystem: LoomRustMeasurer {
    private static let hostKey = "Loom.OffscreenHost"
    private static let ask: LoomRustAsk = { _, kind, request, length in
        guard let (text, environment, runtime) = Thread.current.threadDictionary[TextSystem.hostKey] as? (TextSystem, LoomEnvironment, LoomRuntime?) else { return }
        var bytes = [UInt8](repeating: 0, count: length)
        guard LoomRustRead(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        if kind == 2 {
            guard let name = reader.text(), let args = reader.values() else { return }
            answer = runtime?.answer(function: name, args).map { LoomRustPacket($0).bytes }
        } else if kind == 3 {
            guard let code = reader.byte().flatMap(Builtin.init(rawValue:)), code == .l10n || code == .l10nPlural,
                  let args = reader.values(), var key = args.first?.text else { return }
            if code == .l10nPlural, !key.hasSuffix("_other") { key += "_other" }
            let value = args.count == 1 ? environment.localized(key) : environment.formatted(key, Array(args.dropFirst()))
            answer = value.map { LoomRustPacket(.string($0)).bytes }
        } else { answer = text.measurement(kind, reader) }
        if let answer { _ = LoomRustReply(request, answer, answer.count) }
    }

    fileprivate func query(_ document: Document, environment: LoomEnvironment, slots: [Value], trust: LoomTrust, request: [Value], size: CGSize? = nil, rtl: Bool = false, runtime: LoomRuntime? = nil) -> LoomRustReader? {
        let thread = Thread.current.threadDictionary, previous = thread[Self.hostKey]
        thread[Self.hostKey] = (self, environment, runtime)
        defer { thread[Self.hostKey] = previous }
        let surface: Value = .list([.double(Double(size?.width ?? 0)), .double(Double(size?.height ?? 0)), .int(0), .int(1), .double(Double(scale)), .int(rtl ? 2 : 0), .null, .int(0)])
        let fields = [surface, runtime.map(LoomRustSession.bindings) ?? .list([]), .list(slots), .record([:]), .null]
        let config = LoomRustPacket(.list(size == nil ? fields + [.bool(true)] : fields), compact: true).bytes
        let data = document.memoized("offscreenBytes") { [UInt8](document.withoutBehaviour().encoded()) }
        return LoomRustHandle(LoomRustOpenPage(data, data.count, UInt32(trust.rawValue), config, config.count, 0, Self.ask))?.observe(request)
    }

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

    public func inspectLayout(document: Document, state: [String: Value], environment: LoomEnvironment, trust: LoomTrust, maxWidth: CGFloat,
                              _ visit: (String, CGRect, Bool, String?, FontSpec) -> Void) -> CGSize? {
        let slots = state.compactMap { name, value in document.slot(named: name).map { Value.list([.int($0), value]) } }
        guard var result = query(document, environment: environment, slots: slots, trust: trust, request: [.string("offscreen"), .double(maxWidth)]), let size = result.size() else { return nil }
        while !result.isAtEnd {
            guard let rect = result.rect(), let leaf = result.byte(), let id = result.text(), let n = result.count(), var data = result.slice(n) else { return nil }
            var style = Style()
            if n == 0 { visit(id, rect, leaf != 0, nil, style.font) }
            else if let label = data.readLeaf(into: &style) { visit(id, rect, leaf != 0, style.text, label.font) }
            else { return nil }
        }
        return size
    }
}

extension LoomLayoutState {
    private func query(_ runtime: LoomRuntime, _ request: [Value], size: CGSize? = nil) -> LoomRustReader? {
        guard let text = measurer as? TextSystem else { return nil }
        let slots = runtime.slots.enumerated().map { Value.list([.int($0.offset), $0.element]) }
        return text.query(runtime.document, environment: runtime.environment ?? DefaultEnvironment(), slots: slots, trust: runtime.trust, request: request, size: size, rtl: rightToLeft, runtime: runtime)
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

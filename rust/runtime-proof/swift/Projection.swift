import Foundation
import LoomCore
import LoomGeometry
import LoomUI
@_spi(LoomDesktop) import LoomTools

func bits(_ x: Double) -> String {
    let digits = String(x.bitPattern, radix: 16)
    return "d" + String(repeating: "0", count: 16 - digits.count) + digits
}

func string(_ s: String) -> String { "s" + Data(s.utf8).base64EncodedString() }
func list(_ fields: [String]) -> String { "[" + fields.joined(separator: ",") + "]" }
func overlap(_ a: CGRect, _ b: CGRect) -> CGRect? {
    #if canImport(CoreGraphics)
    return a.intersects(b) ? a.intersection(b) : nil
    #else
    let x = max(a.minX, b.minX), y = max(a.minY, b.minY)
    let width = min(a.maxX, b.maxX) - x, height = min(a.maxY, b.maxY) - y
    return width > 0 && height > 0 ? CGRect(x: x, y: y, width: width, height: height) : nil
    #endif
}
func rect(_ r: CGRect) -> String { list([r.origin.x, r.origin.y, r.width, r.height].map { bits($0) }) }
func value(_ v: Value) -> String {
    switch v {
    case .null: return "n"
    case let .bool(b): return b ? "t" : "f"
    case let .int(i): return "i\(i)"
    case let .double(d): return bits(d)
    case let .string(s): return string(s)
    case let .list(items): return list(items.map(value))
    case let .record(fields):
        return "r" + list(fields.sorted { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }.map { list([string($0.key), value($0.value)]) })
    case let .spans(s): return "p" + value(s.asValueList())
    }
}

final class FixedMeasure: TextMeasurer {
    #if !canImport(CoreText)
    static let queries = ["text.measure", "text.size", "text.drawingSize"].map { name in
        (name, { (args: [Value], _: LoomEnvironment?) -> Value in
            guard let source = args.first, !source.isNull else { return .null }
            let text = source.asString ?? LoomSpans.plainText(source), drawn = name == "text.drawingSize"
            guard !text.isEmpty else { return LoomTextMeasure.sizeValue(0, 0, lines: drawn ? nil : 0) }
            let width = drawn ? .greatestFiniteMagnitude : LoomTextMeasure.width(args.count > 2 ? args[2] : nil)
            let limit = drawn ? nil : args.count > 3 ? args[3].asInt : nil
            let size = cells(text, maxWidth: width, lineLimit: limit ?? 0)
            return LoomTextMeasure.sizeValue(size.width, size.height, lines: drawn ? nil : Int(size.height) / 16)
        })
    }
    #endif

    func measureText(_ e: Element, maxWidth: CGFloat) -> CGSize {
        Self.cells(e.style.spans.isNull ? e.style.text : LoomSpans.plainText(e.style.spans), maxWidth: maxWidth, lineLimit: e.style.lineLimit)
    }

    static func cells(_ text: String, maxWidth: CGFloat, lineLimit: Int) -> CGSize {
        let columns = max(1, min(1_000_000, Int(min(8_000_000, max(0, maxWidth)) / 8)))
        let lengths = text.split(separator: "\n", omittingEmptySubsequences: false).map { $0.utf16.count }
        let rows = lengths.reduce(0) { $0 + max(1, ($1 + columns - 1) / columns) }
        return CGSize(width: min(columns, lengths.max() ?? 0) * 8, height: min(rows, lineLimit > 0 ? lineLimit : rows) * 16)
    }
    func imageSize(_ e: Element) -> CGSize { CGSize(width: 16, height: 16) }
}

final class ProofSurface: LoomViewSurface, LoomSurfaceControls {
    static var input: ((String, [Value]) -> Void)?
    var controls: LoomSurfaceControls? { self }
    weak var focused: Element?
    var secrets = [String: String]()
    func pinShift(_ e: Element) -> CGFloat { e.parent?.pinnedRow?.row === e ? e.parent?.pinnedRow?.dy ?? 0 : 0 }
    func openMenu(of e: Element, at local: CGPoint?) -> Bool {
        guard let owner = e.menuOwner, let action = owner.style.onMenu else { return false }
        let frame = LoomFocusTraversal.absoluteFrame(e), target = LoomFocusTraversal.absoluteFrame(owner)
        let x = frame.minX + (local?.x ?? frame.width / 2), y = frame.minY + (local?.y ?? frame.height / 2)
        let args: [Value] = owner.style.menuPoint ? [.double(x - target.minX),.double(y - target.minY),.double(x),.double(y),.int(-1)] : []
        Self.input?("menu", [.string(e.style.id)] + args)
        session.runtime.perform(action: action, on: owner, arguments: args, directInput: true)
        return true
    }
    func focus(on e: Element) {
        Self.input?("focus", focused === e ? [] : [.string(e.style.id), focused.map { .string($0.style.id) } ?? .null])
        if let old = focused, old !== e, let action = old.style.onFocus { session.runtime.perform(action: action, on: old, arguments: [.bool(false),.bool(false),.bool(true)]) }
        if focused !== e, let action = e.style.onFocus { session.runtime.perform(action: action, on: e, arguments: [.bool(true),.bool(true),.bool(true)]) }
        focused = e
    }
    func press(_ key: String) -> Bool {
        guard let chord = LoomKeyChord(key) else { return false }
        let name = LoomKeyNames.navigation(chord.keyCode) ?? chord.key
        let modifiers = chord.modifiers.names
        if let e = focused, let id = LoomFocusTraversal.fieldId(e), session.runtime.handle("fieldKey", [.string(name),.string(id),.bool(false)]) {
            Self.input?("handle", [.string("fieldKey"),.string(name),.string(id),.bool(false)])
            return true
        }
        let args: [Value] = [.string(name), modifiers, .bool(false)]
        let handled = session.runtime.handle("key", args)
        Self.input?(handled ? "handle" : "observe", [.string("key")] + args)
        return true
    }
    func type(_ text: String, intoSecretField e: Element) -> Bool {
        focus(on: e)
        secrets[e.style.secretField, default: ""] += text
        return session.runtime.write(.int(secrets[e.style.secretField]?.count ?? 0), to: e)
    }
    func select(_ index: Int, in e: Element) -> Bool {
        guard !e.style.disabled, !e.isInBusySubtree else { return false }
        if Double(index) != e.style.value { _ = session.runtime.write(.int(index), to: e) }
        if let action = e.style.onTap { session.runtime.perform(action: action, on: e, arguments: [.int(index)], directInput: true) }
        return true
    }
    func move(_ e: Element, to index: Int) -> String? {
        guard !e.isInBusySubtree, let (loop,row) = e.reorderableRow, let from = loop.reorderIndex(of: row),
              loop.movableRange(around: from)?.contains(index) == true else { return "invalid move" }
        if index == from { return nil }
        guard session.runtime.moveRow(loop, from: from, to: index) else { return "move refused" }
        session.runtime.performMove(loop, from: from, to: index)
        return nil
    }
    let session: LoomLayoutSession
    let measure = FixedMeasure()
    var inputCaptureHint: String?
    init(_ request: LoomViewSurfaceRequest) {
        session = LoomLayoutSession(document: request.document, state: request.state, measurer: measure, environment: request.environment,
                                    libraries: request.context.libraries, trust: request.trust, maximumElements: request.context.maximumElements,
                                    visibleRowsOnly: request.context.virtualizesLists)
    }
    func wear(_ theme: LoomTheme) {}
}

private struct TextItem: FlatText {
    let text: String
    let size: CGSize
    let spans: Value
}
private struct Palette: FlatTheme {
    let theme: LoomTheme
    func color(_ ref: ColorRef?, default token: String) -> LoomColor { theme.color(ref, default: token) }
    func colorOrNil(_ ref: ColorRef?) -> LoomColor? { theme.colorOrNil(ref) }
    func resolvedImageScale(fallback: CGFloat) -> CGFloat { 1 }
    func image(for e: Element, size: CGSize, scale: CGFloat) -> LoomPixelImage? { nil }
    static func faded(_ c: LoomColor, by opacity: CGFloat) -> LoomColor { c.copy(alpha: c.alpha * opacity) ?? c }
    static func drawnCorners(_ s: ElementStyle) -> Value? { s.corners.isNull ? nil : s.corners }
    static func text(_ e: Element, refreshedBy shaper: FixedMeasure?) -> TextItem? {
        TextItem(text: e.style.text, size: shaper?.measureText(e, maxWidth: e.frame.width) ?? .zero, spans: e.style.spans)
    }
    static func prepared(_ vector: LoomVector) -> CGSize { vector.size }
}

private func fieldSurface(_ e: Element, in bounds: CGRect, theme: LoomTheme) -> (color: LoomColor, radius: CGFloat)? {
    guard e.kind == .searchField || e.kind == .textField else { return nil }
    let token = e.kind == .searchField && theme.colors["searchField"] != nil ? "searchField" : "surface"
    let radius = e.kind == .searchField ? bounds.height / 2 : min(6, min(bounds.width, bounds.height) / 2)
    return (theme.color(e.style.background, default: token), e.style.cornerRadius == 0 && e.style.corners.isNull ? radius : e.style.cornerRadius)
}

private func color(_ c: LoomColor) -> String { list((LoomTheme.srgbComponents(c) ?? []).map(bits)) }
private func op(_ command: FlatOp<Palette>) -> String {
    switch command {
    case let .fill(r,c,radius,ellipse): return list([ellipse ? "ellipse" : "fill",rect(r),color(c),bits(radius)])
    case let .drawnFill(r,c,corners): return list(["corners",rect(r),color(c),value(corners)])
    case let .stroke(r,c,w,radius): return list(["stroke",rect(r),color(c),bits(w),bits(radius)])
    case let .text(r,t,c,i,a): return list(["text",rect(r),color(c),string(t.text),value(t.spans),bits(t.size.width),bits(t.size.height),bits(i.top),bits(i.leading),bits(i.bottom),bits(i.trailing),string(String(describing: a))])
    case let .vector(r,v,_,c,t): return list(["vector",rect(r),"b" + Data(v.encoded()).base64EncodedString(),color(c),t.map(color) ?? "n"])
    case let .image(r,_,mode,scale,opacity,radius): return list(["image",rect(r),string(mode),bits(scale),bits(opacity),bits(radius)])
    case let .translucent(r,a,ops): return list(["group",rect(r),bits(a),list(ops.map(op))])
    }
}

private struct Reader: LoomAccessibilityReader {
    let hasAdjustables: Bool
    let readsSensitive = false
    func pressAction(for e: Element) -> Int32? { e.style.onAccessibilityPress }
    func isReadable(_ e: Element) -> Bool { e.kind.isFieldInput }
    func offersTextActions(_ e: Element) -> Bool { false }
    func styledText(_ e: Element) -> LoomAccessibilityText? {
        guard e.kind == .text, !e.style.markdown.isEmpty || !e.style.spans.isNull else { return nil }
        let text = e.textRuns.rich
        return (text.string as NSString, text.links)
    }
    func secretText(_ e: Element) -> String? { nil }
    func readsParts(of e: Element) -> Bool { true }
    func shownChoice(_ e: Element) -> Bool { e.style.value != 0 }
    func shownStep(_ e: Element, count: Int) -> Int { LoomStepSliderGeometry.index(of: e.style.value, count: count) }
    func shownChart(_ e: Element) -> ChartAccessibility { ChartAccessibility(unmounted: e) }
    func fieldValue(_ e: Element) -> String? { e.style.secure ? nil : e.style.text }
}

func paintChildren(_ e: Element, lifted: Element?) -> [Element] {
    guard e.raisesChildren else { return e.children }
    func gather(_ child: Element) -> [Element] {
        if !child.kind.isTransparent || child.style.zIndex != 0 || child === lifted || child.parent === lifted { return [child] }
        return child.style.hidden ? [] : child.children.flatMap(gather)
    }
    return Element.stackedByDepth(e.isPager ? e.children : e.children.flatMap(gather))
}

struct Snapshot {
    var calls = 0, events = 0
    mutating func write(_ screen: LoomTestScreen, step: Int, name: String, theme: LoomTheme, scenePixels: (Element) -> [UInt8]?, framed: Bool = false, lifted: Element? = nil) {
        var output = ""
        func row(_ path: String, _ property: String, _ data: String) {
            output += "\(step)\t\(path)\t\(property)\t\(data)\n"
        }
        row("-", "step", string(name))
        row("-", "time", bits(screen.test.seconds))
        let runtime = screen.runtime
        for (slot, v) in zip(runtime.document.state, runtime.slots) { row("state", string(slot.name), value(v)) }
        var paths = [ObjectIdentifier: String]()
        func tree(_ e: Element, _ path: String) {
            paths[ObjectIdentifier(e)] = path
            row(path,"kind",string(String(describing: e.kind)))
            row(path,"id",string(e.style.id))
            row(path,"key",value(e.key))
            row(path,"node","i\(e.node)")
            row(path,"frame",rect(e.frame))
            row(path,"scroll",list([bits(e.scrollOffset.x),bits(e.scrollOffset.y),bits(e.contentSize.width),bits(e.contentSize.height)]))
            row(path,"hidden",value(.bool(e.style.hidden)))
            for (i, child) in e.children.enumerated() { tree(child, path + ".\(i)") }
        }
        tree(runtime.root, "@0")
        var ordinal = 0
        let palette = Palette(theme: theme), grid = LoomInterfaceScale(percent: 100, backing: 1), measure = FixedMeasure()
        func display(_ e: Element, _ clip: CGRect) {
            guard !e.style.hidden, !e.isInactiveAlternative else { return }
            let r = LoomFocusTraversal.absoluteFrame(e), path = paths[ObjectIdentifier(e)]!
            if !e.kind.isTransparent, !r.isEmpty, overlap(r, clip) != nil {
                row(path,"display.\(ordinal)",list([string(String(describing: e.kind)),rect(r),rect(clip),bits(e.kind == .segments && e.style.disabled ? LoomSegmentsInks.disabledOpacity * e.style.opacity : e.style.opacity)]))
                ordinal += 1
                if let pixels = scenePixels(e) { row(path, "paint.scenePixels", "b" + Data(pixels).base64EncodedString()) }
                var drawing = FlatDrawing<Palette>()
                drawing.paint(e, e.style, in: r, alpha: 1, roundsImage: true, theme: palette, grid: grid, shaper: measure, surface: fieldSurface(e, in: r, theme: palette.theme))
                for item in drawing.ops {
                    row(path,"display.\(ordinal)",op(item))
                    ordinal += 1
                }
                row(path,"paint.transform",list([e.style.offsetX,e.style.offsetY,e.style.scale,e.style.scaleX,e.style.scaleY,e.style.rotation].map { bits($0) }))
                if !e.style.checkmark.isEmpty { row(path, "paint.checkmark", value(.string(e.style.checkmark))) }
                for (key, v) in [("image",Value.string(e.style.image)), ("text",.string(e.style.text)), ("matrix",e.style.transform), ("rotation3d",e.style.rotation3D), ("value",.double(e.style.value)), ("scene",e.style.scene3d), ("game",e.style.game), ("series",e.style.series), ("shader",e.style.shader), ("particles",e.style.particles)] where !v.isNull {
                    row(path,"paint." + key,value(v))
                }
            }
            let next = e.style.clip || e.kind.isScroll ? overlap(clip, r) : clip
            if let next, !next.isEmpty { for c in paintChildren(e, lifted: lifted) { display(c, next) } }
        }
        display(runtime.root, (runtime.delegate as? LoomView)?.bounds ?? CGRect(origin: .zero, size: screen.test.size(for: runtime.document)))
        let reader = Reader(hasAdjustables: runtime.hasAdjustables)
        func access(_ e: Element, parent: String) {
            guard !e.style.hidden, !e.isInactiveAlternative, !LoomAccessibilityRole.isWithheld(e.style.accessibilityRole, readsSensitive: false) else { return }
            var parent = parent
            if let role = reader.role(of: e) {
                let path = paths[ObjectIdentifier(e)]!, spoken = reader.spoken(e, role: role)
                let entry = e.kind == .keyEntry && !e.style.secure && e.style.secretField.isEmpty
                let actions = e.isInBusySubtree ? nil : LoomNamedAction.offered(by: e).map { list(["i\($0.index)", string($0.name)]) }
                let moves = e.reorderableRow.flatMap { loop, moved -> [ReorderMove.Action]? in
                    guard let index = loop.reorderIndex(of: moved), let range = loop.movableRange(around: index, reach: 1) else { return nil }
                    return ReorderMove.actions(from: index, in: range, horizontal: moved.layoutChildren.first?.layoutParent?.rowLineIsHorizontal == true) { runtime.environment?.localized($0) }
                }
                let charts: [(name: String, step: ChartAccessibility.Step)] = switch e.kind {
                case .chartPreview where !e.style.disabled: ChartAccessibility.previewSteps(zoomed: false) { runtime.environment?.localized($0) }
                case .chartLegend where !e.style.disabled: ChartAccessibility.seriesSteps(ChartData.parse(x: .null, series: e.style.series, includeValues: false).series)
                default: []
                }
                let offered = actions == nil ? [] : LoomAccessibilityActions(for: e, moves: moves ?? [], charts: charts).names.map(string)
                for (name, data) in [
                    ("parent", parent), ("role", string(String(describing: spoken.state ?? role))), ("label", string(spoken.label)),
                    ("value", entry ? string(e.style.text) : spoken.value.map(string) ?? "n"), ("number", spoken.number.map(bits) ?? "n"), ("on", spoken.isOn.map { value(.bool($0)) } ?? "n"),
                    ("help", string(entry && !e.style.accessibilityValue.text.isEmpty ? e.style.accessibilityValue.text : spoken.help)), ("enabled", value(.bool(!e.style.disabled))), ("actions", list(actions ?? [])), ("offered", list(offered)),
                ] { row(path, "access." + name, data) }
                if !LoomAccessibilityRole.exposesNestedChildren(named: e.style.accessibilityRole) { return }
                parent = path
            }
            for c in e.children where c.kind.isTransparent || LoomFocusTraversal.isSelected(c) { access(c, parent: parent) }
        }
        access(runtime.root, parent: "-")
        let delta = screen.test.recorded(since: calls, event: events)
        for (type, entries) in [("call",delta.calls),("event",delta.events)] {
            for (i,entry) in entries.enumerated() { row(type,"\(i)",list([string(entry.0),list(entry.1.map(value)),entry.2.map(value) ?? "-"])) }
        }
        calls += delta.calls.count
        events += delta.events.count
        if framed { packet(Data(output.utf8), to: .standardOutput) }
        else { FileHandle.standardOutput.write(Data(output.utf8)) }
    }
}

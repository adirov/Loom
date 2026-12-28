import AppKit
import CLoomMacDisplay
import CLoomBridge
import LoomBridge
import LoomCore

typealias LoomDustLayer = CAEmitterLayer

final class LoomRustHandle {
    let id: UInt64
    init?(_ answer: LoomRustAnswer) { guard answer.state == 0 else { return nil }; id = answer.id }
    deinit { _ = LoomRustFree(id) }

    func observe(_ command: [Value]) -> LoomRustReader? {
        let bytes = LoomRustPacket(.list(command)).bytes
        return (try? loom_page_observe(id, bytes, bytes.count).bytes()).map { LoomRustReader($0) }
    }

    func advance(_ surface: [Value], _ events: [Value], _ scrolls: [Value] = []) -> Bool {
        let packet = LoomRustPacket(.list([.list(surface), .list([]), .list(events), .list(scrolls)]), compact: true)
        return LoomRustAdvance(id, packet.bytes, packet.bytes.count).state == 0
    }

    var motion: (flags: UInt8, deadline: Double, scrolls: [LoomRustScroll])? { Self.bytes(LoomRustMotion(id)).flatMap(LoomRustScroll.read) }
    func nativeState(_ query: [UInt8]) -> UInt8 { (try? loom_page_observe(id, query, query.count).bytes())?.first ?? 1 }

    static func bytes(_ answer: LoomRustAnswer) -> [UInt8]? {
        guard let kept = LoomRustHandle(answer) else { return nil }
        var bytes = [UInt8](repeating: 0, count: answer.length)
        return withExtendedLifetime(kept) { LoomRustRead(kept.id, &bytes, bytes.count) } ? bytes : nil
    }
}

package protocol LoomPageAudio: LoomPageScene {
    var pageAudioAllowed: Bool { get }
    func endPageAudio()
    func receiveAudio(_ reader: inout LoomRustReader)
    func receiveEffects(_ reader: inout LoomRustReader)
}

extension LoomRustReader {
    mutating func readLeaf(into style: inout Style, keeping kept: LoomRustSpans? = nil, keepsRounding: Bool = false, inspecting: Bool = false) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = count() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            guard let key = PropKey(rawValue: UInt16(code)), inspecting || kind == .searchField || !Element.isBoxKey(key) || (keepsRounding && key == .cornerRadius) || (kind == .radialProgress && key == .background) else {
                guard skipValue() else { return nil }; continue
            }
            guard let v = key == .spans && kept != nil ? spans(kept!) : value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind == .textField || kind.isFieldInput { style.apply(.text, v) } }
            else if key != .svg { style.apply(key, v) }
        }
        var font = style.font, foreground = style.foreground
        while !isAtEnd {
            guard byte().flatMap(NodeKind.init(rawValue:)) != nil, let n = count() else { return nil }
            var ancFont = FontSpec(), ancFontSet = false, ancFg: ColorRef?
            for _ in 0 ..< n {
                guard let code = integer(2) else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { guard let v = value() else { return nil }; Style.applyInherited(key, v, font: &ancFont, fontSet: &ancFontSet, foreground: &ancFg) }
                else if !skipValue() { return nil }
            }
            if ancFontSet { font = font.merged(with: ancFont) }
            if foreground == nil { foreground = ancFg }
        }
        return (kind, font, foreground)
    }

    mutating func hostedLeaf(size: CGSize = .zero) -> Element? {
        var style = Style()
        return readLeaf(into: &style, keepsRounding: true).map { Element.hostedLeaf(kind: $0.kind, style: style, font: $0.font, foreground: $0.foreground, size: size) }
    }
}

private final class PaintedText {
    private let box: TextBox, key: TextRasterizer.Key
    let streamed: StreamedText?
    var bands: [CALayer]

    func matches(_ next: TextBox, _ plan: TextRasterizer.Plan) -> Bool {
        guard next.key.host != nil else { return key == plan.key }
        var previous = key
        previous.box = next.serial
        return previous == plan.key && next.hasSameHostInk(as: box)
    }

    init(_ box: TextBox, _ key: TextRasterizer.Key, after old: PaintedText?) {
        let old = old.flatMap { box.continues($0.box) ? $0 : nil }
        (self.box, self.key) = (box, key)
        streamed = old.map { $0.streamed ?? StreamedText() }
        bands = old?.bands ?? []
        if let old { TextRasterizer.shared.discard(old.key) }
    }
}

final class LoomRustSession: LoomPageSession {
    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    static var pages: [LoomRustPage] { hosts.values.compactMap { $0.session?.owner } }
    private let id: UInt64
    private weak var runtime: LoomRuntime?, text: LoomRustMeasurer?
    weak var owner: LoomRustPage?
    private(set) var handle: LoomRustHandle?
    private var wake: DispatchWorkItem?, due = Double.infinity
    private(set) var dirty = true, changesFromRender = false
    private var chunks: [UInt8] = [], chunkShapes: [LoomShape] = [], snapshots: [Int: [Value]] = [:], reads: [Int: (revision: Int, value: Value)] = [:], sent: [Int: (revision: Int, rows: [Value])] = [:]
    private static let edited = 16 ... 2_048

    static func start(_ runtime: LoomRuntime) -> LoomPageSession? { LoomRustPage.isOn && Thread.isMainThread && runtime.trust == .app ? LoomRustSession(runtime) : nil }

    private static let nativeRGB = LoomColor(red: 0, green: 0, blue: 0, alpha: 1).colorSpace
    static func colors(_ theme: LoomTheme, layer: Bool = false) -> Value {
        .record(theme.colors.compactMapValues { color in
            if layer, color.colorSpace == nativeRGB, let rgba = color.components, rgba.count == 4 { return .list(rgba.map { .double(Double($0)) }) }
            return LoomTheme.srgbComponents(color).map { .list($0.map { .double(min(1, max(0, $0))) }) }
        })
    }

    static func bindings(_ runtime: LoomRuntime) -> Value {
        var bindings: [Value] = []
        for name in runtime.document.functions {
            for function in runtime.functions(named: name) where runtime.trust.allows(function.access) {
                bindings.append(.list([.string(name), .int(Int(function.kind.rawValue)), .int(Int(function.access.rawValue)), .int(function.arity.lowerBound), .int(function.arity.upperBound)]))
            }
        }
        return .list(bindings)
    }

    init?(_ runtime: LoomRuntime, owner: LoomRustPage? = nil, text: LoomRustMeasurer? = nil, settings: Value? = nil, colors: Value = .record([:]), backdrop: Value = .null) {
        id = Self.next + 1; Self.next = id
        self.runtime = runtime; self.owner = owner; self.text = text
        let displayOnly = settings != nil
        Self.hosts[id] = Host(session: self)
        let document = [UInt8]((displayOnly ? runtime.document.withoutBehaviour() : runtime.document).encoded())
        let settings: Value = settings ?? .list([.int(0), .int(0), .int(0), .int(1), .int(1), .int(0), .null, .int(0)])
        let initial = runtime.slots.enumerated().map { slot, value -> Value in
            if case let .list(items) = value, items.count >= 256 { return .list([.int(slot), .null, .int(items.count), .bool(true)]) }
            return .list([.int(slot), value])
        }
        let mode: [Value] = LoomSwiftTrial.rustOnly ? [.bool(!displayOnly), .string("rawInputs")] : displayOnly ? [] : [.bool(true)]
        let config = LoomRustPacket(.list([settings, Self.bindings(runtime), .list(initial), colors, backdrop] + mode), compact: true)
        guard let page = LoomRustHandle(LoomRustOpenPage(document, document.count, UInt32(runtime.trust.rawValue), config.bytes, config.bytes.count, id, Self.ask)) else { return nil }
        handle = page; chunks = []; chunkShapes = []
        if !displayOnly { _ = send([.int(2), .int(0)]) }
    }
    deinit {
        wake?.cancel(); let key = id
        if Thread.isMainThread { Self.hosts[key] = nil } else { DispatchQueue.main.async { Self.hosts[key] = nil } }
    }
    private static let ask: LoomRustAsk = { host, kind, request, length in
        guard let session = hosts[host]?.session, let runtime = session.runtime else { return }
        var bytes = [UInt8](repeating: 0, count: length)
        guard LoomRustRead(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        switch kind {
        case 2:
            guard let name = reader.text(), let args = reader.values() else { return }
            answer = (runtime.answer(function: name, args) ?? (name == "time.media" ? .double(LoomTraceClock.uptime()) : nil)).map { LoomRustPacket($0).bytes }
        case 3:
            guard let code = reader.byte(), let args = reader.values() else { return }
            if LoomSwiftTrial.rustOnly, runtime.trust == .app {
                runtime.document.refused("vm.builtin.\(code)", "answer(builtin:_:)", ""); answer = LoomRustPacket(.null).bytes
            } else { answer = runtime.answer(builtin: code, args).map { LoomRustPacket($0).bytes } }
        case 4:
            let message = String(decoding: bytes, as: UTF8.self)
            if let owner = session.owner { owner.reason = message } else { NSLog("Loom page session %@", message) }
        case 12: answer = runtime.environment.map { Array($0.localized(String(decoding: bytes, as: UTF8.self)).utf8) }
        case 16:
            guard let fn = reader.byte().flatMap(Builtin.init(rawValue:)), let args = reader.values(),
                  let fields = LoomLocaleFormatters.nativeFields(fn, arguments: args, environment: runtime.environment) else { return }
            answer = LoomRustPacket(.list(fields)).bytes
        case 15: answer = reader.text().map { [(runtime.environment?.drawsSymbol($0) ?? LoomSymbolAvailability.isAvailable($0)) ? 1 : 0] }
        case 13: answer = reader.text().flatMap { runtime.imageSizes?($0) ?? runtime.environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 11:
            guard let node = reader.count().flatMap(Int32.init(exactly:)), let id = reader.integer(8), let key = reader.value(), let item = reader.value() else { return }
            answer = [runtime.preparePageRow(id, node: node, key: key, item: item) ? 1 : 0]
        case 7, 9:
            guard let slot = reader.count(), let start = reader.count(), let count = reader.count(), reader.isAtEnd, runtime.document.state.indices.contains(slot) else { return }
            if kind == 9, count == 0, start == 0 {
                guard case let .list(items) = runtime.slotValue(slot), let data = LoomRustPacket.snapshot(items) else { return }
                session.snapshots[slot] = items; answer = data
            } else if kind == 9, count == 0 {
                guard let items = session.snapshots[slot], LoomRustPacket.column(items, start - 1, into: &session.chunks) else { return }
                _ = LoomRustReply(request, session.chunks, session.chunks.count)
            } else {
                if kind == 7 { session.snapshots[slot] = nil }
                let source = kind == 7 ? runtime.slotValue(slot) : session.snapshots[slot].map(Value.list)
                guard case let .list(items)? = source, start <= items.count, count <= items.count - start else { return }
                let n = LoomRustPacket.encodeChunk(items, range: start ..< start + count, into: &session.chunks, shapes: &session.chunkShapes)
                _ = LoomRustReply(request, session.chunks, n)
                return
            }
        default: answer = session.owner?.answer(kind, reader) ?? session.text?.measurement(kind, reader, keeping: nil)
        }
        if let answer { _ = LoomRustReply(request, answer, answer.count) }
    }
    private func request(_ command: [Value]) -> LoomRustReader? {
        guard let handle else { return nil }
        let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
        return LoomRustHandle.bytes(LoomRustAdvance(handle.id, packet, packet.count)).map { LoomRustReader($0) }
    }
    func platformNodes(pins: Bool) -> LoomPlatformNodes? {
        guard var reader = handle?.observe([.string("platformNodes"), .bool(pins)]), let drops = reader.byte(), let count = reader.count() else { return nil }
        var nodes: [LoomPlatformNodes.Node] = []
        for _ in 0..<count {
            guard let node = reader.count(), let parent = reader.count(), let size = reader.count() else { return nil }
            var properties: [(PropKey, Value)] = []
            for _ in 0..<size {
                guard let key = reader.integer(2), let prop = PropKey(rawValue: UInt16(key)), let value = reader.value() else { return nil }
                properties.append((prop, value))
            }
            nodes.append((Int32(truncatingIfNeeded: node), Int32(truncatingIfNeeded: parent), properties))
        }
        return LoomPlatformNodes(nodes: nodes, drops: drops != 0)
    }
    func snapshot() -> [Value] {
        let count = runtime?.document.state.count ?? 0
        if Thread.isMainThread { return changed(0 ..< count) }
        var reader = request([.string("read"), .null])
        return reader?.values() ?? Array(repeating: .null, count: count)
    }
    private func changed(_ slots: Range<Int>) -> [Value] {
        guard var reader = request([.string("changed"), .int(slots.lowerBound), .list(slots.map { .int(reads[$0]?.revision ?? 0) })]) else { return slots.map { _ in .null } }
        return slots.map { slot in
            guard let tag = reader.byte() else { return .null }
            if tag != 0 {
                guard let revision = reader.integer(8).flatMap(Int.init(exactly:)) else { return .null }
                if tag == 2 {
                    guard var rows = reads.removeValue(forKey: slot)?.value.asList, let start = reader.count(), let end = reader.count(),
                          start <= end, end <= rows.count, let replacement = reader.values() else { return .null }
                    rows.replaceSubrange(start ..< end, with: replacement)
                    reads[slot] = (revision, .list(rows))
                } else { reads[slot] = reader.value(snapshots: snapshots).map { (revision, $0) } }
            }
            return reads[slot]?.value ?? .null
        }
    }
    private func shared(_ command: [Value]) -> Value {
        var reader = request(command)
        return reader?.slot().map(read) ?? reader?.value(snapshots: snapshots) ?? .null
    }
    func listCount(_ slot: Int) -> Int? { shared([.string("listCount"), .int(slot)]).asInt }
    func read(_ slot: Int) -> Value { Thread.isMainThread ? changed(slot ..< slot + 1)[0] : shared([.string(snapshots.isEmpty ? "read" : "readShared"), .int(slot)]) }
    func evaluate(_ expression: Int32, _ locals: [Value]) -> Value { shared([.string("evalShared"), .int(Int(expression)), .list(locals)]) }
    func send(_ event: [Value]) -> [Int] {
        if event.first == .int(7) { owner?.captureMoves(event) }
        if event.first == .int(0), let slot = event[1].asInt, case let .list(rows) = event[2], Self.edited.contains(rows.count) { return set(slot, rows) }
        return deliver(event) ?? []
    }
    private func deliver(_ event: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        accept([.string("send"), .double(ProcessInfo.processInfo.systemUptime), .list(event)], reply: reply)
    }
    static func common(_ old: [Value], _ new: [Value]) -> (head: Int, tail: Int) {
        let most = min(old.count, new.count), head = (0 ..< most).first { old[$0] != new[$0] } ?? most
        let rest = most - head, oldEnd = old.count - 1, newEnd = new.count - 1
        let tail = (0 ..< rest).first { old[oldEnd - $0] != new[newEnd - $0] }
        return (head, tail ?? rest)
    }
    private func set(_ slot: Int, _ rows: [Value]) -> [Int] {
        var changed: [Int] = []
        func edit(_ known: Int?, _ head: Int, _ tail: Int) -> Bool {
            var revision = 0
            let items = Value.list(head + tail == 0 ? rows : Array(rows[head ..< rows.count - tail]))
            changed += deliver([.int(12), .int(slot), known.map(Value.int) ?? .null, .int(head), .int(tail), items]) { revision = $0.integer(8).flatMap(Int.init(exactly:)) ?? 0 } ?? []
            if revision != 0, revision != known { sent[slot] = (revision, rows) }
            return revision != 0
        }
        if let (revision, old) = sent[slot] {
            let (head, tail) = Self.common(old, rows)
            if head * 2 > rows.count, head < rows.count, runtime?.trust == .app, Thread.isMainThread { owner?.textSystem.prepareTail(after: old, spans: rows) }
            if (head + tail) * 2 > rows.count, edit(revision, head, tail) { return changed }
        }
        _ = edit(nil, 0, 0)
        return changed
    }
    func control(_ name: String, _ id: UInt64?) {
        if name == "resume" { _ = accept([.string(name)]) }
        else { _ = request([.string(name)] + (id.map { [.int(Int($0))] } ?? [])) }
    }
    private var leasedLists: [Int32] = [], rowMotion: Double?
    func moveRows(_ duration: Double) { rowMotion = duration; dirty = true }
    func stopPageRows() {
        guard let runtime, !leasedLists.isEmpty else { return }
        leasedLists = []
        _ = request([.string("leaseLists"), .list([])])
        _ = request([.string("retireRows"), .list([])])
        runtime.releasePageRows()
        if runtime.hasPendingLazyRowRemovals { _ = owner?.finishPageRows() }
    }
    func retirePageRows() {
        guard let runtime, runtime.hasLazyRowResources, var reply = request([.string("retireRows"), .list(leasedLists.map { .int(Int($0)) })]) else { return }
        while let id = reply.integer(8) { runtime.releasePageRow(id) }
        if runtime.hasPendingLazyRowRemovals { _ = owner?.finishPageRows() }
    }
    func render(_ settings: [Value], _ scrolls: [Value]) -> Bool {
        let nodes = owner?.leasedLists ?? []
        if nodes != leasedLists {
            guard request([.string("leaseLists"), .list(nodes.map { .int(Int($0)) })]) != nil else { return false }
            leasedLists = nodes
        }
        dirty = false
        var command: [Value] = [.string("render"), .list(settings), .list(scrolls)]
        if let rowMotion { command.append(.double(rowMotion)); self.rowMotion = nil }
        return accept(command) != nil
    }
    func pointer(_ input: [Value], window: CGPoint, flags: UInt, time: Double, threshold: Double = LoomPressTravel.dragThreshold, age: Double = 0, down: NSEvent? = nil, external: Bool = false) -> (changed: Bool, flags: UInt8, cursor: String, hold: Double, glass: LoomRustReader)? {
        var result: (changed: Bool, flags: UInt8, cursor: String, hold: Double, glass: LoomRustReader)?
        _ = accept([.string(down == nil ? "pointer" : "pointerDown"), .list(input), .double(window.x), .double(window.y), .int(Int(flags)), .double(time), .bool(LoomView.buttonPointer), .double(threshold), .double(age), .bool(external)], down: down) {
            if let changed = $0.byte(), let flags = $0.byte(), let cursor = $0.text(), let hold = $0.double() {
                result = (changed != 0, flags, cursor, hold, $0)
            }
        }
        if result?.changed == true { dirty = true }
        return result
    }
    func theme(_ colors: Value, _ wallpaper: Value) -> Bool { accept([.string("theme"), colors, wallpaper]) != nil }
    func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool {
        var taken = false
        _ = accept([.string("drop"), .string(phase), .double(point.x), .double(point.y), .int(Int(contents.kinds)),
                    .list(contents.files.map(Value.string)), .string(contents.text), .string(contents.board)]) { taken = $0.byte() == 1 }
        return taken
    }

    private func accept(_ command: [Value], down: NSEvent? = nil, reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        let previous = runtime?.observedPageState
        guard let runtime, var reader = request(command) else { return nil }
        if let down, let size = reader.count(), size > 0 {
            guard let owner, var anchor = reader.slice(size), let (_, target) = owner.readPressHit(&anchor) else { return nil }
            return owner.dispatchOpening(down, target) { deliver(&reader, runtime, previous, command, reply) }
        }
        return deliver(&reader, runtime, previous, command, reply)
    }

    private func deliver(_ reader: inout LoomRustReader, _ runtime: LoomRuntime, _ previous: [Value]?, _ command: [Value], _ reply: ((inout LoomRustReader) -> Void)?) -> [Int]? {
        guard let ms = reader.count(), let deadline = reader.double(), let count = reader.count() else { return nil }
        var changed: [Int] = []
        for _ in 0 ..< count { guard let slot = reader.count() else { return nil }; changed.append(slot) }
        if !changed.isEmpty { dirty = true; changesFromRender = command.first == .string("render") }
        if deadline != due {
            wake?.cancel()
            due = deadline
            if deadline.isFinite {
                let item = DispatchWorkItem { [weak self] in self?.due = .infinity; _ = self?.send([.int(2), .int(0)]) }
                wake = item
                DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - ProcessInfo.processInfo.systemUptime), execute: item)
            }
        }
        runtime.pageChanged(changed, animation: Double(ms) / 1000, previous: previous)
        guard let effects = reader.count() else { return nil }
        for _ in 0 ..< effects {
            guard let kind = reader.byte() else { return nil }
            var request: UInt64 = 0, branch = 0, slot = 0
            if kind <= 1 {
                guard let token = reader.integer(8), let index = reader.byte() else { return nil }
                request = token; branch = Int(index)
                if kind == 1 { runtime.pageEffect(kind, "", [], request: request, branch: branch); continue }
                guard reader.double() != nil else { return nil }
            } else if kind == 4 {
                guard let index = reader.count(), let generation = reader.integer(8) else { return nil }
                slot = index; request = generation
            }
            guard let name = reader.text(), let args = reader.values() else { return nil }
            runtime.pageEffect(kind, name, args, slot: slot, request: request, branch: branch)
        }
        reply?(&reader)
        return changed
    }
}

private final class ArrivingPicture {
    let key: LoomSourceImageKey, request = LoomImageRequestSlot<CGImage?>()
    private(set) weak var source: LoomImageSource?, shown: CGImage?
    init(_ key: LoomSourceImageKey, from source: LoomImageSource, on layer: CALayer, showing previous: CGImage?, shade: @escaping (CGImage) -> CGImage?) {
        (self.key, self.source) = (key, source)
        request.load({ update in
            LoomImageLoad.withLoading(nil, showing: previous) { source.loadImage(key.name, size: CGSize(width: key.width, height: key.height), scale: key.scale, update: update) }
        }) { [weak self, weak layer, weak previous] image, animated in
            guard let self, let layer else { return }
            let next = image === previous ? image : image.flatMap(shade)
            LoomLayerTransaction.still { layer.contents = next; self.shown = next }
            if animated { let fade = CABasicAnimation(keyPath: "contents"); fade.duration = LoomSourceImageState<CGImage>.arrivalFade; layer.add(fade, forKey: "contents") }
        }
        if shown == nil { layer.contents = nil }
    }
    deinit { request.cancel() }
}

final class LoomRustPage: LoomSegmentsWheelTarget, LoomPageRows, LoomInputPage {
    #if LOOM_NO_SWIFT_ENGINE
    static var isOn = true
    #else
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI"] == "1" || LoomSwiftTrial.enabled
    #endif
    private final class OpeningText {
        let key: TextKey, theme: Int
        var metrics: [CGFloat: (CGSize, Bool?)] = [:]
        var raster: (size: CGSize, scale: CGFloat, color: LoomColor, gravity: CALayerContentsGravity, image: LoomPixelImage)?
        init(_ key: TextKey, _ theme: Int) { self.key = key; self.theme = theme }
    }
    private static let textAnswers: NSCache<NSNumber, OpeningText> = {
        let cache = NSCache<NSNumber, OpeningText>()
        cache.countLimit = 160; cache.totalCostLimit = 4 << 20
        return cache
    }()
    private lazy var tints = LoomImageCache<CGColor>(byteLimit: 256 << 10, countLimit: 32)
    private var pendingTextRasters: [() -> Void] = []
    private var batchResults: [(TextKey?, OpeningText?, CGFloat)] = [], batchJobs: [(key: TextKey, widths: [CGFloat])] = [], batchExact: Set<Int> = []

    private func openingText(_ key: TextKey) -> OpeningText? {
        guard !isLive, view.trust == .app, !key.secret, key.host == nil, !key.hostFallback, key.markdown.isEmpty,
              key.text.utf8.count <= 512, view.textSystem.sharedBoxes === LoomSharedTextBoxes.shared else { return nil }
        if !key.spans.isNull {
            guard case let .list(runs) = key.spans, runs.count <= 4 else { return nil }
            for run in runs {
                guard case let .record(fields) = run, fields.count <= 2 else { return nil }
                for (name, value) in fields {
                    guard name == "text" || name == "color", case let .string(text) = value, text.utf8.count <= 512 else { return nil }
                }
            }
        }
        let id = NSNumber(value: key.hashValue), theme = view.appliedTheme.identity
        if let prior = Self.textAnswers.object(forKey: id), prior.theme == theme, prior.key == key { return prior }
        let entry = OpeningText(key, theme)
        Self.textAnswers.setObject(entry, forKey: id, cost: 512)
        return entry
    }
    private var displaySession: LoomRustSession?

    private struct Measured { weak var element: Element?; let size: CGSize }
    private struct Opening: Equatable { let document: ObjectIdentifier, theme: Int, isDark: Bool, locale: String, wallpaper: LoomWallpaperMode?, wallpaperPhase: Int }
    private struct Surface: Equatable { let size: CGSize, scale: CGFloat, flags: Int, resources: Int, top: CGFloat, bottom: CGFloat, hasInsets: Bool }
    private struct Drawn {
        let request: [UInt8], size: CGSize, theme: Int, scale: CGFloat, elements: [Element], layer: CALayer
        #if !LOOM_NO_SWIFT_ENGINE
        var piece: Renderer?
        #endif
    }
    private final class Root: CALayer { var show: (() -> Void)?; override func layoutSublayers() { show?() } }
    private unowned let view: LoomView
    private let root = Root(), display: LoomMacDisplay
    private var page: LoomRustHandle?, opening: Opening?, surface: Surface?, resources = 1
    fileprivate var reason: String?
    private var deadline = Double.infinity, isMoving = false, stopFrames: (() -> Void)?, commitObserver: CFRunLoopObserver?, observing = false
    private var drawn: [UInt64: Drawn] = [:], elementBytes = [UInt8](repeating: 0, count: 4096), isWorking = false, waiting: (reason: LoomRustTimes.Reason, swift: Double)?
    private var scrollBranches: [Bool] = [], places: [LoomRustPlace] = [], slid: Int?, shown: CGFloat = 0
    private(set) var isLive = false, hasFailed = false, hasBusy = false
    var reducesMotion = LoomAccessibilityDisplay.reduceMotion() { didSet { if reducesMotion != oldValue { surfaceChanged() } } }
    var shownContent: CALayer? { isLive ? root : nil }
    private var comparison: DispatchWorkItem?, isTicking = false
    private weak var adopted: CALayer?
    private var medias: [Int32: [Element]]?, measured: [ObjectIdentifier: Measured] = [:], routesChanged = false
    private var hosted: [Hosted] = [], pinnedLayers: [ObjectIdentifier: CALayer] = [:]
    private var flying: [(key: String, content: CALayer, layers: [CALayer])] = []
    private final class Fill {
        weak var element: Element?
        let layer = CALayer()
        var anchor: (layer: CALayer, offset: CGPoint)?
        init(element: Element) { self.element = element }
    }
    private var fills: [ObjectIdentifier: Fill] = [:], ripples: [Fill] = []
    private(set) var sprites: [ObjectIdentifier: Element] = [:]
    private var fieldLayers: [ObjectIdentifier: FieldLayer] = [:]
    var inputsChanged = false, simpleText = false
    func firstInput() -> Element? {
        guard !fieldLayers.isEmpty, var fields = answer([.string("fieldOrder")]) else { return nil }
        while let identity = fields.integer(8) {
            let id = identity << 8 | UInt64(LoomMacResource.control.rawValue)
            if let field = (drawn[id]?.layer as? FieldLayer)?.owner, !field.style.hidden, !field.style.disabled { return field }
        }
        return nil
    }
    func inputLayer(_ e: Element) -> FieldLayer? { fieldLayers[ObjectIdentifier(e)] }
    func hostedInput(for e: Element) -> Element? {
        guard NodeKind.pageEditors.contains(e.kind), !fieldLayers.isEmpty else { return nil }
        return inputLayer(e)?.owner ?? fieldLayers.values.first { $0.owner?.kind == e.kind && $0.owner?.node == e.node && $0.owner?.locals.elementsEqual(e.locals) == true }?.owner
    }
    func raisesInput(_ e: Element) -> Bool { mediaRaised.contains(ObjectIdentifier(e)) || inputLayer(e)?.isDescendant(of: display.upperRoot) == true }
    func ownsField(_ key: ObjectIdentifier) -> Bool { fieldLayers[key] != nil || mediaScrolls[key] != nil }
    func inputField(id: String) -> Element? { fieldLayers.values.lazy.compactMap(\.owner).first { $0.style.id == id && NodeKind.pageEditors.contains($0.kind) } }
    func isPinned(_ key: ObjectIdentifier, by pin: Element) -> Bool { mediaPins[key].map { pagePins[$0] === pin } == true }
    func inputFrame(_ e: Element) -> CGRect? {
        guard let scrolls = mediaScrolls[ObjectIdentifier(e)] else { return inputLayer(e).map { $0.convert($0.bounds, to: view.content) } }
        return slid.map(scrolls.contains) == true ? e.frame.offsetBy(dx: 0, dy: -shown) : e.frame
    }

    private var movedMedia = [ObjectIdentifier: LoomNativeControl]()
    private var mediaElements: [UInt64: Element] = [:], mediaScrolls: [ObjectIdentifier: ArraySlice<Int>] = [:], mediaPins: [ObjectIdentifier: UInt64] = [:], mediaBytes: [UInt8]?
    private var mediaRaised: Set<ObjectIdentifier> = [], mediaAncestors: [Element] = [], mediaShift: CGFloat = 0, mediaStale = true
    private(set) var mediaOrder: [ObjectIdentifier: Int]?
    private var borrowedSlots: [(element: Element, restore: () -> Void)] = []
    private func lentElement(_ layer: FieldLayer) -> Element? {
        guard layer.hosted == nil, let e = layer.owner, NodeKind.pageEditors.contains(e.kind), view.isAttached(e) else { return nil }
        return e
    }
    func returnFields() -> Bool {
        guard fieldLayers.values.contains(where: { lentElement($0) != nil }) else { return false }
        var returned = false
        for (id, old) in drawn {
            guard let layer = old.layer as? FieldLayer, let e = lentElement(layer) else { continue }
            if view.rustOnly && view.rustDeferredLayout {
                layer.inputFrame = nil
            } else {
                clear(old); drawn[id] = nil; fieldPlaces.add(layer)
            }
            e.dirty.insert(.paint); e.touchToRoot(); returned = true
        }
        return returned
    }
    func mediaLayers(in element: Element, outside layers: [CALayer]) -> [CALayer] {
        guard !mediaElements.isEmpty || !fieldLayers.isEmpty else { return [] }
        let target = element.style.id.isEmpty ? address(element).map(Value.list) : .string(element.style.id)
        guard let target, var reply = observe([.string("mediaInside"), target]) else { return [] }
        var result: [CALayer] = []
        while let key = reply.integer(8) {
            let id = key << 8 | UInt64(LoomMacResource.media.rawValue)
            guard let slot = mediaElements[key] ?? (drawn[id]?.layer as? FieldLayer)?.owner,
                  let layer = view.nativeView(for: slot)?.layer, layer.superlayer != nil,
                  !layers.contains(where: { layer.isDescendant(of: $0) }) else { continue }
            result.append(layer)
        }
        return result
    }

    func forgetMediaSlots(keepingDetached: Bool = false) {
        borrowedSlots.removeAll { if $0.element.kind == .media { return false }; $0.restore(); return true }
        if keepingDetached && borrowedSlots.isEmpty { return }
        for control in movedMedia.values { view.applyNativePose(.identity, to: control) }
        movedMedia.removeAll()
        for e in mediaElements.values { view.controlElements[ObjectIdentifier(e)] = nil; e.adoptSlot(e.frame, under: nil) }
        for (e, restore) in borrowedSlots { restore(); view.controlElements[ObjectIdentifier(e)] = e; if let control = view.nativeControl(for: e) { view.noteFollowCandidate(ObjectIdentifier(e), control) } }
        borrowedSlots.removeAll()
        mediaStale = true
        view.retiredSlots += mediaElements.values
        mediaElements.removeAll(); mediaRaised.removeAll(); mediaScrolls.removeAll(); mediaAncestors.removeAll(); mediaPins.removeAll(); mediaBytes = nil; mediaOrder = nil
    }
    private func placeMediaSlots() -> Bool {
        guard view.rustMediaSlots || !mediaElements.isEmpty else { return true }
        let moved = mediaShift != shown
        if !mediaStale, !moved { return true }
        mediaShift = shown
        guard let page else { return false }
        let query = LoomRustPacket(.list([.string("mediaSlots")])).bytes
        guard let bytes = mediaStale ? try? loom_page_observe(page.id, query, query.count).bytes() : mediaBytes else { return false }
        mediaStale = false
        if mediaBytes == bytes { if moved { view.syncFields(resizeOnly: true) }; return true }
        var reader = LoomRustReader(bytes)
        guard let count = reader.count() else { return false }
        var next: [UInt64: Element] = [:], scrolls: [ObjectIdentifier: ArraySlice<Int>] = [:], raised: Set<ObjectIdentifier> = [], ancestors: [Element] = [], riders: [Element] = [], poses: [ObjectIdentifier: CGRect] = [:], pins: [ObjectIdentifier: UInt64] = [:], order: [ObjectIdentifier: Int] = [:]
        for rank in 0..<count {
            guard let kind = reader.byte(), let id = reader.integer(8) else { return false }
            if kind == NodeKind.textField.rawValue {
                let key = id << 8 | UInt64(LoomMacResource.control.rawValue)
                if let field = (drawn[key]?.layer as? FieldLayer)?.owner { order[ObjectIdentifier(field)] = rank }
                continue
            }
            var style = Style()
            guard kind == NodeKind.media.rawValue, let index = reader.count(), view.runtime.document.nodes.indices.contains(index),
                  let pin = reader.integer(8), let frame = reader.rect(), let opacity = reader.double(), let moves = reader.byte(),
                  let own = reader.counts(), let clips = reader.count() else { return false }
            var chain: [Element] = []
            for _ in 0..<clips {
                guard let kind = reader.byte(), let depth = reader.count(), depth <= own.count, let rect = reader.rect(), let radius = reader.double(), let corners = reader.value(), let path = reader.value() else { return false }
                let clip = Element.slotAncestor(kind == 0 ? .zstack : kind == 1 ? .hscroll : .scroll, rect, corners: corners, path: path, radius: radius, clips: kind != 1 || chain.contains { $0.kind == .scroll })
                scrolls[ObjectIdentifier(clip)] = own[depth...]; chain.append(clip)
            }
            if opacity != 1 { chain.insert(.slotAncestor(.zstack, .zero, corners: .null, radius: 0, clips: false, opacity: opacity), at: 0) }
            for (e, above) in zip(chain, chain.dropFirst()) { e.adoptSlot(e.frame, under: above) }
            ancestors += chain
            let pose = moves & 4 != 0 ? reader.rect() : nil
            guard moves & 4 == 0 || pose != nil, let locals = reader.values(), let size = reader.count(), var props = reader.slice(size), let leaf = props.readLeaf(into: &style, keepsRounding: true), leaf.kind == .media else { return false }
            var former = mediaElements[id]
            if former == nil, let kept = view.controlElements.values.first(where: { $0.kind == .media && $0.node == Int32(index) && $0.locals.elementsEqual(locals) }) {
                former = kept
                if mediaScrolls[ObjectIdentifier(kept)] == nil { borrowedSlots.append((kept, kept.lendSlot())) }
            }
            style.opacity = 1; let e = Element.hostedTarget(former, node: Int32(index), props: view.runtime.document.nodes[index].props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: .media)
            e.adoptSlot(frame, under: chain.first); next[id] = e; scrolls[ObjectIdentifier(e)] = own[...]; order[ObjectIdentifier(e)] = rank
            if let pose { poses[ObjectIdentifier(e)] = pose }
            if moves & 1 != 0 { riders.append(e) }
            if moves & 2 != 0 { raised.insert(ObjectIdentifier(e)) }
            if pin != 0 { pins[ObjectIdentifier(e)] = pin }
        }
        guard reader.isAtEnd else { return false }
        for e in mediaElements.values where scrolls[ObjectIdentifier(e)] == nil { view.controlElements[ObjectIdentifier(e)] = nil; e.adoptSlot(e.frame, under: nil) }
        for e in next.values { view.controlElements[ObjectIdentifier(e)] = e }
        mediaElements = next; mediaRaised = raised; mediaScrolls = scrolls; mediaAncestors = ancestors; mediaPins = pins; mediaBytes = bytes; mediaOrder = next.isEmpty ? nil : order
        if !raised.isEmpty, view.raisedView == nil { raisePlane() }
        view.syncFields()
        var moving: [ObjectIdentifier: LoomNativeControl] = [:]
        for e in next.values {
            guard let control = view.nativeControl(for: e) else { continue }
            if control.followsAncestorOpacity { view.followStaticOpacity(control, e, nil) }
            guard let pose = poses[ObjectIdentifier(e)], control.followsAncestorMotion || control.followsAncestorTransforms else { continue }
            let key = ObjectIdentifier(control.view)
            view.applyNativePose(.identity.translatedBy(x: pose.origin.x, y: pose.origin.y, z: 0).scaledBy(x: pose.size.width, y: pose.size.height, z: 1), to: control)
            moving[key] = control
        }
        for (key, control) in movedMedia where moving[key] == nil { view.applyNativePose(.identity, to: control) }
        movedMedia = moving
        return !riders.contains { view.nativeControl(for: $0).map { $0.followsAncestorMotion || $0.followsAncestorOpacity || $0.followsAncestorTransforms } == true }
    }

    private let fieldPlaces = NSHashTable<CALayer>.weakObjects(), looseFields = NSHashTable<Element>.weakObjects()
    private let placedFields = NSMapTable<Element, CALayer>.weakToWeakObjects()
    let selectionMark = CAShapeLayer()
    private(set) lazy var scrollBars = LoomRustScrollBars(self, in: view, over: root)
    private var hasStepped = false

    init(_ view: LoomView) {
        self.view = view
        root.anchorPoint = .zero
        root.actions = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull(), "backgroundColor": NSNull()]
        display = LoomMacDisplay(root: root, enabled: Self.isOn)
        display.gradientSpace = { [spaces = view.renderer.gradientSpaces] layer, name, samples, at in
            if let name { spaces.bind(layer, space: name, samples: samples, sampleAt: at.map { CGFloat(truncating: $0) }) }
            else { _ = spaces.unbind(layer) }
        }
        display.providesSearchFields = view.nativeKinds.contains(.searchField)
        display.providesTextFields = view.nativeKinds.contains(.textField)
        display.maskImage = { [weak self] name, use in
            if let image = self?.view.appliedTheme.images?(name) { use(image) }
            else if LoomImageNames.isWatched(name) { self?.pendingImages.insert(name) }
        }
        display.wallpaperImage = { [weak view] _, use in if case let .pattern(image, _, _, _, _)? = view?.appliedTheme.currentWallpaper.mode { use(image) } }
        display.blurLayer = { radius, scale, rect, flags, contentsScale in
            let layer = LoomLayer(), within = rect.isEmpty ? nil : SIMD4<Float>(Float(rect.minX), Float(rect.minY), Float(rect.width), Float(rect.height))
            layer.contentsScale = contentsScale
            let shader = layer.beginShading()
            shader.name = "identity"; shader.software = LoomShaders.softwarePasses
            let pass = LoomShaderPass(name: nil, radius: Float(radius.width), radiusY: Float(radius.height), args: [],
                                      scale: Float(scale.width), scaleY: Float(scale.height), extendsEdges: flags & 1 != 0, within: within, linearLight: flags & 2 != 0)
            shader.setPasses([pass], curve: nil)
            return layer
        }
        display.shaderSource = { ($0 as? LoomLayer ?? $0.sublayers?.first as? LoomLayer)?.shader?.source }
        display.resourceContent = { [weak self] kind, identity, instance, frame, revealed in self?.resource(kind, identity, instance, frame, revealed) }
        display.detachInline = { ($0 as? LoomInlineEmoji)?.removeAll() }
        display.bindDeferredPaint = { TextRasterizer.shared.bindDeferred($0, to: $1) }
        if !loomRustControls { root.show = { [weak self] in self?.flushPendingSync() } }
    }

    deinit { if let commitObserver { CFRunLoopObserverInvalidate(commitObserver) }; stopFrames?() }

    fileprivate var textSystem: TextSystem { view.textSystem }

    fileprivate func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
        var request = request
        switch kind {
        case 0, 1, 10: return textSystem.measurement(kind, request, keeping: keptSpans)
        case 18: return [GlassWaveLayer.hasGlassSupport && GlassWaveLayer.allowsGlass ? 1 : 0]
        case 14, 17, 19:
            var style = Style()
            let hit = kind == 14 ? nil : request.rect()
            guard let leaf = request.readLeaf(into: &style), hit != nil || style.rawText.utf16.count <= 128 else { return nil }
            let box = view.textSystem.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: hit?.width ?? .greatestFiniteMagnitude)
            if let hit {
                let o = TextLayer.origin(box, bounds: hit, inset: Insets(), align: style.textAlign)
                let p = CGPoint(x: hit.minX - o.x, y: hit.minY - o.y), hidden = box.spoiler(at: p)
                if kind == 17 { return [hidden ? 1 : 0] }
                let action = box.actionHit(at: p).map { index, rect -> Value in
                    let a = box.actions[index]
                    return .list([.int(index), .string(a.id), a.payload, .string(a.cursor), .double(rect.minX + o.x), .double(rect.minY + o.y), .double(rect.width), .double(rect.height)])
                }
                return LoomRustPacket(.list([.bool(hidden), box.link(at: p).map(Value.string) ?? .null, action ?? .null])).bytes
            }
            guard let line = box.lines.first, let origin = box.origins.first else { return nil }
            let offsets = (0 ..< box.string.length).map { Value.double(Double(origin.x + line.caret(at: $0).primary)) }
            return LoomRustPacket(.list([.double(Double(box.size.width)), .double(Double(box.size.height))] + offsets)).bytes
        case 5:
            guard let width = request.double(), let height = request.double(), let node = request.integer(4), let index = request.count(), let leaf = request.hostedLeaf() else { return nil }
            let offered = CGSize(width: width.isFinite ? CGFloat(width) : .infinity, height: height.isFinite ? CGFloat(height) : .infinity)
            if view.childDocuments[leaf.style.image] == nil { return view.textSystem.mediaSize(leaf, offered: offered).map(LoomRustPacket.size) }
            if medias == nil { medias = elements { $0.kind == .media } }
            let same = medias?[Int32(truncatingIfNeeded: node)] ?? [], shown = index < same.count ? same[index] : nil
            guard let size = view.textSystem.mediaSize(shown ?? leaf, offered: offered) else { return nil }
            if let shown { measured[ObjectIdentifier(shown)] = Measured(element: shown, size: shown.frame.size) }
            return LoomRustPacket.size(size)
        case 6:
            guard let width = request.double() else { return nil }
            let maxWidth: CGFloat = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
            var tag = request, field = request
            if tag.byte() == NodeKind.textField.rawValue, let leaf = field.hostedLeaf(), leaf.kind == .textField, !leaf.style.secure, leaf.style.secretField.isEmpty {
                return view.textSystem.measureControl(leaf, maxWidth: maxWidth).map(LoomRustPacket.size)
            }
            guard let rows = request.rows(), let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true), view.nativeKinds.contains(made.element.kind) else { return nil }
            return withExtendedLifetime(made.ancestors) { view.textSystem.measureControl(made.element, maxWidth: maxWidth).map(LoomRustPacket.size) }
        case 8:
            guard let count = request.count() else { return nil }
            let ts = view.textSystem, mainOnly = ts.requiresMainThreadHostText
            var results: [(TextKey?, OpeningText?, CGFloat)] = [], jobs: [(key: TextKey, widths: [CGFloat])] = [], exact: Set<Int> = []
            swap(&results, &batchResults); swap(&jobs, &batchJobs); swap(&exact, &batchExact)
            defer {
                if batchResults.isEmpty { results.removeAll(keepingCapacity: results.capacity <= 128); batchResults = results }
                if batchJobs.isEmpty { jobs.removeAll(keepingCapacity: jobs.capacity <= 128); batchJobs = jobs }
                if batchExact.isEmpty { exact.removeAll(keepingCapacity: exact.capacity <= 128); batchExact = exact }
            }
            results.reserveCapacity(count); jobs.reserveCapacity(count)
            for _ in 0 ..< count {
                guard let wc = request.byte().map(Int.init), let ideal = request.byte() else { return nil }
                var ws: [CGFloat] = []
                if wc > 0 { ws.reserveCapacity(wc); for _ in 0 ..< wc { guard let w = request.double() else { return nil }; ws.append(w.isFinite ? max(0, CGFloat(w).rounded(.down)) : .greatestFiniteMagnitude) } }
                guard let len = request.count(), var sub = request.slice(len) else { return nil }
                var style = Style(), key: TextKey?
                if let leaf = sub.readLeaf(into: &style), !style.hasCounter {
                    let k = ts.key(style, font: leaf.font, foreground: leaf.foreground)
                    if !mainOnly || (k.host == nil && LoomHostText.id(k.spans) == nil) { key = k }
                }
                let entry = isLive ? nil : key.flatMap(openingText)
                if ideal != 0 { results.append((key, entry, .greatestFiniteMagnitude)) }
                for w in ws { results.append((key, entry, w)) }
                if let key, entry == nil || (ideal != 0 && entry?.metrics[.greatestFiniteMagnitude] == nil) || ws.contains(where: { entry?.metrics[$0] == nil }) {
                    if ideal == 0 && !ws.isEmpty { exact.insert(jobs.count) }; jobs.append((key, ws))
                }
            }
            if !jobs.isEmpty { ts.prepare(jobs, exact: exact) }
            var out: [UInt8] = []; out.reserveCapacity(results.count * 17)
            for (key, entry, width) in results {
                var metric = entry?.metrics[width]
                if metric == nil, let key, let box = ts.cachedBox(key, width: width) {
                    metric = (box.size, ts.textBrokeLines(box))
                    if let entry, entry.metrics.count < 4 { entry.metrics[width] = metric }
                }
                let w = Double(metric?.0.width ?? -1).bitPattern, h = Double(metric?.0.height ?? -1).bitPattern
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: w &>> s)) }
                for s in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: h &>> s)) }
                let b = metric?.1; out.append(b == true ? 2 : b == false ? 1 : 0)
            }
            return out
        default: return nil
        }
    }

    private let keptSpans = LoomRustSpans()

    fileprivate static func directLeaf(_ pipeline: LoomPipeline, page: LoomRustPage? = nil, _ kind: LoomMacResource, _ s: borrowing Style, _ font: FontSpec, _ foreground: ColorRef?, _ size: CGSize, _ revealed: Bool) -> Any? {
        let text = pipeline.textSystem, scale = text.scale, theme = text.theme
        if kind == .text {
            guard s.isDirectText else { return nil }
            #if (DEBUG || LOOM_BENCH) && os(macOS)
            guard !GPUIText.enabled else { return nil }
            #endif
            let color = theme.color(foreground, default: "text")
            let entry = page?.isLive != false || s.pushesContent ? nil : page?.openingText(text.key(s, font: font, foreground: foreground))
            func paint(_ image: CGImage?, _ gravity: CALayerContentsGravity) -> Any { LoomMacPaintImage(image, scale, gravity, false, ImageLayer.fullCenter, true) }
            if let hit = entry?.raster, hit.size == size, hit.scale == scale, hit.color == color { return paint(hit.image, hit.gravity) }
            let box = text.box(s, font: font, foreground: foreground, maxWidth: size.width)
            guard TextRasterizer.tallBitmap(size: size, scale: scale, outset: box.outset) == nil else { return nil }
            guard size.width > 0, size.height > 0, !(s.pushesContent && box.string.length == 0) else { return paint(nil, .center) }
            func attached(_ ink: Any) -> Any {
                guard !box.emojis.isEmpty || !box.spoilers.isEmpty && !revealed else { return ink }
                return LoomMacTextMedia(ink, box.size, box.key.smooth && box.key.host == nil) { [weak renderer = pipeline.renderer] layer, kept, origin in
                    let media = kept as? LoomInlineEmoji ?? LoomInlineEmoji()
                    media.host(box, in: layer, at: origin, renderer: renderer, tint: color, revealed: revealed)
                    if !revealed && !box.spoilers.isEmpty { TextLayer.placeDust(&media.covers, in: layer, box: box, at: origin, color: color, frozen: renderer?.dustFrozen == true) }
                    else { media.covers.forEach { $0.removeFromSuperlayer() }; media.covers = [] }
                    return media
                }
            }
            if !box.spoilers.isEmpty {
                let concealed = !revealed && box.spoilers.contains(NSRange(location: 0, length: box.string.length))
                return attached(paint(concealed ? nil : TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: Insets(), align: s.textAlign, space: LoomRasterSpace.sRGB, spoiler: revealed ? .shown : .hidden), .center))
            }
            let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: Insets(), align: s.textAlign, space: LoomRasterSpace.sRGB)
            let gravity = TextRasterizer.Plan.gravity(plan.mode), cached = TextRasterizer.shared.hit(plan.key, box: box)
            let host = box.key.host != nil, small = entry != nil || plan.size.width * plan.size.height <= 2048
            let grows = box.emojis.isEmpty && StreamedText.fillsBands(box, plan), keeps = host || !grows && !small && plan.mode != 0
            if keeps || grows {
                return attached(LoomMacPaintGrown(scale, gravity, false) { layer, kept in
                    let old = kept as? PaintedText
                    let grown = PaintedText(box, plan.key, after: keeps ? nil : old)
                    if keeps, old?.matches(box, plan) == true, layer.contents != nil { return grown }
                    if let cached { grown.bands = []; layer.contents = cached; return grown }
                    let origin = grown.streamed == nil ? nil : StreamedText.origin(box, plan, in: size)
                    TextRasterizer.shared.draw(plan, box: box, color: color, scale: scale, async: false, streamed: origin == nil ? nil : grown.streamed, banded: origin != nil, store: host && small || !TextLayer.storable(box), direct: keeps) { drawing in
                        if case let .bands(bands) = drawing, let origin { StreamedText.show(bands, on: layer, layers: &grown.bands, at: origin, scale: scale); return }
                        grown.bands = []
                        if case let .image(image) = drawing { layer.contents = image } else { layer.contents = nil }
                    }
                    return grown
                })
            }
            if let cached { return attached(paint(cached, gravity)) }
            if let page, let entry, box.emojis.isEmpty, page.pendingTextRasters.count < Self.textAnswers.countLimit {
                page.pendingTextRasters.append {
                    guard let image = TextRasterizer.shared.hit(plan.key, box: box) else { return }
                    entry.raster = (size, scale, color, gravity, image)
                    Self.textAnswers.setObject(entry, forKey: NSNumber(value: entry.key.hashValue), cost: image.rasterByteCount)
                }
            }
            let store = small || !TextLayer.storable(box)
            if let job = TextRasterizer.shared.deferDirect(plan, box: box, color: color, scale: scale, store: store) { return attached(LoomMacPaintDeferred(job, scale, gravity)) }
            let image = TextRasterizer.raster(plan, box: box, color: color, scale: scale, direct: true)
            if store, let image { TextRasterizer.shared.store(plan.key, image, box: box) }
            return attached(paint(image, gravity))
        }
        guard kind == .picture, s.isPlainLeaf else { return nil }
        let img = s.leafImage
        if !img.checkmark.isEmpty {
            let base = ImageLayer.checkboxImage(s.image, s, font, foreground, size: size, theme: theme, scale: scale)
            let mark = ImageLayer.checkboxImage(img.checkmark, s, font, foreground, size: size, theme: theme, scale: base.1)
            return LoomMacPaintPair(base.0, base.1, mark.0, mark.1)
        }
        guard !s.image.hasPrefix(LoomFlights.ghostPrefix) else { return nil }
        let mode = img.mode, clips = ImageLayer.clips(mode) || s.clip
        if let source = text.images, source.handles(s.image) {
            guard size.width > 0, size.height > 0, !source.appliesTransforms(s.image) else { return nil }
            let tint = ImageLayer.ownTint(s, theme: theme), grey = img.greyTint, linear = img.linearGray, name = s.image
            let shade = { [weak page] (original: CGImage) -> CGImage? in
                guard let tint else { return linear ? LoomLinearGray.image(original) : original }
                if !grey, let hit = page?.tints.get(tint, owner: original) { return hit }
                let image = ImageLayer.tinted(original, tint, grey: grey); if !grey, let image { page?.tints.set(tint, image, owner: original) }; return image
            }
            if page == nil || !source.hasReadyImage(name, size: size, scale: scale, options: LoomImageOptions()) {
                guard page == nil || (LoomSwiftTrial.enabled && s.width != nil && s.height != nil) else { return nil }
                return LoomMacPaintGrown(scale, ImageLayer.ordinaryGravity(mode), clips) { layer, kept in
                    let old = kept as? ArrivingPicture, key = LoomSourceImageKey(name: name, width: size.width, height: size.height, scale: scale, options: nil, tint: tint.map(ImageLayer.colorKey), gray: linear, greyTint: grey)
                    if old?.source === source, old?.key == key { return old }
                    old?.request.cancel()
                    let compatible = old?.source === source && old?.key.gray == linear && old?.key.greyTint == grey && old?.key.tint == key.tint
                    return ArrivingPicture(key, from: source, on: layer, showing: compatible ? old?.shown : nil, shade: shade)
                }
            }
            var image: CGImage?
            if let req = source.loadImage(name, size: size, scale: scale, update: { img, _ in image = img }) { req.cancel(); return nil }
            return LoomMacPaintImage(image.flatMap(shade), scale, ImageLayer.ordinaryGravity(mode), clips, ImageLayer.fullCenter, false)
        }
        let symbolFallback = LoomSymbolStyle.fallback(img.symbol, name: s.image), name = symbolFallback ?? s.image
        guard theme.symbolsOnly || LoomImageNames.watched.isEmpty || LoomImageNames.watched[name] == nil else { return nil }
        let r = name.isEmpty ? nil : ImageLayer.resolvePlain(s, font: font, foreground: foreground, name: name, symbolFallback: symbolFallback, size: size, scale: scale, theme: theme, space: nil, tint: ImageLayer.ownTint(s, theme: theme))
        return LoomMacPaintImage(r?.image, scale, ImageLayer.gravity(mode), clips, r?.center ?? ImageLayer.fullCenter, false)
    }

    func showResources(_ visible: Bool) {
        for item in drawn.values {
            (item.layer as? GlassWaveLayer)?.visible = visible
            #if !LOOM_NO_SWIFT_ENGINE
            item.piece?.fireTimersVisible = visible
            #endif
        }
    }

    #if !LOOM_NO_SWIFT_ENGINE
    private func releaseGlass(_ old: Drawn) {
        func holdsGlass(_ layer: CALayer) -> Bool { layer is LoomGlassLayer || layer.sublayers?.contains(where: holdsGlass) == true }
        guard let piece = old.piece, let element = old.elements.first, holdsGlass(old.layer) else { return }
        LoomLayerTransaction.still { piece.detach(element) }
    }
    #endif

    private func resource(_ kind: LoomMacResource, _ identity: UInt64, _ instance: UInt32, _ frame: CGRect, _ revealed: Bool) -> Any? {
        guard let page else { return nil }
        let answer = LoomRustElementInto(page.id, instance, &elementBytes, elementBytes.count)
        guard answer.state == 0 else { return nil }
        let count = answer.length, id = identity << 8 | UInt64(kind.rawValue), theme = view.appliedTheme.identity
        guard let raw = answer.id == 0 ? elementBytes : LoomRustHandle.bytes(answer) else { return nil }
        var reader = LoomRustReader(raw, count: count)
        let old = drawn[id], matches = old.map { $0.theme == theme && $0.scale == view.themeScale && $0.request.elementsEqual(raw[..<count]) } ?? false
        let cached = matches && old?.size == frame.size ? old?.layer : nil
        func request() -> [UInt8] { answer.id == 0 ? Array(raw[..<count]) : raw }
        func keep(_ layer: CALayer, _ elements: [Element]) -> CALayer {
            drawn[id] = Drawn(request: (matches ? old?.request : nil) ?? request(), size: frame.size, theme: theme, scale: view.themeScale, elements: elements, layer: layer)
            return layer
        }
        func host(_ e: Element, _ layer: FieldLayer) -> CALayer {
            if (e.kind == .codeField || e.kind == .timePicker) && e.renderObject == nil {
                #if LOOM_NO_SWIFT_ENGINE
                let ink: LoomKeyFieldLayer
                if e.kind == .codeField { ink = CodeFieldLayer(); view.renderer.codeFieldsCount += 1 }
                else { ink = TimePickerLayer(); view.renderer.timePickersCount += 1 }
                ink.view = view; ink.owner = e; ink.rasterSpace = view.renderSpace; ink.followHub = view.renderer.followHub
                e.renderObject = ink
                layer.addSublayer(ink)
                #else
                layer.addSublayer(view.renderer.attachLayer(e))
                #endif
            }
            if let ink = e.renderObject as? LoomInkedField, ink !== layer {
                if ink.inkPlace !== layer { ink.inkPlace = layer }
                if ink.superlayer === layer { ink.frame = layer.bounds; ink.contentsScale = view.themeScale; ink.configure(e, theme: view.appliedTheme) }
            } else if e.renderObject == nil, !view.isAttached(e) { e.renderObject = layer }
            if e.kind.isInkedField && e.kind != .textField { placedFields.setObject(layer, forKey: e) }
            layer.owner = e; fieldLayers[ObjectIdentifier(e)] = layer; inputsChanged = true
            return keep(layer, [e])
        }
        if kind == .control, let tag = raw.first.flatMap(NodeKind.init(rawValue:)), NodeKind.pageEditors.contains(tag) {
            guard var meta = observe([.string("field"), .int(Int(instance))]), let index = meta.count(),
                  view.runtime.document.nodes.indices.contains(index), let locals = meta.values() else { return nil }
            let node = view.runtime.document.nodes[index], layer = old?.layer as? FieldLayer ?? FieldLayer()
            layer.bounds.size = frame.size
            guard view.rustDeferredLayout, view.rustNativeBlocker == nil else {
                if lentElement(layer) != nil { return layer }
                if let old { drawn[id] = nil; clear(old) }
                fieldPlaces.add(layer); return layer
            }
            if cached === layer, layer.owner?.locals.elementsEqual(locals) == true { return layer }
            var style = Style()
            guard let leaf = reader.readLeaf(into: &style) else { return nil }
            let isFree: (Element) -> Bool = { $0.kind == node.kind && $0.node == Int32(index) && $0.locals.elementsEqual(locals) && !self.ownsField(ObjectIdentifier($0)) }
            let previous = layer.owner ?? view.controlElements.values.first(where: isFree) ?? elements(isFree)[Int32(index)]?.first
            if let previous, !borrowedSlots.contains(where: { $0.element === previous }) { borrowedSlots.append((previous, previous.lendSlot())) }
            return host(Element.hostedTarget(previous, node: Int32(index), props: node.props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: node.kind), layer)
        }
        if let cached { return cached }
        if kind == .shader, raw.first == 255 {
            guard let layer = view.pipeline.pageShader(&reader, size: frame.size, reusing: old?.layer as? LoomLayer) else { return nil }
            return keep(layer, [])
        }
        var leaf = reader
        if kind == .control, raw.first == NodeKind.glassWave.rawValue, let element = leaf.hostedLeaf(size: frame.size) {
            let wave = old?.layer as? GlassWaveLayer ?? GlassWaveLayer(); wave.state.frameDriver = view
            wave.owner = element; element.renderObject = wave
            wave.bounds.size = frame.size; wave.contentsScale = view.themeScale; wave.rasterSpace = view.renderSpace
            wave.visible = view.renderer.fireTimersVisible; wave.configure(element, theme: view.appliedTheme); return keep(wave, [element])
        }
        if kind == .control, raw.first == NodeKind.particles.rawValue, let element = leaf.hostedLeaf(size: frame.size) {
            let layer = old?.layer as? LoomLayer ?? LoomLayer()
            let sprite = view.effectBudget == nil && LoomParticles.usesSpriteKit(element)
            layer.bounds.size = frame.size
            layer.owner = element; element.renderObject = layer
            sprites[ObjectIdentifier(layer)] = sprite ? element : nil
            view.renderer.applyEmitter(layer, element, hosted: !sprite)
            return keep(layer, [element])
        }
        if kind == .media {
            guard let element = reader.hostedLeaf(size: frame.size), element.kind == .media else { return nil }
            let native = view.rustDeferredLayout && view.hostsPageMedia && !element.style.image.hasPrefix("layer:")
            if native, let old, let field = old.layer as? FieldLayer, field.hosted == nil, old.size == frame.size, old.theme == theme, old.request.elementsEqual(raw[..<count]) { return field }
            guard native || view.hostedLayers != nil else { return CALayer() }
            if let old, let field = old.layer as? FieldLayer, field.hosted == nil { clear(old) }
            let layer = old?.layer as? LoomLayer ?? (native ? FieldLayer() : LoomLayer()), renderer = view.renderer
            layer.owner = element; layer.bounds.size = frame.size
            renderer.hostMedia(element, layer)
            if let host = layer.hosted?.layer {
                if host.superlayer !== layer { layer.insertSublayer(host, at: 0) }
                let corners = LoomCornerRadii(element.style.corners, fallback: element.style.cornerRadius)
                layer.cornerRadius = min(corners?.uniform ?? element.style.cornerRadius, min(frame.width, frame.height) / 2)
                layer.setMaskedCorners(corners?.maskedCorners ?? LoomCornerRadii.all)
                if #available(macOS 10.15, *) { layer.cornerCurve = corners?.continuous == true ? .continuous : .circular }
                layer.masksToBounds = element.style.clip || layer.cornerRadius > 0
            }
            if native, layer.hosted == nil, let field = layer as? FieldLayer { return host(element, field) }
            return keep(layer, [element])
        }
        var fast = reader, style = Style()
        if kind == .text || kind == .picture, let leaf = fast.readLeaf(into: &style, keeping: keptSpans) {
            if let paint = Self.directLeaf(view.pipeline, page: self, kind, style, leaf.font, leaf.foreground, frame.size, revealed) {
                if let old { drawn[id] = nil; clear(old) }
                return paint
            }
            if kind == .picture, leaf.kind == .image, style.isPlainLeaf, !view.nativeKinds.contains(.image), !style.image.hasPrefix(LoomFlights.ghostPrefix) {
                let renderer = view.renderer, source = view.images
                let held = old?.layer.superlayer != nil ? old?.elements.first?.renderObject as? ImageLayer : nil
                let kept = held?.source === source && held?.imageRenderer === renderer && held?.superlayer === old?.layer ? held : nil
                if kept == nil, let old { clear(old) }
                let e = (matches ? kept?.owner : nil) ?? Element.hostedLeaf(kind: .image, style: style, font: leaf.font, foreground: leaf.foreground, size: frame.size)
                let image = kept ?? ImageLayer(), layer = kept?.superlayer ?? CALayer()
                if kept == nil {
                    image.source = source; image.imageRenderer = renderer
                    layer.addSublayer(image)
                }
                if matches, kept != nil { e.place(frame.size) } else {
                    image.owner = e; e.renderObject = image
                    image.contentsScale = renderer.scale
                    if kept != nil, image.masksToBounds { image.masksToBounds = false }
                }
                image.frame = CGRect(origin: .zero, size: frame.size)
                renderer.postponingImages { image.configure(e, theme: renderer.theme) }
                return keep(layer, [e])
            }
        }
        #if !LOOM_NO_SWIFT_ENGINE
        if kind == .picture, matches, let old, let piece = old.piece, let element = old.elements.first, element.renderObject is ImageLayer,
           old.layer.superlayer != nil, piece.images === view.images, !view.nativeKinds.contains(.image) {
            element.place(frame.size)
            element.touched = true; element.dirty = [.layout, .paint]
            piece.render(element, removed: [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
            drawn[id] = Drawn(request: old.request, size: frame.size, theme: theme, scale: old.scale, elements: old.elements, layer: old.layer, piece: piece)
            return old.layer
        }
        #endif
        guard let rows = reader.rows() else { return nil }
        if kind == .glass || kind == .glassGroup { return surface(id, rows, frame, group: kind == .glassGroup).map { keep($0, []) } }
        guard let made = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: true) else { return nil }
        let isPlace = made.element.kind == .scene3D
        if isPlace || view.nativeKinds.contains(made.element.kind) && view.hostedLayers?(made.element) == nil {
            let layer = CALayer()
            if isPlace || made.element.kind.isInkedField { fieldPlaces.add(layer) }
            return layer
        }
        #if LOOM_NO_SWIFT_ENGINE
        view.runtime.document.refused("draw.piece.\(made.element.kind)", #function, made.element.style.id)
        return nil
        #else
        if view.refuseSwift("draw.piece.\(made.element.kind)", id: made.element.style.id) { if let old { releaseGlass(old) }; return CALayer() }
        view.traceSwift("draw.piece.\(made.element.kind)")
        var kept: (piece: Renderer, element: Element, layer: CALayer)?
        if kind == .control || kind == .picture, let old, let piece = old.piece, let shown = old.elements.first, shown.kind == made.element.kind, shown.renderObject != nil,
           old.layer.superlayer != nil, old.theme == theme, old.scale == view.themeScale, piece.images === view.images { kept = (piece, shown, old.layer) }
        if kept == nil, let old { releaseGlass(old) }
        kept?.element.take(made.element)
        let element = kept?.element ?? made.element, layer = kept?.layer ?? CALayer(), renderer = kept?.piece ?? Renderer(theme: view.appliedTheme, root: layer)
        renderer.glassPoolBox = view.renderer.glassPoolBox
        renderer.scale = view.themeScale; renderer.textSystem = view.textSystem; renderer.images = view.images; renderer.trust = view.trust
        renderer.isPiece = true; renderer.pieceDriver = view; renderer.fireTimersVisible = view.renderer.fireTimersVisible; renderer.shaderLibrary = view.renderer.shaderLibrary; renderer.portableShaders = view.renderer.portableShaders; renderer.hostedLayers = view.hostedLayers
        element.place(frame.size)
        if element.kind == .text { _ = view.textSystem.measureText(element, maxWidth: frame.width) }
        if element.kind == .segments || element.kind == .stepSlider { _ = view.textSystem.measureControl(element, maxWidth: frame.width) }
        renderer.render(element, removed: [], animation: 0, rootFrame: CGRect(origin: .zero, size: frame.size))
        drawn[id] = Drawn(request: request(), size: frame.size, theme: theme, scale: renderer.scale, elements: [element] + made.ancestors, layer: layer, piece: renderer)
        return layer
        #endif
    }

    private func surface(_ id: UInt64, _ rows: [LoomElementRow], _ frame: CGRect, group: Bool) -> CALayer? {
        guard let row = rows.first else { return nil }
        var style = Style()
        for (key, value) in row.properties where key == .backdrop || key == .corners || key == .cornerRadius || key == .pathData || key == .glassGroup { style.apply(key, value) }
        let descriptor = LoomBackdropStyle(style), layer = drawn[id]?.layer as? LoomLayer ?? LoomLayer()
        let renderer = view.renderer
        layer.bounds.size = frame.size
        if group { renderer.applyGlassGroup(layer, spacing: descriptor.glassGroup) }
        else {
            let corners = LoomCornerRadii(descriptor.corners, fallback: descriptor.cornerRadius)
            layer.cornerRadius = min(corners?.uniform ?? descriptor.cornerRadius, min(frame.width, frame.height) / 2)
            layer.setMaskedCorners(corners?.maskedCorners ?? LoomCornerRadii.all)
            renderer.applyBackdropSurface(layer, descriptor)
        }
        return layer
    }

    private func wallpaper() -> Value {
        let current = view.appliedTheme.currentWallpaper
        guard let mode = current.mode else { return .null }
        let parts: (kind: Int, colors: [LoomColor], intensity: CGFloat, rotation: CGFloat, size: CGSize)
        switch mode {
        case let .color(color): parts = (0, [color], 50, 0, .zero)
        case let .gradient(colors, rotation): parts = (1, colors, 50, rotation, .zero)
        case let .pattern(_, size, colors, intensity, rotation): parts = (2, colors, intensity, rotation, size)
        }
        let colors = parts.colors.map { Value.list((LoomTheme.srgbComponents($0) ?? [0, 0, 0, 1]).map { .double(min(1, max(0, $0))) }) }
        return .list([.int(parts.kind), .int(current.phase), .double(Double(parts.rotation)), .double(Double(parts.intensity)),
                                .double(Double(parts.size.width)), .double(Double(parts.size.height)), .list(colors)])
    }

    fileprivate var leasedLists: [Int32] { view.runtime.pageResourceLists ?? [] }
    fileprivate func finishPageRows() -> Bool { view.finishLazyRowRemovals([]) }

    private func hostRowWindows() -> Value? {
        let runtime = view.runtime
        guard runtime.hasLazyRowResources, !view.rustDeferredLayout || runtime.pageSession == nil else { return nil }
        return .list(runtime.lazyForEaches.compactMap { list in
            guard runtime.hasLazyRowResources(for: list) else { return nil }
            let node = Value.int(Int(list.node))
            if list.stickyRows == nil, !list.isLazyGrid, let (scroll, top) = list.verticalListPlace,
               let rows = list.lazyRows, !rows.isEmpty, list.rowOffsets.count == rows.count {
                let visible = LoomRowWindow(top: scroll.scrollOffset.y - top, viewport: scroll.frame.height, padding: view.lazyViewportPadding)
                let start = list.row(before: visible.lower), end = max(start, list.rowOffsets.prefixEnd { $0 <= visible.upper })
                if rows[start..<end].allSatisfy({ $0 != nil }) { return .list([node, .int(start), .int(end)]) }
            }
            return .list([node, .list(list.children.compactMap { $0.locals.last })])
        })
    }

    private func currentSurface() -> Surface {
        Surface(size: view.bounds.size, scale: view.themeScale, flags: (view.appliedTheme.isDark ? 1 : 0) | (view.isRightToLeftLayout ? 2 : 0)
                | (reducesMotion ? 4 : 0) | 16 | (view.renderer.dustFrozen ? 64 : 0),
                resources: resources, top: view.scrollInsets?.top ?? 0, bottom: (view.scrollInsets?.bottom ?? 0) + view.footerInset, hasInsets: view.scrollInsets != nil || view.footerInset > 0)
    }

    var clock: (() -> TimeInterval)?
    private var frameTime: TimeInterval { clock?() ?? Date().timeIntervalSince1970 }
    private func surfaceValues(_ s: Surface) -> [Value] {
        var base: [Value] = [.double(Double(s.size.width)), .double(Double(s.size.height)), .double(frameTime), .double(1), .double(Double(s.scale)), .int(s.flags), .null, .int(s.resources)]
        if s.hasInsets { base += [.double(Double(s.top)), .double(Double(s.bottom))] }
        if let rows = hostRowWindows() { if !s.hasInsets { base += [.null, .null] }; base.append(rows) }
        return base
    }

    private func open() -> Bool {
        if page != nil { pageAudio?.endPageAudio() }
        displaySession = nil; page = nil; mediaStale = true
        let scene = view.plugins.first { $0 is LoomPage3D } as? LoomPage3D
        display.sceneModel = scene?.usesPageScene == true ? scene?.sceneModel : nil
        display.sceneChanged = { [weak self] in self?.resources += 1; self?.sync(.update) }
        let runtime = view.runtime, theme = view.appliedTheme
        if !view.dropRegistered, runtime.pageSession != nil, runtime.document.nodes.contains(where: { $0.props.contains { $0.key == .onDrop || $0.key == .onDropHover } }) {
            view.registerDropTypesIfNeeded()
        }
        defer { simpleText = loomRustControls ? page.map { loom_find_simple($0.id) } == true : runtime.document.nodes.allSatisfy(Self.supportsText) }
        spokenItems.removeAll(); spokenScroll = nil
        scrollBranches = LoomRustPage.scrollBranches(runtime.document.nodes)
        let colors = LoomRustSession.colors(theme)
        let current = currentSurface(); surface = current
        if let session = runtime.pageSession as? LoomRustSession {
            session.owner = self
            page = session.handle
            return session.theme(colors, wallpaper()) && session.render(surfaceValues(current), [])
        }
        view.traceSwift("vm.displayOnly")
        runtime.setRustSync(true)
        displaySession = LoomRustSession(runtime, owner: self, settings: .list(surfaceValues(current)), colors: colors, backdrop: wallpaper())
        page = displaySession?.handle
        return page != nil
    }

    private func step(_ events: [Value], _ scrolls: [Value]) -> Bool {
        guard let page, let surface else { return false }
        mediaStale = true
        if let session = view.runtime.pageSession as? LoomRustSession { return events.allSatisfy { $0.asList.map(session.send) != nil } && session.render(surfaceValues(surface), scrolls) }
        return page.advance(surfaceValues(surface), events, scrolls)
    }

    private var scrollingToRow = false, flashOnArrival: String?
    var hostedPaths: [LoomScrollPathContent] { drawn.values.compactMap { ($0.layer as? LoomLayer)?.hosted as? LoomScrollPathContent } }
    func revealReady(_ id: String) -> Bool? { isLive ? page.map { loom_reveal_ready($0.id, Array(id.utf8), id.utf8.count) } : nil }
    func revealLocation(_ id: String, in scroll: Element? = nil) -> LoomRevealLocation? {
        guard isLive, let page else { return nil }
        let instance = scroll.flatMap { e in places.first { $0.element === e }?.instance }.map(UInt32.init) ?? .max
        let row = loom_reveal_location(page.id, Array(id.utf8), id.utf8.count, instance)
        return row.found ? row : nil
    }
    func pulse(_ id: String, _ since: TimeInterval) {
        guard let page, let row = revealLocation(id) else { return }
        for layer in display.layers(page: page.id, node: row.node, ordinal: row.ordinal) { LoomRevealMotion.pulse(layer, since: since) }
    }
    func reveal(_ id: String, _ edge: LoomRevealEdge?, _ previous: String, _ animated: Bool, _ flash: Bool) -> Bool {
        guard jump(id, edge == nil ? 4 : edge == .top ? 5 : 6, previous, view.themeScale, animated) else { return false }
        flashOnArrival = flash ? id : nil
        sync(.scroll); flushPendingSync(); return revealLocation(id) != nil
    }
    private func flashArrival() {
        guard !scrollingToRow, let id = flashOnArrival else { return }
        flashOnArrival = nil
        guard let f = revealLocation(id)?.frame else { return }
        _ = LoomRevealMotion.flash(frame: CGRect(x: f.x, y: f.y, width: f.width, height: f.height), color: LoomRevealRuntimePlan.lightColor(view.theme), delay: 0, in: root)
    }
    private func indexedScroll(_ name: String?) -> Element? {
        guard let page, !places.isEmpty else { return nil }
        let id = Array((name ?? "").utf8), i = loom_scroll_instance(page.id, id, id.count, name != nil)
        return places.first { $0.instance == i }?.element
    }
    func enqueue(_ request: LoomScrollRequest) -> Bool {
        switch request.target {
        case let .anchor(name, offset): jump(request.id, 0, name, offset, request.animated)
        case let .reveal(gap): jump(request.id, 1, "", gap, request.animated)
        case let .offset(y): jump(request.id, 2, "", y, request.animated)
        case let .by(dy): jump(request.id, 3, "", dy, request.animated)
        }
    }
    private func jump(_ id: String, _ kind: UInt8, _ anchor: String, _ value: CGFloat, _ animated: Bool) -> Bool {
        let id = Array(id.utf8), anchor = Array(anchor.utf8), moving = isLive ? view.layerScroll?.moving : nil
        if moving != nil { flushPendingSync() }
        guard isLive, let page else { return false }
        func ask(queues: Bool) -> LoomScrollJump { loom_scroll_enqueue(page.id, id, id.count, kind, anchor, anchor.count, value, animated, queues) }
        if let e = moving, case let jump = ask(queues: false), places.contains(where: { $0.element === e && $0.instance == jump.scroll }) { view.layerScroll?.yield(e, toEdge: jump.edge) }
        guard ask(queues: true).taken else { return false }
        scrollingToRow = true; return true
    }
    private func readMotion() -> [LoomRustScroll]? {
        guard let motion = page?.motion else { return nil }
        (isMoving, hasBusy, scrollingToRow, deadline) = (motion.flags & 1 != 0, motion.flags & 2 != 0, motion.flags & 4 != 0, motion.deadline)
        return motion.scrolls
    }

    private func scrollElements() -> [Int32: [Element]] { elements({ $0.kind.isScroll }, branches: scrollBranches) }

    static func scrollBranches(_ nodes: [Node]) -> [Bool] {
        var known = [Bool?](repeating: nil, count: nodes.count)
        func holds(_ index: Int32) -> Bool {
            guard nodes.indices.contains(Int(index)) else { return true }
            let node = nodes[Int(index)]
            if let known = known[Int(index)] { return known }
            let found = node.children.reduce(false) { holds($1) || nodes.indices.contains(Int($1)) && nodes[Int($1)].kind.isScroll || $0 }
            known[Int(index)] = found
            return found
        }
        return nodes.indices.map { holds(Int32($0)) }
    }

    private func elements(_ isWanted: (Element) -> Bool, branches: [Bool] = []) -> [Int32: [Element]] {
        var result: [Int32: [Element]] = [:]
        func visit(_ e: Element) {
            if isWanted(e) { result[e.node, default: []].append(e) }
            if !branches.indices.contains(Int(e.node)) || branches[Int(e.node)] { e.children.forEach(visit) }
        }
        visit(view.runtime.root)
        return result
    }

    private func remeasureMedia() {
        medias = nil
        guard !measured.isEmpty else { return }
        measured = measured.filter { $0.value.element != nil }
        guard measured.values.contains(where: { $0.element?.frame.width == $0.size.width && $0.element?.frame.height != $0.size.height }) else { return }
        measured.removeAll(); resources += 1
    }

    private var pageStrips: [Int32: Element] = [:], contentResized = false, slipped: [Element] = []
    private func distances(_ elements: inout [Int32: [Element]]?, adoptOffset: Bool = false) -> [Value]? {
        guard let scrolls = readMotion() else { return nil }
        if adoptOffset || view.rustDeferredLayout, lostScroll(from: places, to: scrolls) {
            view.wakeSwiftLayout(); elements = nil
        }
        let shifted = adoptOffset ? [] : places.filter { $0.shift != 0 }
        places.removeAll(keepingCapacity: true); guard !scrolls.isEmpty else { return [] }
        var known = elements ?? scrollElements(), counts: [Int32: Int] = [:]
        if !adoptOffset, view.rustDeferredLayout { known.merge(pageStrips.mapValues { [$0] }) { built, _ in built } }
        if adoptOffset, view.rustDeferredLayout, !view.runtime.hasPagers, let page {
            for s in scrolls where known[s.node] == nil && view.runtime.document.nodes.indices.contains(Int(s.node)) {
                guard case let node = view.runtime.document.nodes[Int(s.node)], node.kind.isScroll, let bytes = LoomRustHandle.bytes(LoomRustElement(page.id, UInt32(s.instance))) else { continue }
                var reader = LoomRustReader(bytes), style = Style()
                guard let leaf = reader.readLeaf(into: &style), leaf.kind == node.kind else { continue }
                let strip = Element.hostedTarget(pageStrips[s.node], node: s.node, props: node.props, locals: [], style: style, font: leaf.font, foreground: leaf.foreground, kind: node.kind)
                (pageStrips[s.node], known[s.node]) = (strip, [strip])
            }
        }
        if adoptOffset, scrolls.contains(where: { let i = counts[$0.node, default: 0]; counts[$0.node] = i + 1; return i >= (known[$0.node]?.count ?? 0) }) {
            view.wakeSwiftLayout(); known = scrollElements()
        }
        elements = known
        var seen: [Int32: Int] = [:], result: [Value] = []
        let deferred = view.rustDeferredLayout
        for scroll in scrolls {
            let index = seen[scroll.node, default: 0]; seen[scroll.node] = index + 1
            guard let same = known[scroll.node], index < same.count, case let element = same[index] else { continue }
            let isBuilt = pageStrips[scroll.node].map { $0 !== element } == true
            if isBuilt { pageStrips[scroll.node] = nil }
            if adoptOffset || isBuilt, case let (moved, resized) = element.adoptRustScroll(content: scroll.content, size: scroll.size, offset: scroll.offset) {
                contentResized = contentResized || resized
                if moved, !deferred, !view.natives.isEmpty { slipped.append(element) }
                else if moved, scroll.row != nil { deferRowReport(element) }
            }
            var place = LoomRustPlace(element, scroll, lists: deferred ? [] : view.runtime.lazyForEaches)
            place.shift = shifted.first { $0.instance == scroll.instance && $0.element === element }?.shift ?? 0
            places.append(place)
            let stretched = element.kind == .scroll && element.scrollPosition != scroll.offset.y
            if !isBuilt, !adoptOffset || stretched, let request = place.request(deferred: deferred) { result.append(request) }
        }
        if adoptOffset, deferred, view.runtime.hasPagers { places.forEach(adoptPager) }
        return result
    }

    private func lostScroll(from places: [LoomRustPlace], to scrolls: [LoomRustScroll]) -> Bool {
        var left = places.reduce(into: [Int32: Int]()) { if let element = $1.element, element.rendered { $0[element.node, default: 0] += 1 } }
        for scroll in scrolls { left[scroll.node]? -= 1 }
        if let pager = view.paging.pager, !scrolls.contains(where: { $0.node == pager.node }) { view.paging.reset() }
        return places.contains { place in
            guard let element = place.element, left[element.node, default: 0] > 0 else { return false }
            guard scrolls.contains(where: { $0.node == element.node }) else { element.rendered = false; return false }
            return element.kind == .scroll || element === view.paging.pager
        }
    }

    func alignSwiftScrolls() -> Bool {
        guard isLive else { return false }
        var moved = false, known: [Int32: [Element]]?
        if !pageStrips.isEmpty { _ = distances(&known) }
        for var place in places {
            if place.align(to: view.runtime.lazyForEaches, shift: slid == place.instance ? shown : 0, settled: view.settleLazyRowsForRustWake) { moved = true }
        }
        return moved
    }

    @discardableResult func deferRowReport(_ scroll: Element) -> Bool {
        guard view.onScroll != nil || view.documentLiveScroll === scroll else { return false }
        if !slipped.contains(where: { $0 === scroll }) { slipped.append(scroll) }
        return true
    }

    func noteRowShift(_ scroll: Element, by delta: CGFloat) {
        guard loomRustControls, let index = places.firstIndex(where: { $0.element === scroll && $0.row != nil }) else { return }
        places[index].shift += delta
    }

    func holdSwiftScrolls() { for index in places.indices { places[index].hold(shown: slid == places[index].instance ? shown : 0) } }
    func adoptRustScrolls() {
        if !pagePins.isEmpty { showPinned() }
        for index in places.indices { places[index].adopt() }
    }

    func adopt(_ overlay: CALayer, frame: CGRect) {
        let glass = drawn.values.lazy.filter { $0.elements.isEmpty }.compactMap { $0.layer.superlayer }.first { shown in
            let placed = shown.convert(shown.bounds, to: root)
            return abs(placed.minX - frame.minX) < 1 && abs(placed.minY - frame.minY) < 1 && abs(placed.width - frame.width) < 1 && abs(placed.height - frame.height) < 1
        }
        let parent = glass?.superlayer ?? root
        if let glass { parent.insertSublayer(overlay, above: glass) } else { parent.insertSublayer(overlay, at: 0) }
        overlay.frame = parent.convert(frame, from: root)
        adopted = overlay
    }

    func fill(_ element: Element, with color: CGColor?, duration: Double) {
        guard isLive, color != nil || fills[ObjectIdentifier(element)] != nil else { return }
        let fill = fills[ObjectIdentifier(element)] ?? Fill(element: element), layer = fill.layer
        if color == nil { fills[ObjectIdentifier(element)] = nil } else { fills[ObjectIdentifier(element)] = fill }
        let fade = CABasicAnimation(keyPath: "backgroundColor"), none = (color ?? layer.backgroundColor)?.copy(alpha: 0)
        (fade.fromValue, fade.duration) = (layer.presentation()?.backgroundColor ?? none, max(duration, 0.001))
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        if color == nil { CATransaction.setCompletionBlock { layer.removeFromSuperlayer() } } else if layer.superlayer == nil { place(fill) }
        layer.backgroundColor = color ?? none
        layer.add(fade, forKey: "loom.fill")
    }

    func rippleHost(of element: Element) -> CALayer? {
        guard isLive else { return nil }
        let host = Fill(element: element)
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        dropFadedRipples()
        place(host)
        guard host.layer.superlayer != nil else { return nil }
        ripples.append(host)
        return host.layer
    }

    private func dropFadedRipples() {
        ripples.removeAll { host in
            guard host.element == nil || host.layer.sublayers?.isEmpty != false else { return false }
            host.layer.removeFromSuperlayer()
            return true
        }
    }

    private func place(_ fill: Fill) {
        if let element = fill.element, let color = fills[ObjectIdentifier(element)]?.layer, color !== fill.layer, let space = color.superlayer {
            space.insertSublayer(fill.layer, above: color)
            fill.layer.frame = color.frame
            fill.layer.cornerRadius = color.cornerRadius
            if #available(macOS 10.15, *) { fill.layer.cornerCurve = color.cornerCurve }
            fill.anchor = (color, .zero)
            return
        }
        guard let element = fill.element, let shown = layers(of: [element])[ObjectIdentifier(element)], let first = shown.first, let space = first.superlayer else { return }
        let layer = fill.layer, frame = view.rect(of: element), inner = first.convert(frame, from: view.content), holds = shown.count == 1 && first.sublayers?.isEmpty == false && first.bounds.insetBy(dx: -1, dy: -1).contains(inner)
        if holds { first.insertSublayer(layer, at: 0) } else if (view.appliedTheme.colorOrNil(element.style.background)?.alpha ?? 0) > 0 { space.insertSublayer(layer, above: first) } else { space.insertSublayer(layer, below: first) }
        layer.frame = holds ? inner : space.convert(frame, from: view.content)
        layer.cornerRadius = min(element.style.cornerRadius, layer.bounds.height / 2)
        if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
        fill.anchor = holds ? nil : (first, CGPoint(x: layer.position.x - first.position.x, y: layer.position.y - first.position.y))
        if selectionMark.superlayer === space { selectionMark.removeFromSuperlayer(); showSelection() }
    }

    var isColored: Bool { !fills.isEmpty || !ripples.isEmpty }
    private func placeFills() {
        guard isColored else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        for (key, fill) in fills where fill.element == nil { fill.layer.removeFromSuperlayer(); fills[key] = nil }
        dropFadedRipples()
        for fill in Array(fills.values) + ripples {
            guard let space = fill.layer.superlayer, let (anchor, offset) = fill.anchor, anchor.superlayer === space else { place(fill); continue }
            fill.layer.position = CGPoint(x: anchor.position.x + offset.x, y: anchor.position.y + offset.y)
        }
    }

    func place(of field: Element) -> CALayer? {
        if view.rustDeferredLayout, let anchor = inputLayer(field) { return anchor }
        if let place = placedFields.object(forKey: field), isShown(place) { return place }
        guard isLive else { return nil }
        looseFields.add(field); return nil
    }

    func visiblePlayback(in rect: CGRect) -> Set<ObjectIdentifier>? {
        guard isLive else { return nil }
        let players: [Value] = drawn.compactMap { key, item in
            guard let name = (item.layer as? LoomLayer)?.hosted?.playbackVisibleAncestorID, isShown(item.layer) else { return nil }
            return .list([.int(Int(key >> 8)), .string(name)])
        }
        var visible = Set<ObjectIdentifier>()
        guard !players.isEmpty, !rect.isEmpty, var answer = observe([.string("visiblePlayback"), .list(players), .double(rect.minX), .double(rect.minY), .double(rect.width), .double(rect.height), .int(Int(slide.instance)), .double(slide.distance)]) else { return visible }
        while let key = answer.integer(8), let slot = drawn[key << 8 | UInt64(LoomMacResource.media.rawValue)] { visible.insert(ObjectIdentifier(slot.layer)) }
        return visible
    }

    func isShown(_ layer: CALayer) -> Bool {
        var top = layer, own: CALayer = root
        while let next = top.superlayer { if top === display.upperRoot, next === view.raisedView?.content.superlayer { return true }; top = next }
        while let next = own.superlayer { own = next }
        return top === own || top.delegate is LoomPresentationHost
    }

    private func placeHostedLayers() {
        if !sprites.isEmpty || !view.spriteViews.isEmpty { view.syncSprites() }
        if view.renderer.gradientSpaces.hasBindings { view.renderer.gradientSpaces.resample(in: view.renderer.root) }
        guard view.rustDeferredLayout else { return }
        for (key, layer) in fieldLayers {
            let frame = layer.convert(layer.bounds, to: view.content)
            if layer.inputFrame != frame || view.controlElements[key] == nil {
                layer.inputFrame = frame
                view.controlElements[key] = layer.owner
                inputsChanged = true
            }
        }
        guard inputsChanged else { return }
        inputsChanged = false
        if hasUpperPlane { raisePlane() }
        view.syncFields(resizeOnly: true)
    }

    func placeLooseFields() { if looseFields.count > 0 { placeFields(looseFields.allObjects, inRust: true) } }

    func placeFields(_ fields: [Element]? = nil, inRust: Bool) {
        let places = inRust ? fieldPlaces.allObjects.filter { (fields == nil || $0.sublayers?.isEmpty != false) && isShown($0) } : []
        guard !inRust || !places.isEmpty else { return }
        for element in fields ?? Array(elements({ $0.kind.isInkedField || $0.kind == .scene3D }).values.joined()) {
            guard let own = element.renderObject as? CALayer else { continue }
            let control = view.natives[ObjectIdentifier(element)], inked = own as? LoomInkedField
            guard control != nil || inked != nil || element.kind == .scene3D else { continue }
            let frame = own.convert(own.bounds, to: view.content), last = placedFields.object(forKey: element)
            let found = places.filter { place in
                let shown = place.convert(place.bounds, to: root)
                return abs(shown.minX - frame.minX) < 1 && abs(shown.minY - frame.minY) < 1 && abs(shown.width - frame.width) < 1 && abs(shown.height - frame.height) < 1
            }
            guard let place = !inRust ? own : found.first(where: { $0 === last }) ?? found.first else { continue }
            looseFields.remove(element)
            if inRust { placedFields.setObject(place, forKey: element) } else { placedFields.removeObject(forKey: element) }
            inked?.inkPlace = inRust ? place : nil
            let host = control?.view.superview ?? view
            (control as? LoomSearchFieldControl)?.search.attach(to: place, in: host)
            (control as? LoomTokenFieldControl)?.field.attach(to: place, in: host)
            if element.kind == .scene3D { view.plugins.forEach { $0.didPlace(element) } }
        }
    }

    func isStatic(_ e: Element) -> Bool { places.isEmpty || view.rustNativeBlocker == nil || !sequence(first: e, next: { $0.parent }).contains { $0.kind.isScroll } }
    var hasUpperPlane: Bool { display.upperRoot.sublayers?.isEmpty == false }
    func hitsForeground(_ point: CGPoint) -> Bool? {
        guard view.rustDeferredLayout, var reply = answer([.string("foreground"), .double(point.x), .double(point.y)], geometry: true) else { return nil }
        return reply.byte().map { $0 != 0 }
    }
    func shield(in bounds: CGRect) -> LoomDropShieldPlan? {
        guard view.rustDeferredLayout, var reply = answer([.string("dropShield"), .double(bounds.minX), .double(bounds.minY), .double(bounds.width), .double(bounds.height)]) else { return nil }
        var plan = LoomDropShieldPlan()
        if let kinds = reply.byte(), let x = reply.double(), let y = reply.double(), let w = reply.double(), let h = reply.double() { plan.cover(CGRect(x: x, y: y, width: w, height: h), kinds: kinds) }
        return plan
    }

    private func raisePlane() { _ = view.raisedLayerHost(); attach(); view.raiseAboveNatives() }
    private func attach() {
        guard let layer = view.content.superlayer else { return }
        if let raised = view.raisedView, let plane = raised.content.superlayer {
            if display.upperRoot.superlayer !== plane { plane.insertSublayer(display.upperRoot, above: raised.content) }
        } else if display.upperRoot.superlayer !== layer { layer.addSublayer(display.upperRoot) }
        guard root.superlayer !== layer else { return }
        layer.insertSublayer(root, above: view.content)
        display.lowerRoot.actions = root.actions
        display.upperRoot.actions = root.actions
        display.upperRoot.masksToBounds = true; display.lowerRoot.masksToBounds = true
        display.lowerRoot.zPosition = LoomView.belowPlaneZ
        layer.insertSublayer(display.lowerRoot, at: 0)
    }

    private func sendRoutes(_ page: UInt64) {
        routesChanged = false
        let routes = view.presentationRoutes.values.compactMap { route in route.element.flatMap { element in route.host.map { (element, $0) } } }
        guard !routes.isEmpty || !hosted.isEmpty else { return }
        var found: [(element: Element, host: LoomPresentationHost)] = []
        if !routes.isEmpty {
            forEachName(where: { element in routes.contains { $0.0 === element } }) { element, name in
                display.route(page: page, index: UInt(found.count), node: UInt32(bitPattern: element.node), ordinal: name)
                found.append(contentsOf: routes.filter { $0.0 === element })
            }
        }
        display.route(page: page, index: UInt(found.count), node: .max, ordinal: 0)
        for index in found.count ..< max(found.count, hosted.count) { detachRoute(index) }
        hosted = found.map { Hosted(host: $0.host, origin: $0.element.layoutFrameInRoot.origin) }
    }

    final class BorrowedLayer {
        let row: String
        let part: (node: UInt32, index: UInt32)?

        init(_ source: Element, part element: Element? = nil) {
            row = source.style.id
            guard let element else { part = nil; return }
            var index: UInt32 = 0, found = false
            source.forEachDescendant { child in
                if child === element { found = true }
                else if !found && child.node == element.node { index += 1 }
            }
            part = (UInt32(bitPattern: element.node), index)
        }
    }

    func layers(id: String) -> [CALayer] { layers(id: id, part: nil) }

    private func layers(id: String, part: (node: UInt32, index: UInt32)?) -> [CALayer] {
        guard !id.isEmpty, let page else { return [] }
        flushPendingSync()
        guard var reply = observe([.string("namedLayer"), .string(id)]), let key = reply.integer(8),
              let node = reply.integer(4), let name = reply.integer(4) else { return [] }
        if let part { return display.layers(page: page.id, node: part.node, ordinal: UInt32(name) & ~4095 | part.index & 4095) }
        if let pin = pagePins[key], let layer = pinnedLayers[ObjectIdentifier(pin)] { return [layer] }
        return display.layers(page: page.id, node: UInt32(node), ordinal: UInt32(name))
    }

    func pinnedLayer(of element: Element) -> CALayer? {
        if let layer = pinnedLayers[ObjectIdentifier(element)] { return layer }
        guard !pagePins.isEmpty, element.style.rowPin != .null else { return nil }
        if !element.style.id.isEmpty, var reply = observe([.string("namedLayer"), .string(element.style.id)]), let id = reply.integer(8), let pin = pagePins[id] { return pinnedLayers[ObjectIdentifier(pin)] }
        var layer: CALayer?
        forEachName(where: { $0 === element }) { layer = display.pinnedLayer(node: UInt32(bitPattern: $0.node), ordinal: $1) }
        return layer
    }

    func layers(of rows: [Element]) -> [ObjectIdentifier: [CALayer]] {
        guard isLive, let page, !rows.isEmpty else { return [:] }
        flushPendingSync()
        var wanted = Set<ObjectIdentifier>(), layers: [ObjectIdentifier: [CALayer]] = [:]
        for row in rows {
            let key = ObjectIdentifier(row)
            if let borrowed = row.renderObject as? BorrowedLayer {
                layers[key] = self.layers(id: borrowed.row, part: borrowed.part)
            } else if row.parent == nil, row !== view.runtime.root, !row.style.id.isEmpty {
                layers[key] = self.layers(id: row.style.id)
            } else { wanted.insert(key) }
        }
        guard !wanted.isEmpty else { return layers }
        forEachName(where: { wanted.contains(ObjectIdentifier($0)) }) { element, name in
            layers[ObjectIdentifier(element)] = display.layers(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
        }
        return layers
    }

    private var jumps: [ObjectIdentifier: (animation: CABasicAnimation, layers: [CALayer])] = [:]
    private var slide: LoomPageSlide { slid.map { .init(distance: shown, instance: UInt32($0)) } ?? .init() }
    func blocksPaging(_ p: CGPoint) -> Bool { page.map { loom_paging_blocked($0.id, p.x, p.y, slide) } ?? false }
    func blocksWheel(_ p: CGPoint, paging: Bool) -> Bool { page.map { loom_wheel_blocked($0.id, p.x, p.y, paging, slide) } ?? false }
    private var segmentTarget = LoomSegmentTarget()
    var maximumScrollOffset: CGFloat { CGFloat(segmentTarget.limit) }
    func segments(at p: CGPoint) -> LoomSegmentsWheelTarget? {
        guard let page else { return nil }; segmentTarget = loom_segment_target(page.id, p.x, p.y, slide)
        return segmentTarget.page == 0 ? nil : self
    }
    func scrollWheel(deltaX: CGFloat, deltaY: CGFloat, shift: Bool) -> Bool {
        guard isLive, segmentTarget.page == page?.id else { return false }
        let step = loom_segment_turn(segmentTarget, deltaX, deltaY, shift)
        if step == 2 { surface = nil; sync(.scroll); flushPendingSync() }
        return step != 0
    }
    private var lentRows: [UInt64: Element] = [:], heldRows = Set<UInt64>(), foundRows: [UInt64] = []
    func target(of input: LoomPageInput, at p: CGPoint) -> Element? {
        guard let page else { return nil }
        let point = view.projectedPoint(fromView: p)
        let target = switch input {
        case .scroll: loom_wheel_handler(page.id, point.x, point.y, slide)
        case .swipe, .reveal: loom_swipe_target(page.id, point.x, point.y, input == .reveal, slide)
        case .magnify, .rotate: loom_pinch_handler(page.id, point.x, point.y, input == .rotate, slide)
        }
        guard target != .max else { return nil }
        if input != .reveal, let own = namedElement(target) { return own }
        return lendRow([.int(Int(target >> 32)), .int(Int(UInt32(truncatingIfNeeded: target)))])
    }
    func lends(_ e: Element) -> Bool {
        guard isLive, let identity = lentRows.first(where: { $0.value === e })?.key else { return false }
        return lendRow([.int(Int(truncatingIfNeeded: identity))]) === e
    }
    func builtElement(_ identity: UInt64) -> Element? {
        view.prepareInput()
        guard var reply = answer([.string("lentRow"), .int(Int(truncatingIfNeeded: identity))], geometry: true, allowsPending: true, awake: true),
              reply.integer(8) == identity, let node = reply.integer(4), let ordinal = reply.integer(4) else { return nil }
        return namedElement(node << 32 | ordinal)
    }
    func lendRow(_ name: [Value]) -> Element? {
        if let openingAnchor, name == [.string(openingAnchor.style.id)] { return openingAnchor }
        guard var reply = answer([.string("lentRow")] + name, geometry: true, allowsPending: true, awake: true), let identity = reply.integer(8),
              let node = reply.integer(4), let ordinal = reply.integer(4), let direction = reply.byte(), let frame = reply.rect() else { return nil }
        if let strip = pageStrips[Int32(truncatingIfNeeded: node)], ordinal == 0 { return strip }
        let known = lentRows[identity], row: Element
        if known == nil || known?.parent != nil, let own = namedElement(node << 32 | ordinal) { row = own }
        else {
            guard let lent = readTarget(&reply, node: Int(node), keeping: known) else { return nil }
            lent.adoptRustFrame(frame, direction: direction, choice: 0)
            lent.rendered = true; row = lent
        }
        lentRows[identity] = row
        foundRows = (foundRows.filter { $0 != identity } + [identity]).suffix(3)
        lentRows = lentRows.filter { heldRows.contains($0.key) || foundRows.contains($0.key) }
        return row
    }
    func heldLayer(of row: Element, starts: Bool = false) -> CALayer? {
        guard isLive, let identity = lentRows.first(where: { $0.value === row })?.key else { return nil }
        if starts, heldRows.insert(identity).inserted {
            display.hold(row: identity, isHeld: true)
            surface = nil; sync(.update)
        }
        guard heldRows.contains(identity), lendRow([.int(Int(truncatingIfNeeded: identity))]) === row else { return nil }
        return display.hold(row: identity, isHeld: true)
    }
    func releaseRow(_ row: Element?) {
        for (identity, element) in lentRows where element === row && heldRows.remove(identity) != nil {
            display.hold(row: identity, isHeld: false)
        }
    }
    private func namedElement(_ target: UInt64) -> Element? {
        guard target != .max else { return nil }
        var found: Element?
        forEachName(where: { UInt32(bitPattern: $0.node) == UInt32(target >> 32) }) { e, name in
            if name == UInt32(truncatingIfNeeded: target) { found = e }
        }
        return found
    }
    func keepPage(_ index: Int, in pager: Element) {
        if let place = places.first(where: { $0.element === pager }), observe([.string("keepPage"), .int(place.instance), .int(index)]) != nil { surface = nil }
    }

    private(set) var pagerMeasures: Int?
    private func adoptPager(_ place: LoomRustPlace) {
        guard let pager = place.element, pager.isPager, var reader = observe([.string("pagerLayout"), .int(place.instance)]),
              let measures = reader.count(), let direction = reader.byte(), reader.count() == pager.pageCount,
              let selected = reader.count(), let kept = reader.count(), let frame = reader.rect() else { return }
        pagerMeasures = measures
        pager.adoptRustFrame(frame, direction: direction)
        pager.adoptPager(selected: selected - 1, keeping: kept - 1)
        for page in pager.layoutChildren {
            guard let flags = reader.byte(), let frame = reader.rect(), let proposal = reader.size() else { return }
            page.adoptRustFrame(frame, direction: flags, rendered: flags & 4 != 0, proposal: flags & 8 == 0 ? proposal : nil)
        }
    }

    func pager(at point: CGPoint) -> Element? {
        guard var reply = hits("hitPager", at: point), let hit = reply.count(),
              let pager = places.first(where: { $0.instance == hit })?.element, pager.isPager, pager.pageCount > 1 else { return nil }
        return pager
    }
    func wheelHit(_ p: CGPoint?, horizontal: Bool, bouncing: Bool) -> Element? {
        guard let page, !places.isEmpty else { return nil }
        let hit = loom_wheel_hit(page.id, Double(p?.x ?? .nan), Double(p?.y ?? .nan), horizontal, bouncing, slide)
        return places.first { $0.instance == hit }?.element
    }
    var hasScrolls: Bool { !places.isEmpty }
    var liveScrolls: [Element] { places.compactMap(\.element) }
    func displayFrame(_ e: Element) -> CGRect? {
        if e === openingAnchor { return e.frame }
        if e.renderObject is BorrowedLayer { return e.frame }
        guard isLive, !isWorking, view.rustDeferredLayout else { return nil }
        if e.kind.isScroll {
            flushPendingSync()
            return isLive ? shownFrame(of: e) : nil
        }
        guard !e.style.id.isEmpty, let at = address(e) else { return nil }
        return readFrame([.string("rect")] + at)
    }
    func shownFrame(of e: Element) -> CGRect? {
        guard let page, let place = places.first(where: { $0.element === e }) else { return nil }
        let r = loom_scroll_frame(page.id, UInt32(place.instance), slide)
        return r.x.isFinite ? CGRect(x: r.x, y: r.y, width: r.width, height: r.height) : nil
    }
    func rowContent(_ e: Element) -> CGPoint? {
        guard isLive, let page, let i = places.first(where: { $0.element === e })?.instance else { return nil }
        let p = loom_row_content(page.id, UInt32(i), slide)
        return p.x.isFinite ? CGPoint(x: p.x, y: p.y) : nil
    }
    func jumpLayers(_ e: Element) -> [CALayer] {
        guard let page, let place = places.first(where: { $0.element === e }) else { return [] }
        return display.layers(page: page.id, node: .max, ordinal: UInt32(place.instance))
    }
    var hasJumps: Bool { !jumps.isEmpty }
    func jumpLayer(_ e: Element) -> CALayer? { jumps[ObjectIdentifier(e)]?.layers.first }
    func jump(_ e: Element, stop: Bool = false) -> LoomLiveFlight? {
        let id = ObjectIdentifier(e)
        guard let (a, layers) = jumps[id] else { return nil }
        let residual = layers.first.flatMap { l in l.presentation().map { $0.position.y - l.position.y } } ?? (a.fromValue as? NSValue)?.pointValue.y ?? 0
        let p = loom_scroll_displayed(view.restingScrollOffset(of: e), residual, a.beginTime, a.duration, CACurrentMediaTime())
        if stop || !p.active { clearJump(id) }
        return p.active ? p : nil
    }
    private func clearJump(_ id: ObjectIdentifier) { jumps.removeValue(forKey: id)?.layers.forEach { $0.removeAnimation(forKey: "loom.scroll.jump") } }
    func installJump(_ e: Element, _ displacement: CGFloat, _ duration: Double, _ timing: LoomTiming?) {
        let id = ObjectIdentifier(e), a = ScrollLayer.flight(displacement, CACurrentMediaTime(), duration, timing, LoomScrollMotionPlan.resolvedScreenRate(view.screenRate))
        jumps[id] = (a, []); flyScrolls(); view.notePinnedRowsGlide()
        view.scheduleScrollCompletion(duration) { [weak self, weak a] in if let self, let a, self.jumps[id]?.animation === a { self.clearJump(id) } }
    }
    private func flyScrolls() {
        if loomRustControls {
            guard isLive, !jumps.isEmpty, let page else { return }
            for place in places {
                guard let e = place.element, let (a, old) = jumps[ObjectIdentifier(e)] else { continue }
                let layers = display.layers(page: page.id, node: .max, ordinal: UInt32(place.instance))
                for layer in old where !layers.contains(layer) { layer.removeAnimation(forKey: "loom.scroll.jump") }
                for layer in layers where layer.animation(forKey: "loom.scroll.jump") == nil { layer.add(a, forKey: "loom.scroll.jump") }
                jumps[ObjectIdentifier(e)] = (a, layers)
            }
            return
        }
        flying.removeAll { flight in
            guard flight.content.animation(forKey: flight.key) == nil else { return false }
            flight.layers.forEach { $0.removeAnimation(forKey: flight.key) }
            return true
        }
        guard isLive, let page else { return }
        for place in places {
            guard let scroll = place.element?.renderObject as? ScrollLayer, scroll.activeNavigation != nil else { continue }
            let layers = display.layers(page: page.id, node: .max, ordinal: UInt32(place.instance))
            for key in scroll.content.animationKeys() ?? [] where key.hasPrefix(ScrollLayer.residualPrefix) {
                guard let flight = scroll.content.animation(forKey: key) as? CABasicAnimation else { continue }
                for layer in layers where layer.animation(forKey: key) == nil { layer.add(flight, forKey: key) }
                flying.removeAll { $0.key == key && $0.content === scroll.content }
                flying.append((key, scroll.content, layers))
            }
        }
    }

    private func forEachName(where isWanted: (Element) -> Bool, _ body: (Element, UInt32) -> Void) {
        let wanted = Set(elements(isWanted).keys)
        guard !wanted.isEmpty else { return }
        Self.forEachName(view.runtime.root, nodes: wanted, where: isWanted, body)
    }

    fileprivate static func forEachName(_ root: Element, nodes: Set<Int32>? = nil, where isWanted: (Element) -> Bool, _ body: (Element, UInt32) -> Void) {
        var seen: [UInt64: UInt32] = [:]
        func visit(_ element: Element, _ outer: UInt32) {
            let row = outer != 0 ? outer : element.parent?.kind == .forEach ? UInt32(truncatingIfNeeded: (element.locals.last?.asInt ?? -1) + 1) : 0
            if nodes?.contains(element.node) != false {
                let name = row << 12, key = UInt64(UInt32(bitPattern: element.node)) << 32 | UInt64(name)
                let place = seen[key, default: 0]
                seen[key] = place + 1
                if isWanted(element) { body(element, name | place & 4095) }
            }
            element.children.forEach { visit($0, row) }
        }
        visit(root, 0)
    }

    private var pagePins: [UInt64: Element] = [:], pinShifts: [UInt64: CGFloat] = [:]
    private(set) var needsSwiftPins = false
    private var pinsChanged = false

    private func observe(_ command: [Value]) -> LoomRustReader? { page?.observe(command) }

    func positionPins(_ plugin: LoomRowPins) {
        guard view.rustDeferredLayout, !isWorking, !needsSwiftPins else { return }
        var shifts: [UInt64: CGFloat] = [:]
        for (id, element) in pagePins {
            if let shift = plugin.shift(for: element) { shifts[id] = shift }
            pinnedLayers[ObjectIdentifier(element)]?.transform = CATransform3DMakeTranslation(0, shifts[id] ?? 0, 0)
        }
        guard shifts != pinShifts else { return }
        if !view.renderer.playingHosts.isEmpty { view.scheduleInlinePlayback() }
        let values = shifts.map { Value.list([.int(Int(bitPattern: UInt($0.key))), .double($0.value)]) }
        let moved = mediaPins.values.contains { shifts[$0] != pinShifts[$0] }; if moved { mediaStale = true }
        if observe([.string("positionPins"), .list(values)]) != nil, !moved || placeMediaSlots() { pinShifts = shifts }
        else { needsSwiftPins = true; view.wakeSwiftLayout() }
    }

    private func collectPins(_ plugin: LoomRowPins) -> Bool {
        guard var reader = observe([.string("pinEntries")]), let count = reader.count() else { return false }
        var entries: [LoomRowPinEntry] = [], next: [UInt64: Element] = [:]
        for _ in 0..<count {
            guard let id = reader.integer(8), let node = reader.integer(4), let ordinal = reader.integer(4), let rect = reader.rect(), let raw = reader.value() else { return false }
            guard let spec = LoomRowPinSpec(raw) else { continue }
            let element = Element.pinned(pagePins[id], node: Int32(truncatingIfNeeded: node), spec: raw, frame: rect)
            next[id] = element; entries.append((element, spec, 0))
            pinnedLayers[ObjectIdentifier(element)] = display.pinnedLayer(node: UInt32(node), ordinal: UInt32(ordinal))
        }
        pagePins = next; plugin.collect(entries); pinsChanged = true
        return true
    }

    private var moveLayers: [UInt64: [CALayer]] = [:]
    private var capturedMoves = false
    private(set) var needsSwiftMoves = false

    fileprivate func captureMoves(_ event: [Value]) {
        guard isLive, view.rustDeferredLayout, view.tracksListMoveRows, view.structuralAnimation > 0, event.count == 5, case let .list(ops) = event[4], let page else { return }
        let keys = ops.compactMap { op -> Value? in
            guard case let .list(fields) = op, fields.count >= 2, fields[0] == .int(4) else { return nil }
            return fields[1]
        }
        guard !keys.isEmpty else { return }
        if shown != 0 { surface = nil; sync(.scroll) }
        guard var reply = observe([.string("captureMoves"), event[1], event[2], .list(keys)]) else {
            needsSwiftMoves = true; view.wakeSwiftLayout(); return
        }
        while let index = reply.count(), let id = reply.integer(8) {
            if moveLayers[id] == nil { moveLayers[id] = display.layers(page: page.id, node: .max, ordinal: UInt32(index)) }
        }
        capturedMoves = true
    }

    private func prepareMoves() -> () -> Void {
        guard capturedMoves, let page else { return {} }
        capturedMoves = false
        defer { moveLayers.removeAll(keepingCapacity: true) }
        guard var reply = observe([.string("presentMoves"), .bool(view.crossfadesListMoves)]) else { needsSwiftMoves = true; return {} }
        let duration = view.structuralAnimation
        guard duration > 0 else { return {} }
        let curve = LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0)
        var ghosts: [(CALayer, CGRect)] = [], motion: [(UInt8, UInt32, CGFloat)] = []
        while let flags = reply.byte(), let id = reply.integer(8), let next = reply.integer(4), let shift = reply.double(), let adjust = reply.double(), let clip = reply.rect() {
            if flags & 1 != 0 {
                for layer in moveLayers[id] ?? [] where layer.superlayer != nil {
                    guard let ghost = LoomLayerCopy(layer, presentation: false, drawsMissingContents: false)?.make() else { continue }
                    ghost.frame = layer.convert(layer.bounds, to: root).offsetBy(dx: -clip.minX, dy: adjust - clip.minY)
                    ghosts.append((ghost, clip))
                }
            }
            if next < UInt32.max { motion.append((flags, UInt32(next), shift)) }
        }
        return {
            var below: CALayer = self.root
            for (ghost, clip) in ghosts {
                let host = CALayer()
                host.frame = clip; host.masksToBounds = true
                host.addSublayer(ghost)
                self.root.superlayer?.insertSublayer(host, above: below)
                below = host
                CATransaction.begin(); CATransaction.setCompletionBlock { host.removeFromSuperlayer() }
                host.opacity = 0; host.add(CABasicAnimation("opacity", from: Float(1), to: Float(0), seconds: duration), forKey: "retire"); CATransaction.commit()
            }
            for (flags, next, shift) in motion {
                let layers = self.display.layers(page: page.id, node: .max, ordinal: next)
                for layer in layers {
                    if flags & 2 != 0 { layer.fadeInListMove(curve: curve) }
                    if flags & 4 != 0 {
                        let position = layer.position
                        self.view.renderer.addResidual(layer, from: CGPoint(x: position.x, y: position.y + shift), to: position, oldSize: layer.bounds.size, newSize: layer.bounds.size, curve: curve)
                    }
                }
                if flags & 8 != 0 { self.view.liftListMoves([], layers: layers) }
            }
        }
    }

    private func showPinned() {
        pinnedLayers = [:]
        guard let pins = view.plugin(LoomRowPins.self) else { return }
        if view.rustDeferredLayout { needsSwiftPins = !collectPins(pins); return }
        if needsSwiftPins { needsSwiftPins = observe([.string("pinEntries")]) == nil }
        forEachName(where: { $0.style.rowPin != .null }) { element, name in
            let layer = display.pinnedLayer(node: UInt32(bitPattern: element.node), ordinal: name)
            pinnedLayers[ObjectIdentifier(element)] = layer
            layer?.transform = pins.transform(for: element) ?? CATransform3DIdentity
        }
    }

    private var spokenSurface: LoomSpokenSurface { .init(bounds: .init(view.visibleRect), shown: shown, slide: slid.map(UInt32.init) ?? .max) }
    func ownsSpoken(_ item: LoomSpokenItem) -> Bool { isLive && item.page == page?.id }
    func spokenRect(_ item: LoomSpokenItem, clipped: Bool) -> CGRect? {
        guard ownsSpoken(item) else { return nil }
        let r = loom_access_bounds(item, spokenSurface, clipped)
        return r.width > 0 && r.height > 0 ? CGRect(x: r.x, y: r.y, width: r.width, height: r.height) : nil
    }
    func spokenBounds(_ item: LoomSpokenItem, clipped: Bool) -> CGRect {
        guard let window = view.window, let r = spokenRect(item, clipped: clipped) else { return .zero }
        return window.convertToScreen(view.convert(r, to: nil))
    }

    private var spokenScroll: LoomAccessibilityElement?
    func scrollArea() -> LoomAccessibilityElement? {
        let root: Element = view.runtime.root
        guard root.isScrollArea, root.style.accessibilityRole.isEmpty, !view.runtime.lazyForEaches.isEmpty else { return nil }
        let area = spokenScroll ?? LoomAccessibilityElement()
        area.scrollArea = true; spokenScroll = area
        return area.adopted(by: view, root, parent: view)
    }

    private var spokenItems: [UInt64: Element] = [:]
    func ownsSpoken(_ item: LoomSpokenItem, target: Element) -> Bool { ownsSpoken(item) && spokenItems[item.identity] === target }
    private func inputTarget(node: Int, index: Int, identity: UInt64, keeping previous: Element?) -> Element? {
        guard var reply = observe([.string("inputTarget"), .int(index), .int(Int(truncatingIfNeeded: identity))]) else { return nil }
        return readTarget(&reply, node: node, keeping: previous)
    }
    private func readTarget(_ reply: inout LoomRustReader, node: Int, keeping previous: Element? = nil, inspecting: Bool = false) -> Element? {
        var style = Style()
        guard view.runtime.document.nodes.indices.contains(node), let locals = reply.values(),
              let leaf = reply.readLeaf(into: &style, keepsRounding: true, inspecting: inspecting) else { return nil }
        let old = previous.flatMap { $0.node == node && $0.kind == leaf.kind ? $0 : nil }
        return Element.hostedTarget(old, node: Int32(node), props: view.runtime.document.nodes[node].props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: leaf.kind)
    }

    func inspect(_ details: Bool, in container: String? = nil, _ visit: (Element, Int, String) -> Bool) {
        if view.runtime.hasPendingChanges { view.updateNow() }
        var skip = 0
        while var r = answer([.string("inspect"), .int(skip), .int(128), .bool(details)] + (container.map { [.string($0)] } ?? []), geometry: true, allowsPending: true),
              let next = r.count() {
            while !r.isAtEnd {
                guard let length = r.count(), var record = r.slice(length), let depth = record.count(), let path = record.text(),
                      let node = record.count(), let direction = record.byte(), let frame = record.rect() else { return }
                let proposal = direction & 4 == 0 ? nil : record.size()
                guard let element = readTarget(&record, node: node, inspecting: true) else { return }
                element.adoptRustFrame(frame, direction: direction, rendered: true, proposal: proposal)
                if let active = view.activeElement, active.node == element.node, !element.style.id.isEmpty, active.style.id == element.style.id {
                    if !visit(active, depth, path) { return }
                } else if !visit(element, depth, path) { return }
            }
            guard next > skip else { return }
            skip = next
        }
    }

    typealias SpokenRow = (Element, Int, LoomAccessibilityInfo, LoomSpokenItem, [(String, Bool)])
    func spokenRows(at point: CGPoint?) -> (rows: [SpokenRow], hit: Int)? {
        flushPendingSync()
        guard isLive, let page, let data = try? loom_access_tree(page.id, view.readsSensitive, spokenSurface, Double(point?.x ?? .nan), Double(point?.y ?? .nan)).bytes() else { return nil }
        var reader = LoomRustReader(data), elements: [UInt64: Element] = [:], lent: [UInt64: Element] = [:], rows: [SpokenRow] = []
        guard let count = reader.count(), let hit = reader.count() else { return nil }
        forEachName(where: { _ in true }) { element, name in
            elements[UInt64(UInt32(bitPattern: element.node)) << 32 | UInt64(name)] = element
        }
        for _ in 0..<count {
            guard let node = reader.integer(4), let ordinal = reader.integer(4),
                  let identity = reader.integer(8), let index = reader.count(), let parent = reader.count(), let role = reader.byte().flatMap(LoomAccessibilityRole.init(rawValue:)),
                  let enabled = reader.byte(), let focused = reader.byte(), let linked = reader.byte(), let help = reader.text(), let label = reader.text(), let type = reader.byte() else { return nil }
            let element: Element
            if let placed = elements[node << 32 | ordinal] { element = placed }
            else {
                guard let item = inputTarget(node: Int(node), index: index, identity: identity, keeping: spokenItems[identity]) else { return nil }
                lent[identity] = item
                element = item
            }
            let value: LoomAccessibilityValue?
            switch type {
            case 0: value = nil
            case 1: value = reader.text().map(LoomAccessibilityValue.text)
            case 2: value = reader.double().map(LoomAccessibilityValue.number)
            case 3, 4: value = .state(type == 4)
            default: return nil
            }
            let info = LoomAccessibilityInfo(role: role, label: label, value: value, help: help.isEmpty ? nil : help, enabled: enabled != 0)
            guard let count = reader.count() else { return nil }; var tabs: [(String, Bool)] = []
            for _ in 0..<count {
                guard let title = reader.text(), let hit = reader.byte() else { return nil }
                tabs.append((title, hit != 0))
            }
            rows.append((element, parent, info, .init(page: page.id, identity: identity, instance: UInt32(index), focused: focused != 0, linked: linked != 0), tabs))
        }
        guard reader.isAtEnd else { return nil }
        spokenItems = lent
        return (rows, hit)
    }

    func showSelection() {
        var found: CALayer?
        if isLive, let page, let element = view.activeTextSelection?.element {
            if let id = textTargets.first(where: { $0.value.element === element })?.key {
                guard text(identity: id) === element, let name = textTargets[id]?.ordinal else { view.clearTextSelection(); return }
                found = display.letters(page: page.id, node: UInt32(bitPattern: element.node), ordinal: name)
            } else {
                forEachName(where: { $0 === element }) { found = display.letters(page: page.id, node: UInt32(bitPattern: $0.node), ordinal: $1) }
            }
        }
        guard let letters = found, let parent = letters.superlayer, let (element, range) = view.activeTextSelection, let box = view.textBox(element), let path = box.selectionPath(range) else {
            selectionMark.removeFromSuperlayer()
            return
        }
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: letters.bounds.size), inset: Insets(), align: element.style.textAlign)
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        let content = letters.sublayers?.first { $0 !== selectionMark }, plane = content == nil ? parent : letters
        selectionMark.position = content == nil ? CGPoint(x: letters.position.x + origin.x, y: letters.position.y + origin.y) : origin
        selectionMark.contentsScale = view.themeScale
        selectionMark.path = path
        selectionMark.fillColor = view.selectionColor(for: element)
        if selectionMark.superlayer !== plane { plane.insertSublayer(selectionMark, below: content ?? letters) }
        let moves = (content == nil ? letters.animationKeys() ?? [] : []).filter { (letters.animation(forKey: $0) as? CAPropertyAnimation)?.isAdditive == true }
        for key in selectionMark.animationKeys() ?? [] where !moves.contains(key) { selectionMark.removeAnimation(forKey: key) }
        for key in moves where selectionMark.animation(forKey: key) == nil { letters.animation(forKey: key).map { selectionMark.add($0, forKey: key) } }
    }

    func scrollShift(_ element: Element) -> CGFloat { isLive && !view.rustDeferredLayout ? places.first { $0.element === element }?.shift ?? 0 : 0 }
    func isScrolling(_ element: Element) -> Bool { places.contains { $0.element === element } }

    func lastLayer(of element: Element) -> CALayer? {
        guard let page, let place = places.first(where: { $0.element === element }) else { return nil }
        return display.lastLayer(page: page.id, scroll: UInt32(place.instance))
    }

    private func detachRoute(_ index: Int) {
        for isForeground in [false, true] { display.root(route: UInt(index), isForeground: isForeground).removeFromSuperlayer() }
        hosted[index].host?.shownBySwift.forEach { $0.opacity = $0.opacityInSwift }
    }

    private func showRoutes() {
        for (index, route) in hosted.enumerated() {
            guard let host = route.host, let layer = host.layer else { continue }
            let shown = host.shownBySwift
            for isForeground in [false, true] {
                let root = display.root(route: UInt(index), isForeground: isForeground)
                if root.superlayer !== layer {
                    if let last = shown.last(where: { $0 !== host.loadedForeground }) { layer.insertSublayer(root, above: last) } else { layer.insertSublayer(root, at: 0) }
                }
                root.position = CGPoint(x: -route.origin.x, y: -route.origin.y)
                root.zPosition = isForeground ? 1 : 0
            }
            shown.forEach { $0.opacity = 0 }
        }
    }

    private func fail(_ stage: String, _ detail: String?) {
        LoomRustFallbacks.note(view.runtime.document.rustSignature, stage: stage, reason: detail ?? "unknown")
        if isLive, view.refuseSwift("page." + stage) { opening = nil; return }
        hasFailed = true; stop(); view.restRows(false)
    }

    func stop() {
        forgetMediaSlots()
        pagePins.removeAll(); pinShifts.removeAll(); pinnedLayers.removeAll(); needsSwiftPins = false; pinsChanged = false
        placeFields(inRust: false)
        pageAudio?.endPageAudio()
        moveLayers.removeAll(); capturedMoves = false; needsSwiftMoves = false
        displaySession = nil; page = nil; isLive = false; view.scrollIndex.live = nil; view.runtime.setRustSync(false)
        root.removeFromSuperlayer(); display.lowerRoot.removeFromSuperlayer(); display.upperRoot.removeFromSuperlayer()
        LoomLayerTransaction.still { hosted.indices.forEach(detachRoute); paintSwift(opacity: 1) }; hosted = []
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        stopFrames?(); stopFrames = nil
        drawn.values.forEach(clear); drawn.removeAll()
        if !view.spriteViews.isEmpty { view.syncSprites() }
        returnHostedLayers()
        (view.runtime.pageSession as? LoomRustSession)?.stopPageRows()
        showSelection()
        view.placeFocusRing()
        scrollBars.leave()
    }

    private func returnHostedLayers() {
        guard view.hostedLayers != nil else { return }
        for element in elements({ $0.kind == .media }).values.joined() {
            guard let own = element.renderObject as? LoomLayer, let hosted = own.hosted?.layer, hosted.superlayer !== own else { continue }
            own.insertSublayer(hosted, at: 0)
        }
    }

    private func clear(_ old: Drawn) {
        #if !LOOM_NO_SWIFT_ENGINE
        if old.piece != nil { return releaseGlass(old) }
        #endif
        if let wave = old.layer as? GlassWaveLayer { return wave.reset() }
        if old.elements.first?.kind == .particles { sprites[ObjectIdentifier(old.layer)] = nil }
        if let image = old.elements.first?.renderObject as? ImageLayer { image.endRequest(); image.postponed = nil; return }
        if let layer = old.layer as? FieldLayer, let e = layer.owner, layer.hosted == nil {
            let key = ObjectIdentifier(e)
            if let ink = e.renderObject as? LoomInkedField, ink !== layer {
                ink.inkPlace = nil
                if ink.superlayer === layer {
                    #if LOOM_NO_SWIFT_ENGINE
                    if let field = ink as? CodeFieldLayer { field.reset(); view.renderer.codeFieldsCount -= 1 }
                    if let field = ink as? TimePickerLayer { field.reset(); view.renderer.timePickersCount -= 1 }
                    ink.removeFromSuperlayer(); ink.owner = nil; e.renderObject = nil
                    #else
                    view.renderer.detachNode(e)
                    #endif
                }
            } else if e.renderObject === layer { e.renderObject = nil }
            fieldLayers[key] = nil; view.controlElements[key] = nil; layer.owner = nil; inputsChanged = true
            return
        }
        guard let layer = old.layer as? LoomLayer else { return }
        if layer.shader != nil { return layer.endShading() }
        if let group = layer.surface?.glassGroup { return view.renderer.recycleGlassGroup(group) }
        if old.elements.isEmpty { view.renderer.applyBackdropSurface(layer, LoomBackdropStyle(Style())) } else { view.renderer.unhost(layer) }
    }

    private func forgetRemoved() {
        for (id, old) in drawn {
            if old.layer.superlayer == nil { clear(old); drawn[id] = nil; continue }
            guard let layer = old.layer as? LoomLayer, let group = layer.surface?.glassGroup else { continue }
            let members = layer.sublayers?.last?.sublayers?.compactMap { $0.rustGlassLayer?.surface?.hostedGlass } ?? []
            view.renderer.reconcileGlassMembers(group, members)
            group.membershipDirty = false
            view.renderer.mountBlendingGlassTier(layer)
            view.renderer.placeGlassGroup(group)
        }
    }

    func surfaceChanged() { if isLive && waiting == nil { sync(.surface) } }
    func flushPendingSync() { if let waiting, waiting.reason != .surface || !view.runtime.hasPendingChanges { show(waiting.reason, swift: waiting.swift) } }

    func sync(_ reason: LoomRustTimes.Reason, swift: Double = 0) {
        guard !isWorking, Thread.isMainThread else { return }
        let attached = view.window != nil
        guard isLive, reason != .open, reason != .theme, attached ? root.superlayer != nil : reason != .scroll else { return show(reason, swift: swift) }
        if attached, waiting == nil { showAfterCommit() }
        waiting = (reason, swift + (waiting?.swift ?? 0))
        if attached, !loomRustControls { root.setNeedsLayout() }
    }

    func showRoutesAgain() {
        guard isLive else { return }
        routesChanged = true
        let kept = Set(view.presentationRoutes.values.compactMap { $0.host.map(ObjectIdentifier.init) })
        let hasLanded = hosted.contains { route in route.host.map { !kept.contains(ObjectIdentifier($0)) } ?? true }
        if hasLanded, !isWorking, Thread.isMainThread, view.window != nil { show(.update, swift: 0) } else { sync(.update) }
    }

    func enterWindow() { if let waiting { self.waiting = nil; sync(waiting.reason, swift: waiting.swift) } }

    private func showAfterCommit() {
        let observer = commitObserver ?? CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity([.beforeWaiting, .exit]).rawValue, true, loomRustControls ? 1_999_950 : 2_000_001) { [weak self] _, _ in self?.flushPendingSync() }
        commitObserver = observer
        if let observer, !observing { observing = true; CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes) }
    }

    #if DEBUG
    private static let logsRows = ProcessInfo.processInfo.environment["TG_RUST_UI_LOG"] != nil
    private var emptyRows = Set<UInt64>()
    #endif
    private func show(_ reason: LoomRustTimes.Reason, swift: Double) {
        guard !isWorking, !view.bounds.isEmpty else { return }
        waiting = nil
        if observing, let commitObserver { observing = false; CFRunLoopRemoveObserver(CFRunLoopGetMain(), commitObserver, .commonModes) }
        isWorking = true
        defer {
            isWorking = false
            if isLive, view.runtime.hasLazyRowResources { (view.runtime.pageSession as? LoomRustSession)?.retirePageRows() }
            if isLive, view.rustDeferredLayout {
                if view.rustNativeBlocker == nil, !placeMediaSlots() { view.rustNativeBlocker = "native.mediaFrame" }
                if let blocker = view.rustNativeBlocker { view.wakeSwiftLayout(reason: blocker) }
            }
            let deferred = isLive && view.rustDeferredLayout
            if deferred, !view.keyframeMirrors.isEmpty, !view.runtime.hasPendingChanges { view.syncKeyframeMirrors(resolve: keyframes(of:)) }
            if deferred, pinTable == nil, !view.rowPinFollowers.isEmpty { view.notePinnedRowsRendered() }
            if deferred, view.runtime.dropTargets { view.syncDropShield() }
            if isLive, hasUpperPlane || deferred && view.dropShield != nil { raisePlane() }
            else if deferred, view.raisedView != nil, !view.runtime.dropTargets { view.syncRaisedView(animation: 0) }
            if isLive { view.refreshParticlePlayback() }
            if deferred, needsSwiftPins { view.wakeSwiftLayout() }
            if pinsChanged { pinsChanged = false; view.plugin(LoomRowPins.self)?.place() }
            if isLive, view.rustDeferredLayout, view.hasTooltips, !view.isLiveResizing { view.syncTooltips() }
            if deferred { view.anchoredPopover?.refreshAnchor(settled: !contentResized) }
            if let page, let physics = view.plugins.first(where: { $0 is LoomPage2D }) as? LoomPage2D, physics.usesPageScene,
               !physics.pagePhysicsEvents.isEmpty, case let .list(notes) = sceneCall("p2d.events", physics.pagePhysicsEvents, false) {
                for note in notes where self.page === page {
                    guard case let .list(args) = note, case let .string(name)? = args.first else { continue }
                    _ = view.handle(name, Array(args.dropFirst()))
                }
            }
            if sceneTick > 0 { let dt = sceneTick; sceneTick = 0; view.handleTick(dt) }
            if !slipped.isEmpty {
                let moved = slipped; slipped = []
                for scroll in moved {
                    if view.rustDeferredLayout || view.natives.isEmpty { view.reportScroll(scroll, now: false) } else { view.applyScroll(scroll) }
                }
            }
            if isLive, view.pendingReveal != nil { view.schedulePendingReveal() }
            if isLive { view.syncReveal() }
            if contentResized { contentResized = false; if isLive, view.rustDeferredLayout, reason != .open { view.onUpdate?(view.metrics) } }
        }
        let opened = page != nil, start = CACurrentMediaTime()
        LoomMacDisplay.performFrame { TextRasterizer.shared.beginSync(); self.present(); self.flyScrolls(); self.placeFills(); self.showSelection(); self.view.placeFocusRing(); if self.isLive { self.scrollBars.show(afterStep: self.hasStepped); self.hasStepped = false }; TextRasterizer.shared.endSync() }
        if !pendingTextRasters.isEmpty { pendingTextRasters.forEach { $0() }; pendingTextRasters.removeAll() }
        let spent = (CACurrentMediaTime() - start) * 1000
        LoomRustTimes.spent += spent
        if isLive, view.rustDeferredLayout, view.runtime.hasBusy { view.syncBusyAnnouncement() }
        if isLive { LoomRustTimes.note(view.runtime.document, opened ? reason : .open, swift: swift, rust: spent) }
        #if DEBUG
        let runtime = view.runtime
        guard Self.logsRows, isLive, runtime.hasLazyRowResources, !isMoving, deadline > frameTime + 1.0 / 30, let page, let host = view.layer else { return }
        var gaps = Set<UInt64>()
        for list in runtime.lazyForEaches where !list.isLazyGrid && runtime.hasLazyRowResources(for: list) {
            guard let (scroll, top) = list.verticalListPlace, let rows = list.lazyRows, !rows.isEmpty, list.rowOffsets.count == rows.count else { continue }
            let area = view.rect(of: scroll), offset = scroll.scrollPosition - scroll.overscroll - top
            let first = list.row(before: offset), node = UInt32(bitPattern: list.node)
            for i in first ..< max(first, list.rowOffsets.prefixEnd { $0 < offset + area.height }) where list.rowHeightList.indices.contains(i) {
                let box = CGRect(x: area.minX, y: area.minY + list.rowOffsets[i] - offset, width: area.width, height: list.rowHeightList[i])
                guard !box.isEmpty, area.contains(box), view.bounds.contains(box) else { continue }
                func paints(_ layer: CALayer) -> Bool {
                    guard !layer.isHidden, layer.opacity > 0.01 else { return false }
                    if layer.contents != nil || (layer.backgroundColor?.alpha ?? 0) > 0 || layer is CAShapeLayer || layer is CAGradientLayer,
                       box.intersects(layer.convert(layer.bounds, to: host)) { return true }
                    return layer.sublayers?.contains(where: paints) == true
                }
                let ordinal = UInt32(truncatingIfNeeded: i + 1) << 12, layers = display.layers(page: page.id, node: node, ordinal: ordinal)
                let visible = layers.filter { sequence(first: $0, next: \.superlayer).allSatisfy { !$0.isHidden && $0.opacity > 0.01 } && isShown($0) }
                guard !visible.contains(where: paints) else { continue }
                let id = UInt64(node) << 32 | UInt64(ordinal)
                gaps.insert(id)
                guard !emptyRows.contains(id) else { continue }
                let kind: String
                switch rows[i].flatMap(runtime.rowKey(of:)) { case .int?: kind = "int"; case .string?: kind = "string"; case nil: kind = "none"; default: kind = "other" }
                let why = rows[i] == nil ? "unrealized" : layers.isEmpty ? "no layers" : visible.isEmpty ? "hidden" : "no paint in bounds"
                LoomRustFallbacks.write("empty-row", runtime.document.rustSignature, "key=\(kind) node=\(node) row=\(i)", why)
            }
        }
        emptyRows = gaps
        #endif
    }

    private func onlyScrolls(_ nextSurface: Surface) -> Bool {
        guard isLive, !routesChanged, !view.runtime.document.hasScrollPaths, nextSurface == surface else { return false }
        let deferred = view.rustDeferredLayout
        var moved: (instance: Int, distance: CGFloat)?
        for place in places where deferred || place.element?.rendered != false || place.element?.isInactiveAlternative != true {
            if loomRustControls {
                let step = loom_slide_step(Double(place.distance(deferred: deferred) ?? .nan), !deferred && place.row != nil && place.rows == nil,
                                           moved != nil, place.element?.kind == .scroll, place.bounce, view.themeScale)
                if step.action == 2 { return false }
                if step.action == 1 { moved = (place.instance, CGFloat(step.distance)) }
                continue
            }
            if !deferred, place.row != nil, place.rows == nil { return false }
            guard let distance = place.distance(deferred: deferred) else { return false }
            guard abs(distance) > 0.01 else { continue }
            guard moved == nil, place.element?.kind == .scroll else { return false }
            moved = (place.instance, place.bounce == 0 ? distance : rounded(distance))
        }
        let distance = moved?.distance ?? 0, instance = moved?.instance ?? slid
        if let instance, distance != shown {
            guard slide(instance, by: distance) else { return false }
            (slid, shown) = (instance, distance)
            placeHostedLayers()
        }
        guard loomRustControls ? loom_slide_due(isMoving, deadline, frameTime) : isMoving || (deadline.isFinite && deadline <= frameTime) else { return true }
        self.surface = nextSurface
        guard step([], []), let page, let scrolls = readMotion(), renumber(scrolls) else { return false }
        switch display.present(page: page.id, scale: view.themeScale) {
        case .fallback: return false
        case .changed:
            hasStepped = true
            if let slid, distance != 0, !slide(slid, by: distance) { return false }
            forgetRemoved(); placeHostedLayers(); view.invalidateRenderedText()
        default: break
        }
        schedule(); return true
    }

    private func renumber(_ scrolls: [LoomRustScroll]) -> Bool {
        guard scrolls.count == places.count, zip(scrolls, places).allSatisfy({ $0.node == $1.element?.node && $0.content == $1.content && $0.size == $1.size }) else { return false }
        let index = slid.flatMap { slid in places.firstIndex { $0.instance == slid } }
        for (at, scroll) in scrolls.enumerated() { places[at].instance = scroll.instance }
        if let index { slid = places[index].instance }
        if view.rustDeferredLayout, view.runtime.hasPagers { places.forEach(adoptPager) }
        return true
    }

    private func rounded(_ distance: CGFloat) -> CGFloat { loomRustControls ? loom_slide_align(distance, view.themeScale) : (distance * view.themeScale).rounded() / view.themeScale }

    private func showBounce() {
        guard let place = places.first(where: { abs($0.bounce) > 0.01 }), slide(place.instance, by: rounded(place.bounce)) else { return }
        (slid, shown) = (place.instance, rounded(place.bounce))
    }

    private func slide(_ instance: Int, by distance: CGFloat) -> Bool { page.map { display.slide(page: $0.id, scroll: UInt32(instance), distance: Double(distance), scale: view.themeScale) } ?? false }
    private func settleSlide() { if shown != 0 { surface = nil; sync(.scroll); flushPendingSync() } }
    private func answer(_ request: [Value], geometry: Bool = false, allowsPending: Bool = false, awake: Bool = false) -> LoomRustReader? {
        guard isLive, !isWorking, Self.isOn, awake || view.rustDeferredLayout, allowsPending || !view.runtime.hasPendingChanges else { return nil }
        flushPendingSync(); if geometry { settleSlide() }
        return isLive && (!geometry || shown == 0) ? observe(request) : nil
    }

    struct MenuTarget { let element: Element, local: CGPoint, segment: Int }
    enum ContextHit { case none, fallback, action, hit(MenuTarget) }

    func contextMenu(at point: CGPoint) -> ContextHit {
        if view.runtime.hasPendingChanges { view.updateNow() }
        let p = view.projectedPoint(fromView: point), text = view.textMenu != nil || !view.rustOnly && view.pointerCensus.contains(.textActions)
        guard var r = answer([.string(view.rustOnly ? "pageMenu" : "contextMenu"), .double(p.x), .double(p.y), .bool(text)], geometry: true), let kind = r.byte() else { return .fallback }
        if kind == 0 || kind == 3 { return kind == 0 ? .none : .action }
        guard kind == 2, r.integer(8) != nil, let node = r.count(), let x = r.double(), let y = r.double(), let frame = r.rect(),
              let segment = r.integer(8), let target = readTarget(&r, node: node), target.style.onMenu != nil else { return .fallback }
        target.adoptSlot(frame, under: nil)
        return .hit(MenuTarget(element: target, local: CGPoint(x: x, y: y), segment: Int(truncatingIfNeeded: segment)))
    }

    private func readSegments(_ query: [Value]) -> (frame: CGRect, slots: [CGRect])? {
        if view.runtime.hasPendingChanges { view.updateNow() }
        guard var r = answer(query, geometry: true), let frame = r.rect(), let count = r.count() else { return nil }
        var slots: [CGRect] = []; slots.reserveCapacity(count)
        for _ in 0..<count { guard let slot = r.rect() else { return nil }; slots.append(slot) }
        return (frame, slots)
    }
    func segmentFrames(id: String) -> [CGRect]? { readSegments([.string("segmentSlots"), .string(id)])?.slots }
    private func address(_ e: Element) -> [Value]? {
        var found: [Value]?
        forEachName(where: { $0 === e }) { found = [.int(Int($0.node)), .int(Int($1))] }
        return found
    }
    weak var tabTarget: Element?
    private var tabIdentity: Value = .null, tabIndex = 0
    func refreshTabTarget() {
        guard let row = tabTarget, row === view.focused, !view.isAttached(row), case let .int(id) = tabIdentity else { return }
        if inputTarget(node: Int(row.node), index: tabIndex, identity: UInt64(truncatingIfNeeded: id), keeping: row) !== row { view.focus(nil) }
    }
    func tabRing() -> (frame: CGRect, radius: CGFloat)? {
        guard var r = observe([.string("tabRing"), tabIdentity]), let index = r.count() else { return nil }
        guard index != UInt32.max else { view.focus(nil); return nil }
        tabIndex = index
        guard let frame = r.rect(), let radius = r.double() else { return nil }
        return (frame, CGFloat(radius))
    }
    func tab(forward: Bool) -> Bool {
        guard view.rustDeferredLayout else { return false }
        let from = view.focused.flatMap { $0 === tabTarget ? tabIdentity : address($0).map(Value.list) }
        guard view.focused == nil || from != nil, var reply = answer([.string("tabStop"), .bool(forward), from ?? .null], geometry: true),
              let next = reply.integer(8) else { return false }
        if next == .max { return true }
        guard let index = reply.count(), let identity = reply.integer(8) else { return false }
        let target: Element
        if !view.runtime.hasDeferredRust, let current = namedElement(next), adoptOpeningFrames() { target = current }
        else {
            guard let row = inputTarget(node: Int(next >> 32), index: index, identity: identity, keeping: nil),
                  row.kind != .textField, !row.kind.isFieldInput else { return false }
            target = row
            while !reply.isAtEnd {
                guard let id = reply.count(), let delta = reply.double(), let scroll = places.first(where: { $0.instance == id })?.element else { return false }
                if scroll.kind == .hscroll { view.scroll(scroll, byX: delta) } else { view.scroll(scroll, by: delta) }
            }
        }
        tabTarget = target; tabIdentity = .int(Int(truncatingIfNeeded: identity))
        view.applyFocus(target, placed: true)
        settleSlide()
        return true
    }
    private func segmentInfo(_ e: Element) -> (frame: CGRect, slots: [CGRect])? { address(e).flatMap { readSegments([.string("segmentSlots")] + $0) } }
    func segmentSlots(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])? {
        segmentInfo(e).map { (view.projectedPoint(fromView: point).x - $0.frame.minX, $0.slots) }
    }
    func segmentCenter(_ e: Element, index: Int) -> (point: CGPoint, local: CGPoint)? {
        guard let info = segmentInfo(e), info.slots.indices.contains(index) else { return nil }
        let slot = info.slots[index], frame = view.viewRect(fromProjection: slot.offsetBy(dx: info.frame.minX, dy: info.frame.minY))
        return (CGPoint(x: frame.midX, y: frame.midY), CGPoint(x: slot.midX, y: slot.midY))
    }
    func naturalSize(maxWidth: CGFloat, maxHeight: CGFloat = .infinity) -> CGSize? {
        var reply = answer([.string("measure"), .double(maxWidth.isFinite ? maxWidth : -1), .double(maxHeight.isFinite ? maxHeight : -1)], geometry: true, allowsPending: changesFromRender)
        return reply?.size()
    }
    func ownsHorizontalSwipe(at point: CGPoint, revealIsOpen: Bool, edgeZone: (CGFloat) -> CGFloat) -> Bool? {
        if revealIsOpen { return true }
        if view.runtime.hasPendingChanges { view.updateNow() }
        let p = view.projectedPoint(fromView: point)
        guard var r = answer([.string("horizontalSwipe"), .double(p.x), .double(p.y)], geometry: true), let kind = r.byte() else { return nil }
        if kind != 2 { return kind == 1 }
        guard let lx = r.double(), let width = r.double() else { return nil }
        let zone = edgeZone(width); return lx <= zone || lx >= width - zone
    }
    func pagerBlocksSwipeBack() -> Bool? {
        if view.runtime.hasPendingChanges { view.updateNow() }
        guard var r = answer([.string("pagerBlocksSwipeBack")], geometry: true), let blocked = r.byte() else { return nil }
        return blocked != 0
    }

    func field(_ kind: NodeKind, at point: CGPoint) -> Element? {
        let p = view.projectedPoint(fromView: point)
        guard var reader = answer([.string("fieldAt"), .int(Int(kind.rawValue)), .double(p.x), .double(p.y)], geometry: true), let identity = reader.integer(8) else { return nil }
        return (drawn[identity << 8 | UInt64(LoomMacResource.control.rawValue)]?.layer as? FieldLayer)?.owner
    }

    func hits(_ kind: String, at point: CGPoint) -> LoomRustReader? {
        let p = view.projectedPoint(fromView: point)
        return answer([.string(kind), .double(p.x), .double(p.y)], geometry: true, allowsPending: true, awake: true)
    }

    private var openingAnchor: Element?
    private func openingFrame(_ id: String) -> CGRect? { openingAnchor?.style.id == id && !id.isEmpty ? openingAnchor?.frame : nil }
    fileprivate func dispatchOpening(_ event: NSEvent, _ target: Element, _ perform: () -> [Int]?) -> [Int]? {
        let previous = openingAnchor
        var result: [Int]?
        LoomOpeningPress.dispatch(event, from: view) { openingAnchor = target; result = perform(); openingAnchor = previous }
        return result
    }

    func pressHit(_ point: CGPoint) -> (AnyHashable, Element)? {
        guard var r = hits("tap", at: point), let hit = readPressHit(&r), !hit.1.style.disabled else { return nil }
        return hit
    }

    fileprivate func readPressHit(_ r: inout LoomRustReader) -> (AnyHashable, Element)? {
        guard let identity = r.integer(8), let node = r.count(), r.double() != nil, r.double() != nil, let frame = r.rect(),
              let element = readTarget(&r, node: node) else { return nil }
        element.adoptSlot(frame, under: nil)
        return (identity, element)
    }

    func displayedPart(_ id: String) -> LoomView.DisplayedPart? {
        guard var r = answer([.string("surface"), .string(id)], geometry: true, allowsPending: true, awake: true),
              let key = r.integer(8), let frame = r.rect(), let visible = r.rect(), let movable = r.byte() else { return nil }
        return (key, view.viewRect(fromProjection: frame), view.viewRect(fromProjection: visible), movable != 0)
    }

    func namedParts(_ id: String) -> [String] {
        guard var r = answer([.string("namedParts"), .string(id)], geometry: true, allowsPending: true, awake: true) else { return [] }
        var ids: [String] = []
        while !r.isAtEnd, let name = r.text() { ids.append(name) }
        return ids
    }

    func pressTarget(at point: CGPoint, includingTaps: Bool) -> (style: ElementStyle, layer: CALayer?)? {
        guard let page, var reply = hits(includingTaps ? "hitPressOrTap" : "hitPress", at: point),
              let name = reply.integer(4), let rows = reply.rows(),
              let item = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: false)?.element else { return nil }
        let layers = display.layers(page: page.id, node: UInt32(bitPattern: item.node), ordinal: UInt32(name))
        return (item.style, layers.count == 1 ? layers.first : nil)
    }

    func hasControl(at point: CGPoint, painted: Bool = false) -> Bool? {
        guard var reader = answer([.string(painted ? "takesClick" : "control"), .double(point.x), .double(point.y)], geometry: true, allowsPending: view.rustOnly) else { return nil }
        return reader.byte().map { $0 != 0 }
    }

    private static func supportsText(_ node: Node) -> Bool {
        guard [.text, .vstack, .hstack, .zstack, .spacer, .rect].contains(node.kind) else { return false }
        return !node.props.contains { [.secretField, .spans, .mask, .clip, .rotation, .scale, .scaleX, .scaleY, .shader, .transform, .keyframes, .roll, .contentTransition].contains($0.key) }
    }

    func cursor(at p: CGPoint, buttons: Bool, hidden: Bool, action: String?, link: Bool, field: Bool, selectable: Bool) -> String? {
        var reader = answer([.string("cursor"), .double(p.x), .double(p.y), .bool(buttons), .bool(hidden), action.map(Value.string) ?? .null, .bool(link), .bool(field), .bool(selectable)], geometry: true, awake: true)
        return reader?.text()
    }
    private var textTargets: [UInt64: (element: Element, ordinal: UInt32)] = [:]
    func textTarget(_ reader: inout LoomRustReader) -> Element? {
        guard let id = reader.integer(8), let node = reader.count(), let ordinal = reader.integer(4),
              let direction = reader.byte(), let frame = reader.rect(),
              let text = readTarget(&reader, node: node, keeping: textTargets[id]?.element) else { return nil }
        text.adoptRustFrame(frame, direction: direction, choice: 0)
        text.rendered = true
        textTargets = textTargets.filter { $0.value.element === view.textSelection.element || $0.value.element === view.textSelection.anchorElement }
        textTargets[id] = (text, UInt32(ordinal))
        return text
    }
    func ownsText(_ element: Element) -> Bool { textTargets.values.contains { $0.element === element } }
    func text(identity: UInt64) -> Element? {
        guard var reader = observe([.string("textTarget"), .int(Int(truncatingIfNeeded: identity))]) else { return nil }
        return textTarget(&reader)
    }
    func text(at point: CGPoint) -> (element: Element, local: CGPoint)? {
        if view.rustOnly {
            guard var reader = answer([.string("textTarget"), .double(point.x), .double(point.y)], geometry: true, allowsPending: true),
                  let x = reader.double(), let y = reader.double(), let text = textTarget(&reader) else { return nil }
            return (text, CGPoint(x: x, y: y))
        }
        guard simpleText, !view.runtime.hasDeferredRust, !view.runtime.hasPendingChanges,
              var reader = answer([.string("text"), .double(point.x), .double(point.y)], geometry: true),
              let node = reader.count(), let x = reader.double(), let y = reader.double() else { return nil }
        func find(_ e: Element) -> Element? { e.node == node && e.kind == .text ? e : e.children.lazy.compactMap(find).first }
        return find(view.runtime.root).map { ($0, CGPoint(x: x, y: y)) }
    }
    func searchScope(_ list: Element) -> LoomTextFindScope? {
        guard !isWorking, var r = observe([.string("findScope"), .int(Int(list.node))]), let count = r.count(), let width = r.double(), let version = r.integer(8), let id = r.integer(8) else { return nil }
        return LoomTextFindScope(count, width, version, id)
    }
    func scrollClipLayers() -> Set<ObjectIdentifier> {
        page.map { Set(display.layers(page: $0.id, node: UInt32.max - 1, ordinal: 0).map(ObjectIdentifier.init)) } ?? []
    }
    func revealText(_ entry: LoomRenderedTextEntry, _ rects: [CGRect]) -> Bool {
        guard let path = entry.searchPath, path.count == 2 else { return false }
        let local = entry.layer == nil || view.layer == nil
        let frames: [Value] = rects.map {
            let f = local ? $0 : entry.layer!.convert($0, to: view.layer!)
            return .list([.double(f.minX), .double(f.minY), .double(f.width), .double(f.height)])
        }
        guard var r = observe([.string("findReveal"), .int(path[0]), .int(path[1]), .double(view.findRevealScale), .list(frames), .bool(local)]) else { return false }
        while !r.isAtEnd {
            guard let at = r.count(), let across = r.byte(), let target = r.double(), let scroll = places.first(where: { $0.instance == at })?.element else { return false }
            if across != 0 { view.scroll(scroll, byX: target) } else { view.scroll(scroll, toOffset: target, animated: false) }
        }
        return true
    }
    func showRow(_ list: Element, _ index: Int) -> Bool {
        guard var r = observe([.string("findRowTarget"), .int(Int(list.node)), .int(index)]), let at = r.count(), let offset = r.double(), let scroll = places.first(where: { $0.instance == at })?.element else { return false }
        view.scroll(scroll, toOffset: offset, animated: false); view.updateNow(); return true
    }
    func searchRow(_ list: Element, _ index: Int, _ limit: Int) -> LoomLazyTextFindRow? {
        guard !isWorking, var r = observe([.string("findRow"), .int(Int(list.node)), .int(index)]), let key = r.value() else { return nil }
        let state = LoomRenderedTextState(); var budget = limit
        let texts = findText(state, &budget, row: r)
        return .init(key: key, texts: texts, paths: state.entries.map(\.searchPath), words: [], glyphs: limit - budget)
    }
    func findText(_ state: LoomRenderedTextState, _ budget: inout Int, row: LoomRustReader? = nil) -> LoomRenderedTextSnapshot {
        var segments: [LoomRenderedTextSegment] = [], omissions: Set<LoomRenderedTextSnapshot.Omission> = []
        func result() -> LoomRenderedTextSnapshot { .init(generation: state.generation, segments: segments, omissions: omissions) }
        guard !view.isHiddenOrHasHiddenAncestor else { return result() }
        if row == nil { flushPendingSync() }
        guard let page, !isWorking, var reader = row ?? observe([.string("findLeaves")]), let missing = reader.byte(), let count = reader.count() else { omissions.insert(.pendingUpdate); return result() }
        if missing != 0 { omissions.insert(.unrealizedContent) }
        let text = view.textSystem, scrollLayers = row == nil ? scrollClipLayers() : []
        for _ in 0..<count {
            guard budget >= 0 else { break }
            guard let node = reader.integer(4), let name = reader.integer(4), let scroll = reader.count() else { omissions.insert(.unsupportedContent); break }
            let layer = row == nil ? display.letters(page: page.id, node: UInt32(node), ordinal: UInt32(name)) : nil
            let rowSize = row == nil ? nil : reader.size()
            guard let length = reader.count(), var bytes = reader.slice(length), let rev = reader.byte() else { omissions.insert(.unsupportedContent); break }
            let clipState = row == nil ? reader.byte() : 2, contentSize = row == nil ? reader.size() : nil, docClip = row == nil ? reader.rect() : nil
            if row == nil, layer == nil {
                if clipState == 0 { continue }
                if clipState != 2 { omissions.insert(.unsupportedContent); continue }
            }
            var style = Style()
            guard let size = row == nil ? (layer?.bounds.size ?? contentSize) : rowSize, let leaf = bytes.readLeaf(into: &style) else { continue }
            let bounds = layer?.bounds ?? CGRect(origin: .zero, size: size), key = text.key(style, font: leaf.font, foreground: leaf.foreground), box = text.cachedBox(key, width: size.width)
            let facts = FindTextFacts(isLaidOut: box != nil, isSecret: key.secret, isEmpty: box?.string.length == 0, isPlain: key.host == nil)
            let (omitted, clip) = facts.omission { layer.map { view.findClip(in: $0, viewport: false, scrolls: scrollLayers) } ?? (row == nil ? docClip : bounds) }
            if let omitted { omissions.insert(omitted) }
            guard let box, let clip else { continue }
            let shift = TextLayer.origin(box, bounds: bounds, inset: Insets(), align: style.textAlign), revealed = rev != 0
            var group = LoomFindGlyphGroup()
            box.forEachFindGlyph(revealed: revealed, color: view.theme.color(leaf.foreground, default: "text"), budget: &budget) { if let g = $0.moved(by: shift, visibleIn: clip) { group.append(g) } }
            let owner = places.first { $0.instance == scroll }?.element ?? view.runtime.root
            segments += state.registry.add(group, of: box.string) { LoomRenderedTextEntry(element: owner, layer: layer, box: box, sourceRange: $0, glyphs: $1, flatGeneration: nil, revealed: revealed, rust: true, searchPath: [Int(node), Int(name)]) }
        }
        if budget < 0 { omissions.insert(.limitExceeded) }
        return result()
    }
    func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool? {
        guard isLive, view.rustDeferredLayout, !isWorking, let session = view.runtime.pageSession as? LoomRustSession else { return nil }
        flushPendingSync(); settleSlide()
        let taken = session.drop(contents, phase: phase, at: point)
        view.updateIfPending()
        return taken
    }

    private(set) var monitorsPinches = false
    private var visiblePointer: ((CGPoint?) -> CGPoint?)?
    func gesture(_ kind: LoomPageGesture, at p: CGPoint, time: Double?, extra: [Value]) -> Bool? {
        pointer(kind.rawValue, at: p, window: view.convert(p, to: nil), flags: 0, extra: extra, time: time)?.handled
    }

    func pointer(_ kind: Int, at p: CGPoint, window: CGPoint, flags: UInt, extra: [Value], age: Double = 0, down: NSEvent? = nil, time: Double? = nil) -> (focus: Bool, cursor: String, handled: Bool, selectable: Bool)? {
        guard isLive, view.rustDeferredLayout || view.rustPress, !isWorking, let session = view.runtime.pageSession as? LoomRustSession else { return nil }
        flushPendingSync(); settleSlide()
        let location = visiblePointer.flatMap { probe in kind == 1 || kind == 12 ? probe(kind == 1 ? window : nil) : p }
        if visiblePointer != nil, location == nil { return pointer(7, at: p, window: window, flags: flags, extra: []) }
        let point = view.projectedPoint(fromView: location ?? p)
        guard let result = session.pointer(kind == 7 ? [.int(kind)] : [.int(kind), .double(point.x), .double(point.y)] + extra, window: window, flags: flags, time: time ?? frameTime, threshold: view.dragThreshold, age: age, down: down, external: view.externalGlassPress != nil) else { return nil }
        if result.changed { surface = nil; view.updateIfPending(); sync(.update) }
        if kind == 0 { visiblePointer = result.flags & 16 == 0 ? nil : { [weak view, weak window = view.window] in view?.windowPointerHit(nil, in: window, at: $0)?.local } }
        if kind == 0, !view.reducesControlMotion { var answer = result.glass; view.glassPull = glassPull(&answer, at: p) }
        if result.hold >= 0 { view.schedulePageHold(result.hold, at: p, window: window, flags: flags) }
        if kind == 0 || kind == LoomPageGesture.dragBegin.rawValue || monitorsPinches && (kind == 1 || kind == 7 || kind == LoomPageGesture.pinch.rawValue || kind == LoomPageGesture.dragEnd.rawValue) {
            monitorsPinches = result.flags & 2 != 0
            if monitorsPinches || view.gestures.pinchMonitor != nil { view.updatePinchRouting() }
        }
        return (result.flags & 1 != 0, result.cursor, result.flags & 4 != 0, result.flags & 8 != 0)
    }

    private func glassPull(_ reply: inout LoomRustReader, at start: CGPoint) -> LoomGlassPull? {
        guard let kind = reply.byte(), let node = reply.integer(4), let name = reply.integer(4), let rect = reply.rect(), let page else { return nil }
        let frame = view.viewRect(fromProjection: rect)
        if kind == 1 {
            flushPendingSync()
            let layers = display.layers(page: page.id, node: UInt32(node), ordinal: UInt32(name))
            return LoomGlassPull(at: start, size: { frame.size }) { [weak view] press, motion in
                view?.pressRustGlass(layers, frame: frame, press: press.map { CATransform3D($0) }, spring: motion.spring) == true
            }
        }
        guard kind == 2, let external = view.externalGlassPress, let rows = reply.rows(),
              let target = Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: false) else { return nil }
        target.element.adoptSlot(frame, under: target.ancestors.first)
        return LoomGlassPull(on: target.element, at: start) { _, press, motion in
            withExtendedLifetime(target.ancestors) { external(target.element, press.map { CATransform3D($0) }, motion) }
        }
    }

    var hearsHover: Bool { isLive && view.runtime.pageSession is LoomRustSession }

    private func liveSlide() -> (scroll: Value, distance: Double) {
        let deferred = view.rustDeferredLayout
        for place in places where place.element?.kind == .scroll {
            if let distance = place.distance(deferred: deferred), abs(distance) > 0.01 { return (.int(place.instance), Double(distance)) }
        }
        return (.null, 0)
    }

    func hover(at p: CGPoint?, window: CGPoint, scrolled: Bool) {
        guard !isWorking, let session = view.runtime.pageSession as? LoomRustSession else { return }
        flushPendingSync()
        var place: [Value] = [.null]
        if let p {
            let point = view.projectedPoint(fromView: p), slide = liveSlide()
            place = [.double(point.x), .double(point.y), slide.scroll, .double(slide.distance)]
        }
        if scrolled, !view.runtime.hasPendingChanges {
            var reader = observe([.string("hoverMoves")] + place)
            if reader?.byte() == 0 { return }
        }
        hover(place, window: window, in: session)
    }

    func leaveLook(window: CGPoint) {
        guard !isWorking, let session = view.runtime.pageSession as? LoomRustSession else { return }
        flushPendingSync()
        hover([], window: window, in: session)
    }

    private func hover(_ place: [Value], window: CGPoint, in session: LoomRustSession) {
        guard let result = session.pointer([.int(2)] + place, window: window, flags: 0, time: frameTime), result.changed else { return }
        surface = nil; view.updateIfPending(); sync(.update)
    }

    func tooltipRegions(in clip: CGRect) -> [LoomTooltipRegion]? {
        guard var reader = answer([.string("tooltips"), .double(clip.minX), .double(clip.minY), .double(clip.width), .double(clip.height), slid.map(Value.int) ?? .null, .double(shown)]),
              let count = reader.count() else { return nil }
        var regions: [LoomTooltipRegion] = []
        for _ in 0..<count {
            guard let rect = reader.rect(), let text = reader.text() else { return nil }
            regions.append(LoomTooltipRegion(rect: rect, text: text))
        }
        return regions
    }

    func excludesElement(_ id: String, built: Bool = false) -> Bool {
        var reader = built && !view.runtime.hasPendingChanges ? answer([.string("built"), .string(id)]) : answer([.string("contains"), .string(id), .bool(view.runtime.hasPendingChanges)], allowsPending: true)
        return reader?.byte() == 0
    }

    func menuFrame(_ row: Int) -> CGRect? {
        guard let page else { return nil }
        let r = loom_menu_frame(page.id, row)
        return r.width == 0 ? nil : view.viewRect(fromProjection: CGRect(x: r.x, y: r.y, width: r.width, height: r.height))
    }
    func menuRows(_ entries: [LoomMenuEntry], at point: CGPoint, highlight: Bool) -> (Int?, Int?) {
        guard let page else { return (nil, nil) }
        let p = view.projectedPoint(fromView: point), hit = loom_menu_rows(page.id, entries.map(\.menuFlags), entries.count, p.x, p.y, highlight)
        return (hit.hovered < 0 ? nil : hit.hovered, hit.highlighted < 0 ? nil : hit.highlighted)
    }
    func popoverAnchor(_ id: String) -> CGRect? {
        if surface?.size != view.bounds.size { flushPendingSync() }
        guard let page else { return nil }
        let slide = liveSlide()
        if slide.distance != 0 {
            var reader = observe([.string("popoverAnchor"), .string(id), slide.scroll, .double(slide.distance)])
            guard let anchor = reader?.rect() else { return nil }
            let clipped = view.viewRect(fromProjection: anchor).intersection(view.visibleRect)
            return clipped.isEmpty ? nil : clipped
        }
        let r = loom_popover_anchor(page.id, Array(id.utf8), id.utf8.count, .init(view.projectedRect(fromView: view.visibleRect)))
        return r.width == 0 ? nil : view.viewRect(fromProjection: CGRect(x: r.x, y: r.y, width: r.width, height: r.height))
    }

    private var changesFromRender: Bool { (view.runtime.pageSession as? LoomRustSession)?.changesFromRender == true && !view.runtime.hasPendingTreeChanges }
    func adoptOpeningFrames() -> Bool {
        guard var reader = answer([.string("openingFrames")], geometry: true, allowsPending: changesFromRender) else { return false }
        return Self.adoptFrame(view.runtime.root, &reader) && reader.isAtEnd
    }

    func adoptRowFrames(_ row: Element) -> Bool {
        let place = row.frame
        guard !row.style.id.isEmpty, var reader = answer([.string("rowFrames"), .string(row.style.id)], geometry: true, allowsPending: true, awake: true) else { return false }
        defer { row.adoptSlot(place, under: row.parent) }
        return adoptRowFrame([row], &reader)
    }

    private func adoptRowFrame(_ elements: [Element], _ reader: inout LoomRustReader) -> Bool {
        var next = elements[...]
        while !reader.isAtEnd {
            guard let size = reader.count(), var own = reader.slice(size), let node = own.count(), let kind = own.byte(),
                  let direction = own.byte(), let choice = own.count(), let frame = own.rect() else { return false }
            guard let at = next.firstIndex(where: { Int($0.node) == node && $0.kind.rawValue == kind }) else { continue }
            let element = next[at]
            next = next[(at + 1)...]
            element.adoptRustFrame(frame, direction: direction, choice: choice)
            element.rendered = true
            if element.hasExtendedStyle { LoomView.notePose(element, LoomView.localPose(element) != nil) }
            guard adoptRowFrame(element.children, &own) else { return false }
        }
        return true
    }

    private func readFrame(_ request: [Value], allowsPending: Bool = true, awake: Bool = false) -> CGRect? {
        var reader = answer(request, geometry: true, allowsPending: allowsPending, awake: awake)
        return reader?.rect()
    }

    func rowFrame(of id: String) -> CGRect? { readFrame([.string("frame"), .string(id)], awake: true) }
    func frame(of id: String) -> CGRect? { id.isEmpty ? nil : openingFrame(id) ?? readFrame([.string("frame"), .string(id)], allowsPending: changesFromRender) }
    func rect(of id: String, skipHidden: Bool, awake: Bool = false) -> CGRect? { id.isEmpty ? nil : openingFrame(id) ?? readFrame([.string("rect"), .string(id), .bool(skipHidden)], awake: awake) }

    static func adoptFrame(_ element: Element, _ reader: inout LoomRustReader) -> Bool {
        guard reader.count() == Int(element.node), reader.byte() == element.kind.rawValue,
              let direction = reader.byte(), let choice = reader.count(), let frame = reader.rect() else { return false }
        element.adoptRustFrame(frame, direction: direction, choice: choice)
        if element.hasExtendedStyle { LoomView.notePose(element, LoomView.localPose(element) != nil) }
        return element.children.allSatisfy { adoptFrame($0, &reader) }
    }

    func style(of id: String) -> ElementStyle? {
        guard !id.isEmpty, var reader = answer([.string("style"), .string(id)], allowsPending: true), let rows = reader.rows() else { return nil }
        return Element.detached(rows, vectors: view.runtime.document.vectors, contentOnly: false)?.element.style
    }

    func keyframes(of id: String) -> LoomKeyframes? {
        guard !id.isEmpty, var reader = answer([.string("keyframes"), .string(id)]), let value = reader.value() else { return nil }
        return LoomKeyframes.parse(value)
    }

    private var pinTable: (scroll: Int, rows: LoomPinRows)?
    func heldPosition(_ scroll: Element) -> LoomView.LoomScrollPosition? {
        flushPendingSync()
        guard let p = places.first(where: { $0.element === scroll }), var r = observe([.string("heldRow"), .int(p.instance), .double(slid == p.instance ? shown : 0)]), let offset = r.double(), let key = r.value() else { return nil }
        return .init(key: key, offset: offset)
    }
    func holdPosition(_ position: LoomView.LoomScrollPosition?, _ scroll: Element?, _ update: Bool, _ once: Bool) {
        let instance = scroll.flatMap { e in places.first { $0.element === e }?.instance }; guard scroll == nil || instance != nil else { return }
        guard let position, let instance else { _ = observe([.string("releaseRow"), .int(instance ?? -1)]); return }
        guard observe([.string("holdRow"), .int(instance), position.key, .double(position.offset), .bool(once)]) != nil else { return }
        scrollingToRow = true
        if update { sync(.scroll); flushPendingSync() }
    }
    func renderedRows() -> [LoomRenderedRow] {
        guard var reader = answer([.string("renderedRows")], geometry: true, allowsPending: true, awake: true) else { return [] }
        var rows: [LoomRenderedRow] = []
        while let node = reader.count(), let index = reader.count(), let key = reader.value(), let rect = reader.rect() {
            rows.append(LoomRenderedRow(node: Int32(truncatingIfNeeded: node), index: index, key: key, rect: view.viewRect(fromProjection: rect)))
        }
        return rows
    }

    func pinRows(_ scroll: Element) -> LoomPinRows? {
        flushPendingSync()
        guard view.rustDeferredLayout, let place = places.first(where: { $0.element === scroll }) else { return nil }
        if let pinTable, pinTable.scroll == place.instance { return pinTable.rows }
        guard var reader = answer([.string("pinRows"), .int(place.instance)]), let origin = reader.double(), let count = reader.count() else { return nil }
        var offsets: [CGFloat] = [], heights: [CGFloat] = [], indices: [Value: Int] = [:]
        for _ in 0..<count {
            guard let offset = reader.double(), let height = reader.double() else { return nil }
            offsets.append(offset); heights.append(height)
        }
        for index in 0..<count { guard let key = reader.value() else { return nil }; if indices[key] == nil { indices[key] = index } }
        let rows = LoomPinRows(offsets: offsets, heights: heights, origin: origin, indices: indices)
        pinTable = (place.instance, rows)
        return rows
    }

    func visibleRows(in scroll: Element) -> (node: Int32, range: Range<Int>)? {
        flushPendingSync()
        guard let place = places.first(where: { $0.element === scroll }),
              var reader = answer([.string("rows"), .int(place.instance), .double(slid == place.instance ? shown : 0)]),
              let node = reader.count().flatMap(Int32.init(exactly:)), let start = reader.count(), let end = reader.count(), start <= end else { return nil }
        return (node, start ..< end)
    }

    func firstVisibleRow() -> (node: Int32, index: Int, place: CGFloat)? { flushPendingSync(); return places.first?.row.map { ($0.node, $0.index, $0.place - (slid == places.first?.instance ? shown : 0)) } }

    private func settleScrolls(_ elements: inout [Int32: [Element]]?) -> Bool {
        if loomRustControls {
            guard let moves = distances(&elements), moves.isEmpty || step([], moves) else { return false }
            return distances(&elements, adoptOffset: true) != nil
        }
        for _ in 0 ..< 10 {
            guard let scrolls = distances(&elements) else { return false }
            if scrolls.isEmpty { return true }; guard step([], scrolls) else { return false }
        }
        return true
    }

    private func present() {
        let runtime = view.runtime, theme = view.appliedTheme, deferred = view.rustDeferredLayout, current = theme.currentWallpaper, events = runtime.takeRustEvents()
        let next = Opening(document: ObjectIdentifier(runtime), theme: theme.identity, isDark: theme.isDark, locale: runtime.environment?.localized("Language.Name") ?? "", wallpaper: current.mode, wallpaperPhase: current.phase)
        reason = nil; remeasureMedia()
        var elements: [Int32: [Element]]?
        if next != opening {
            let sameDocument = opening?.document == next.document; opening = next
            guard open() else { return fail("open", reason) }
            pinShifts.removeAll()
            if !sameDocument { places = []; pagePins.removeAll(); pageStrips.removeAll() }
            if deferred, !sameDocument { guard distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
            else { guard settleScrolls(&elements), loomRustControls || !deferred || distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) } }
        } else {
            guard page != nil else { return }
            let nextSurface = currentSurface()
            if !scrollingToRow, events.isEmpty, (runtime.pageSession as? LoomRustSession)?.dirty != true, onlyScrolls(nextSurface) {
                placeLooseFields()
                return
            }
            (slid, shown) = (nil, 0)
            self.surface = nextSurface
            if loomRustControls || deferred || scrollingToRow {
                let moves = places.compactMap { $0.request(deferred: deferred || scrollingToRow) }
                guard let current = places.count > 1 && !moves.isEmpty ? distances(&elements) : moves, step(events, current) else { return fail("step", reason) }
                guard let absorbed = distances(&elements, adoptOffset: true),
                      absorbed.isEmpty || step([], absorbed) && distances(&elements, adoptOffset: true) != nil else { return fail("scroll", reason) }
            } else {
                guard let moved = events.isEmpty ? distances(&elements) : places.filter(\.isSameList).compactMap({ $0.request(deferred: false) }), step(events, moved) else { return fail("step", reason) }
                guard settleScrolls(&elements) else { return fail("scroll", reason) }
            }
        }
        pinTable = nil
        guard let page else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
        attach()
        root.frame = view.content.frame; display.lowerRoot.frame = view.content.frame; display.upperRoot.frame = view.content.frame
        sendRoutes(page.id)
        let moveRows = prepareMoves()
        switch display.present(page: page.id, scale: view.themeScale) {
        case .fallback: return fail("draw", display.fallbackReason)
        case .changed: hasStepped = true; forgetRemoved(); view.invalidateRenderedText()
        default: break
        }
        moveRows()
        flashArrival(); showBounce(); view.plugin(LoomTabGroupPlugin.self)?.show(in: self); showRoutes(); showPinned(); placeFields(inRust: true); placeHostedLayers()
        paintSwift(opacity: 0); paintBackground(shown: true)
        if !isLive { LoomRustFallbacks.noteLive(runtime.document.rustSignature) }
        if runtime.pageSession != nil || view.rustOnly { view.readNativeState(page) }
        if loomRustControls, view.scrollIndex.live == nil { view.scrollIndex.live = { [weak self] in self?.indexedScroll($0) } }
        (isLive, hasFailed) = (true, false); view.restRows(true); schedule(); compareLater()
        if loomRustControls, runtime.document.hasScrollPaths, !drawn.isEmpty { view.plugin(LoomScrollPaths.self)?.didRender(view) }
    }

    private func paintSwift(opacity: Float) {
        ([view.content, view.belowView?.content, view.raisedView?.content] + view.scrollRaisedViews.values.map(\.content)).forEach { $0?.opacity = opacity }
    }

    func paintBackground(shown: Bool = false) { if shown || isLive { display.backgroundColor = view.content.backgroundColor } }

    private func compareLater() {
        guard !view.rustOnly, LoomRustCompare.folder != nil, !isTicking || comparison == nil else { return }
        comparison?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.comparison = nil; self?.compare() }
        comparison = work; DispatchQueue.main.asyncAfter(deadline: .now() + 0.8, execute: work)
    }

    private func compare() {
        guard isLive, view.window != nil else { return }
        let name = view.runtime.document.rustSignature, shared = adopted?.isHidden == false ? adopted : nil
        shared?.isHidden = true; placeFields(inRust: false); view.restRows(false)
        defer { shared?.isHidden = false; view.restRows(true) }
        var swift = [view.belowView?.content, view.content, view.raisedView?.content].compactMap { $0 }.map { LoomRustCompare.Piece(layer: $0) }
        var rust = [display.lowerRoot, root, display.upperRoot].map { LoomRustCompare.Piece(layer: $0) }
        for (index, route) in hosted.enumerated() {
            for layer in route.host?.shownBySwift ?? [] {
                swift.append(LoomRustCompare.Piece(layer: layer, origin: CGPoint(x: route.origin.x + layer.frame.minX, y: route.origin.y + layer.frame.minY), opacity: layer.opacityInSwift))
            }
            for isForeground in [false, true] { rust.append(LoomRustCompare.Piece(layer: display.root(route: UInt(index), isForeground: isForeground))) }
        }
        if let difference = LoomRustCompare.difference(swift, rust, scale: view.themeScale, page: name, between: { self.placeFields(inRust: true) }) { LoomRustFallbacks.noteCompared(name, difference) }
    }

    func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value {
        guard let page else { return .null }
        let packet = LoomRustPacket(.list([.string(name), .list(args), .bool(action)]), compact: true)
        guard let bytes = LoomRustHandle.bytes(LoomRustSceneCall(page.id, packet.bytes, packet.bytes.count)) else { return .null }
        var reader = LoomRustReader(bytes)
        if name.hasPrefix("audio."), let audio = pageAudio { audio.receiveEffects(&reader); return .bool(true) }
        if action { resources += 1; if !isTicking { sync(.update) } }
        return reader.value() ?? .null
    }

    func scenePointer(_ phase: UInt32, _ point: CGPoint) -> [Value]? {
        guard let page, let bytes = LoomRustHandle.bytes(LoomRustScenePointer(page.id, phase, point.x, point.y)) else { return nil }
        var reader = LoomRustReader(bytes)
        guard let name = reader.text() else { return nil }
        if phase >= 4 {
            guard let args = reader.values() else { return nil }
            if !name.isEmpty { _ = view.handle(name, args) }
            resources += 1
            sync(.update)
            return args
        }
        guard let x = reader.double(), let y = reader.double(), let z = reader.double() else { return nil }
        return [.string(name), .double(x), .double(y), .double(z)]
    }

    private var fixedScene = false
    var sceneTime: Double { page.map { LoomRustSceneClock($0.id, false) } ?? 0 }
    private var sceneTick = 0.0
    private var pageAudio: LoomPageAudio? { view.plugins.first(where: { $0 is LoomPageAudio }) as? LoomPageAudio }
    private var pendingImages: Set<String> = []
    static func refreshSceneImages(_ names: Set<String>) {
        for page in LoomRustSession.pages where !page.pendingImages.isDisjoint(with: names) {
            page.pendingImages.subtract(names)
            page.display.sceneChanged?()
        }
    }

    private func schedule() {
        if view.runtime.document.uses(.scene3d, .physics), let page {
            let active = view.plugins.contains(where: { ($0 as? LoomPage3D)?.usesPageScene == true || ($0 as? LoomPage2D)?.usesPageScene == true })
            if active, view.runtime.hasHandler("tick") { sceneTick = LoomRustSceneClock(page.id, true) }
            fixedScene = active && view.runtime.hasHandler("fixedTick")
            if fixedScene { _ = LoomRustSceneFixed(page.id, 0) }
            _ = readMotion()
        }
        if let page, let audio = pageAudio, audio.usesPageScene,
           let bytes = LoomRustHandle.bytes(LoomRustAudio(page.id, 2)), !bytes.isEmpty,
           let packet = bytes.first == 255 ? LoomRustHandle.bytes(LoomRustAudio(page.id, audio.pageAudioAllowed ? 1 : 0)) : bytes, !packet.isEmpty {
            var reader = LoomRustReader(packet)
            audio.receiveAudio(&reader)
        }
        if isMoving || deadline.isFinite, stopFrames == nil { stopFrames = view.loomFrames(maxFps: 60) { [weak self] _ in self?.tick() } }
        else if !(isMoving || deadline.isFinite), let stop = stopFrames { stopFrames = nil; stop() }
    }

    private func tick() {
        let now = frameTime
        guard isMoving || deadline <= now else { return }
        isTicking = true; defer { isTicking = false }
        if fixedScene, let page {
            while self.page === page {
                let dt = LoomRustSceneFixed(page.id, now)
                guard dt > 0 else { break }
                _ = view.handle("fixedTick", [.double(dt)])
            }
        }
        sync(.motion)
    }
}

private struct Hosted { weak var host: LoomPresentationHost?; let origin: CGPoint }
extension LoomPresentationHost { fileprivate var shownBySwift: [CALayer] { (layer?.sublayers ?? []).filter { $0 === loadedForeground || ($0 as? LoomLayer)?.owner != nil } } }
extension CALayer { fileprivate var opacityInSwift: Float { Float((self as? LoomLayer)?.owner?.style.opacity ?? 1) } }
extension NodeKind {
    static let pageEditors: Set<NodeKind> = [.textField, .searchField, .tokenField, .codeField, .timePicker]
    var isInkedField: Bool { Self.pageEditors.contains(self) }
    var hasPressLayer: Bool { [.toggle, .slider, .stepSlider, .segments, .chart, .chartPreview, .chartLegend, .pieChart, .colorPicker].contains(self) }
}

enum LoomRustTimes {
    enum Reason: String { case open, update, theme, scroll, motion, surface }
    static var spent = 0.0
    private static let path = ProcessInfo.processInfo.environment["TG_RUST_UI_TIMES"], writer = DispatchQueue(label: "loom.rust.times", qos: .utility)
    private static var lines: [(Document, Reason, Double, Double)] = []
    static func note(_ document: Document, _ reason: Reason, swift: Double, rust: Double) {
        guard let path else { return }
        lines.append((document, reason, swift, rust)); guard lines.count == 1 else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            let noted = lines; lines = []
            writer.async {
                guard let file = FileHandle(forWritingAtPath: path) else { return }
                file.seekToEndOfFile(); file.write(Data(noted.map { "\($0.0.rustSignature)\t\($0.1.rawValue)\t\($0.2)\t\($0.3)\n" }.joined().utf8)); file.closeFile()
            }
        }
    }
}

enum LoomRustFallbacks {
    private static var hasNames = false, live = Set<String>(), refused: [String: Int] = [:]
    private static func writeNames(beside path: String) {
        guard !hasNames, let resources = Bundle.main.resourceURL else { return }; hasNames = true
        DispatchQueue.global(qos: .utility).async {
            let files = FileManager.default; var lines = ""
            for bundle in (try? files.contentsOfDirectory(at: resources, includingPropertiesForKeys: nil)) ?? [] where bundle.pathExtension == "bundle" {
                for file in (try? files.contentsOfDirectory(at: bundle.appendingPathComponent("Contents/Resources/Loom"), includingPropertiesForKeys: nil)) ?? [] where file.pathExtension == "loomb" {
                    if let data = try? Data(contentsOf: file), let document = try? Document(data: data) { lines += document.rustSignature + "\t" + file.deletingPathExtension().lastPathComponent + "\n" }
                }
            }
            try? Data(lines.utf8).write(to: URL(fileURLWithPath: path + ".names"))
        }
    }
    #if DEBUG
    static func noteWake(_ document: Document, _ caller: StaticString) {
        if LoomSwiftTrial.enabled { write("wake", document.pageID, String(describing: caller), "layout.deferred") }
        else if getenv("TG_RUST_UI_LOG") != nil { write("wake", document.rustSignature, String(describing: caller), "") }
    }
    #endif
    static func noteLive(_ name: String) {
        let log = getenv("TG_RUST_UI_LOG").map { String(cString: $0) + "\t" } ?? ""
        if live.insert(log + name).inserted { write("live", name, "", "") }
    }
    static func note(_ name: String, stage: String, reason: String) { let key = [name, stage, reason].joined(separator: "\t"); refused[key, default: 0] += 1; if refused[key] == 1 { write("fallback", name, stage, reason) } }
    static func noteCompared(_ name: String, _ difference: String) { write(difference.isEmpty ? "same" : "differs", name, "pixels", difference) }
    fileprivate static func write(_ state: String, _ name: String, _ stage: String, _ reason: String) {
        if let path = LoomSwiftTrial.write(state, name, stage, reason) { writeNames(beside: path) }
    }
}

private extension LoomPipeline {
    func pageShader(_ reader: inout LoomRustReader, size: CGSize, reusing old: LoomLayer?) -> LoomLayer? {
        guard reader.byte() != nil, let spec = reader.value() else { return nil }
        let args = (0 ..< 32).compactMap { _ in reader.double().map(Float.init) }
        guard args.count == 32, reader.isAtEnd else { return nil }
        let layer = old ?? LoomLayer()
        layer.bounds.size = size; layer.contentsScale = renderer.scale
        renderer.bindShader(layer, .rect, spec, packed: args)
        layer.shader?.inputs?.refresh(); layer.shader?.refresh()
        return layer
    }
}

#if LOOM_NO_SWIFT_ENGINE
final class LoomRustLayerPage {
    private unowned let host: LoomLayerHost
    private let root = LoomPlaneLayer.make(), display: LoomMacDisplay
    private var session: LoomRustSession?, parts: [UInt64: (LoomLayer, Element?)] = [:]
    private var bytes = [UInt8](repeating: 0, count: 4096)

    init(_ host: LoomLayerHost) {
        self.host = host
        display = LoomMacDisplay(root: root, enabled: true)
        display.resourceContent = { [weak self] in self?.resource($0, $1, $2, $3, $4) }
        display.detachInline = { ($0 as? LoomInlineEmoji)?.removeAll() }
        display.bindDeferredPaint = { TextRasterizer.shared.bindDeferred($0, to: $1) }
        display.shaderSource = { ($0 as? LoomLayer ?? $0.sublayers?.first as? LoomLayer)?.shader?.source }
        host.content.addSublayer(display.lowerRoot); host.content.addSublayer(root)
    }

    func reset() { session = nil }

    func present(_ size: CGSize, layout: Bool) -> Bool {
        let runtime = host.runtime, text = host.textSystem, scale = text.scale
        func fail(_ detail: String) -> Bool { runtime.document.refused("draw.layer", "present", detail); reset(); return false }
        let flags = 16 | (text.theme.isDark ? 1 : 0) | (host.layoutEngine.rightToLeft ? 2 : 0)
        let values: [Value] = [.double(size.width), .double(size.height), .double(Date().timeIntervalSince1970), .int(1), .double(scale), .int(flags), .null, .int(0)]
        if let page = session?.handle {
            guard page.advance(values, runtime.takeRustEvents()) else { return fail("advance") }
        } else {
            runtime.setRustSync(true)
            session = LoomRustSession(runtime, text: text, settings: .list(values), colors: LoomRustSession.colors(text.theme, layer: true))
        }
        guard let page = session?.handle else { return fail("open") }
        if layout {
            guard var frames = page.observe([.string("openingFrames")]), LoomRustPage.adoptFrame(runtime.root, &frames), frames.isAtEnd else { return fail("openingFrames") }
        }
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        let upper = host.pipeline.renderer.raisedHost?() ?? host.content
        if display.upperRoot.superlayer !== upper { upper.addSublayer(display.upperRoot) }
        for plane in [host.content, display.lowerRoot, root, display.upperRoot] { plane.frame = CGRect(origin: .zero, size: size); plane.contentsScale = scale }
        if display.present(page: page.id, scale: scale) == .fallback { return fail(display.fallbackReason ?? "display") }
        for (id, part) in parts where part.0.superlayer == nil {
            if part.1 == nil { part.0.endShading() } else { host.pipeline.renderer.unhost(part.0) }
            parts[id] = nil
        }
        if layout {
            LoomRustPage.forEachName(runtime.root, where: { !$0.style.id.isEmpty || $0.style.animation > 0 }) { element, ordinal in
                let layers = display.layers(page: page.id, node: UInt32(bitPattern: element.node), ordinal: ordinal)
                guard let plane = layers.first else { element.renderObject = nil; return }
                let mounts = element.kind == .media || element.kind == .particles
                element.renderObject = mounts ? sequence(first: plane, next: { $0.sublayers?.first }).first { $0 is LoomLayer } ?? plane : plane
                guard element.style.animation > 0, layers.count == 1, let parent = plane.superlayer, CATransform3DIsIdentity(plane.transform) else { return }
                let target = parent.convert(element.layoutFrameInRoot, from: root)
                guard target != plane.frame else { return }
                let curve = element.style.animationCurve ?? LoomCurve(kind: .timing("default"), duration: min(element.style.animation, LoomLimits.of(runtime.trust).duration), delay: 0)
                LoomCurve.place(plane, in: target, curve: curve)
            }
        }
        return true
    }

    private func resource(_ kind: LoomMacResource, _ id: UInt64, _ instance: UInt32, _ frame: CGRect, _ revealed: Bool) -> Any? {
        guard let page = session?.handle else { return nil }
        let result = LoomRustElementInto(page.id, instance, &bytes, bytes.count)
        guard result.state == 0, let raw = result.id == 0 ? bytes : LoomRustHandle.bytes(result) else { return nil }
        var reader = LoomRustReader(raw, count: result.length), style = Style()
        let pipeline = host.pipeline, key = id << 8 | UInt64(kind.rawValue), old = parts[key]?.0
        if kind == .shader, raw.first == 255, let layer = pipeline.pageShader(&reader, size: frame.size, reusing: old) {
            parts[key] = (layer, nil); return layer
        }
        if kind == .media || (kind == .control && raw.first == NodeKind.particles.rawValue), let element = reader.hostedLeaf(size: frame.size) {
            let layer = old ?? LoomLayer()
            layer.owner = element; layer.bounds.size = frame.size
            if kind == .media { pipeline.renderer.hostMedia(element, layer) }
            else { pipeline.renderer.applyEmitter(layer, element, hosted: true) }
            parts[key] = (layer, element); return layer
        }
        if kind == .text || kind == .picture, let leaf = reader.readLeaf(into: &style),
           let paint = LoomRustPage.directLeaf(pipeline, kind, style, leaf.font, leaf.foreground, frame.size, revealed) { return paint }
        host.runtime.document.refused("draw.layer.\(kind)", "resource", String(instance))
        return nil
    }
}
#endif

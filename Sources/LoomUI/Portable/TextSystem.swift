import Foundation
import LoomCore

public final class TextSystem: TextMeasurer {
    public typealias AttributedTextAlignment = LoomTextAlignment

    public var theme: LoomTheme {
        get { lock.withLock { current } }
        set {
            lock.lock()
            var theme = newValue
            swap(&theme, &current)
            paletteKey = nil
            imageSizes.removeAll(keepingCapacity: true)
            lock.unlock()
        }
    }
    private struct ImageSizeKey: Hashable {
        let name: String
        let scale: CGFloat
    }
    private struct MeasuredThemedImage {
        weak var element: Element?
        let size: CGSize
    }
    private var measuredThemedImages: [ObjectIdentifier: MeasuredThemedImage] = [:]
    private var themedImagePruneThreshold = 256
    private var current: LoomTheme
    private var paletteKey: Int?
    private var imageSizes: [ImageSizeKey: CGSize] = [:]
    weak var images: LoomImageSource? {
        didSet {
            if images !== oldValue { clearImageSizeCache() }
        }
    }
    var scale: CGFloat = 2 {
        didSet {
            if scale != oldValue { clearImageSizeCache() }
        }
    }

    func clearImageSizeCache() {
        lock.withLock { imageSizes.removeAll(keepingCapacity: true) }
    }
    var sharedBoxes: LoomSharedTextBoxes? = .shared
    private let hostTextRegistry: LoomHostText?
    private var hostRegistry: LoomHostText { hostTextRegistry ?? LoomHostText.shared }
    private lazy var hostBoxes = HostTextBoxCache()
    var hostBoxKeyCount: Int {
        let cache = lock.withLock { hostBoxes }
        return hostRegistry.boxKeyCount(in: cache)
    }
    var onHostLayoutInvalidated: ((Element) -> Void)?
    private var hostTrust: LoomTrust = .untrusted
    private var mainThreadHostText = false
    var hostTextTrust: LoomTrust {
        get { lock.withLock { hostTrust } }
        set { lock.withLock { hostTrust = newValue } }
    }

    var requiresMainThreadHostText: Bool { lock.withLock { mainThreadHostText } }

    func setRequiresMainThreadHostText(_ required: Bool) {
        precondition(Thread.isMainThread)
        lock.lock()
        defer { lock.unlock() }
        guard mainThreadHostText != required else { return }
        mainThreadHostText = required
        generation += 1
    }

    private func canResolveHostLocked() -> Bool {
        hostTrust >= .app && (!mainThreadHostText || Thread.isMainThread)
    }
    private struct Entry {
        var boxes: [TextBox]
        var older: Int32
        var newer: Int32
        var units: Int = 0
        var spans = false
    }
    private struct BoxCache {
        var index = TextBoxIndex()
        var entries: [Entry] = []
        var freeSlots: [Int32] = []
        var oldest: Int32 = -1
        var newest: Int32 = -1

        mutating func unlink(_ i: Int32) {
            let older = entries[Int(i)].older, newer = entries[Int(i)].newer
            if older >= 0 { entries[Int(older)].newer = newer } else { oldest = newer }
            if newer >= 0 { entries[Int(newer)].older = older } else { newest = older }
        }

        func find(_ key: TextKey) -> Int32? {
            index.find(key.hashValue) { entries[$0].boxes[0].key == key }
        }

        mutating func remove(_ i: Int32) {
            unlink(i)
            index.remove(i, hash: entries[Int(i)].boxes[0].key.hashValue)
            entries[Int(i)].boxes = []
            freeSlots.append(i)
        }

        mutating func linkNewest(_ i: Int32) {
            entries[Int(i)].older = newest
            entries[Int(i)].newer = -1
            if newest >= 0 { entries[Int(newest)].newer = i } else { oldest = i }
            newest = i
        }

        mutating func touch(_ i: Int32) {
            guard i != newest else { return }
            unlink(i)
            linkNewest(i)
        }
    }
    private struct WrappedText {
        let label: LoomCoreTextBackend.Label
        let width: CGFloat
        let palette: Int
        let lines: [LoomShapedLine]
        let widths: [CGFloat]

        // A line breaks the same way when the whole line after it is still the same text.
        func keptLines(for text: LoomCoreTextBackend.Label, paragraphStart: (Int) -> Int) -> Int {
            func start(_ line: Int) -> Int { lines[line].characterRange.location }
            var same = max(1, lines.count - 8)
            guard text.matches(label, from: 0, to: start(same)) else { return 0 }
            while same + 1 < lines.count, text.matches(label, from: start(same), to: start(same + 1)) { same += 1 }
            same -= 1
            let paragraph = paragraphStart(start(same))
            if !text.startsWithLetter(at: paragraph) {
                while same > 0, start(same) > paragraph { same -= 1 }
            }
            return same
        }
    }

    private struct RecentWraps {
        var last: WrappedText?
        var other: WrappedText?

        func at(_ width: CGFloat) -> WrappedText? { last?.width == width ? last : other }

        mutating func keep(_ wrap: WrappedText) {
            if last?.width != wrap.width { other = last }
            last = wrap
        }
    }

    private var longWraps = RecentWraps()
    private var shortWraps = RecentWraps()
    private var boxCache = BoxCache()
    private let lock = NSLock()
    private let prepareQueue = DispatchQueue(label: "loom.text.prepare", qos: .userInteractive, attributes: .concurrent)
    private var warmedCount = 0
    private var fonts: [FontSpec: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)] = [:]
    private var plainEllipses: [ObjectIdentifier: (font: LoomFont, line: LoomShapedLine)] = [:]
    private var cacheCount = 0
    var cacheLimit = 4000
    private var cacheUnits = 0
    private var cacheSpanUnits = 0
    var cacheUnitLimit = 300_000
    private var evictionCount = 0
    private var generation = 0
    private var typesetters = TypesetterCache()
    private var measuring: (key: TextKey, width: CGFloat)?
    private var preparingTail: (key: TextKey, width: CGFloat, job: DispatchWorkItem)?
    private var liveResizing = false
    private var learned: [Int32: [CGFloat]] = [:]
    private(set) var learnedVersion = 0
    private var layoutCount = 0
    public private(set) var mainLayouts = 0
    public private(set) var hits = 0

    public var measureNativeControl: LoomNativeControlMeasure?
    public var measureMedia: LoomNativeControlMeasure?
    var measureChildDocument: LoomNativeControlMeasure?

    public var warmed: Int { lock.withLock { warmedCount } }
    var evictions: Int { lock.withLock { evictionCount } }
    public var layouts: Int { lock.withLock { layoutCount } }
    var typesetterMisses: Int { lock.withLock { typesetters.misses } }

    public init(theme: LoomTheme) {
        self.current = theme
        self.hostTextRegistry = nil
    }

    private func truncationToken(font: LoomFont, attributes: LoomCoreTextBackend.Style) -> LoomShapedLine {
        let plain = attributes.plain
        if plain {
            let id = ObjectIdentifier(font)
            let cached = lock.withLock { plainEllipses[id] }
            if let cached, cached.font === font { return cached.line }
            let line = attributes.truncationToken
            lock.lock()
            if plainEllipses.count >= 64 { plainEllipses.removeAll(keepingCapacity: true) }
            plainEllipses[id] = (font, line)
            lock.unlock()
            return line
        }
        return attributes.truncationToken
    }

    init(theme: LoomTheme, hostTextRegistry: LoomHostText?) {
        self.current = theme
        self.hostTextRegistry = hostTextRegistry
    }

    public func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize? {
        if element.kind == .media { return measureChildDocument?(element, maxWidth) ?? measureMedia?(element, maxWidth) }
        if element.kind == .stepSlider {
            _ = stepSliderBox(element)
            return measureNativeControl?(element, maxWidth)
        }
        if element.kind == .segments, !element.style.glassSize.isEmpty, let size = MetalGlassSegmentSize(name: element.style.glassSize) {
            let titles = segmentsBox(element).key.titles
            let c = LoomGlassSegmentedText.layout(titles, size: size).controlSize
            return CGSize(width: ceil(c.width * 2) / 2, height: c.height)
        }
        let segments = element.kind == .segments ? segmentsBox(element) : nil
        if let segments {
            if element.style.overlapping { return segments.size(element.style, maxWidth: maxWidth) }
            if let style = segments.key.compactStyle {
                return CGSize(width: min(maxWidth, style.slotWidths(segments.sizes).reduce(0, +)), height: style.height)
            }
        }
        if element.kind == .tokenField || element.kind == .chartLegend || element.kind == .chart {
            return Self.controlSize(element, maxWidth: maxWidth, theme: current)
        }
        if let m = measureNativeControl?(element, maxWidth) { return m }
        if let size = segments?.size(element.style, maxWidth: maxWidth) { return size }
        if element.kind == .textField, LoomFieldStep.takesLines(element) {
            return LoomMultilineField.size(element, font: cachedFont(element.effectiveFont), maxWidth: maxWidth)
        }
        return nil
    }

    public func reset() {
        lock.lock()
        defer { lock.unlock() }
        fonts.removeAll()
        plainEllipses.removeAll()
        longWraps = RecentWraps()
        shortWraps = RecentWraps()
        typesetters = TypesetterCache()
        var fresh = BoxCache()
        swap(&fresh, &boxCache)
        cacheCount = 0
        cacheUnits = 0
        cacheSpanUnits = 0
        imageSizes.removeAll(keepingCapacity: true)
        generation += 1
        learned.removeAll()
        learnedVersion += 1
    }

    var currentGeneration: Int { lock.withLock { generation } }

    func setLiveResizing(_ active: Bool) {
        lock.lock()
        liveResizing = active
        if active { generation += 1 }
        lock.unlock()
    }

    func learnedWidths(_ node: Int32) -> [CGFloat] { learned[node] ?? [] }

    func forgetWidths() {
        learned.removeAll()
        learnedVersion += 1
    }

    private func cachedBoxes<T>(_ key: TextKey, _ read: ([TextBox]) -> T) -> T {
        lock.withLock { read(boxCache.find(key).map { boxCache.entries[Int($0)].boxes } ?? []) }
    }

    func cachedWidths(_ k: TextKey) -> [CGFloat] { cachedBoxes(k) { $0.map(\.width) } }

    @inline(__always)
    private func withBoxCache(_ expected: Int? = nil, _ body: (inout BoxCache) -> Void) {
        lock.lock()
        defer { lock.unlock() }
        if let expected, expected != generation { return }
        var cache = BoxCache()
        swap(&cache, &boxCache)
        body(&cache)
        swap(&cache, &boxCache)
    }

    func dropSizedBoxes() {
        withBoxCache { c in
            for i in c.entries.indices where !c.entries[i].boxes.isEmpty {
                let boxes = c.entries[i].boxes
                let kept = boxes.filter { $0.width == .greatestFiniteMagnitude }
                guard kept.count != boxes.count else { continue }
                tally(kept.count - boxes.count, c.entries[i])
                if kept.isEmpty {
                    c.remove(Int32(i))
                } else {
                    c.entries[i].boxes = kept
                }
            }
        }
    }

    func learnWrappedWidth(_ node: Int32, _ key: TextKey, _ width: CGFloat) {
        if !lock.withLock({ liveResizing }), cached(key, width: width)?.wrapped == true { learn(node, width) }
    }

    func learn(_ node: Int32, _ width: CGFloat) {
        var widths = learned[node] ?? []
        guard !widths.contains(width) else { return }
        widths.append(width)
        if widths.count > 3 { widths.removeFirst() }
        learned[node] = widths
        learnedVersion += 1
    }

    private func key(_ e: Element) -> TextKey { key(e, e.style) }

    private var secretTexts: [String: String] = [:]

    func setSecretText(_ text: String?, for name: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard secretTexts[name] != text else { return false }
        secretTexts[name] = text
        return true
    }

    func secretText(for name: String) -> String? { lock.withLock { secretTexts[name] } }

    func secretText(for name: String, format: String) -> String? {
        guard let secret = secretText(for: name) else { return nil }
        guard let placeholder = format.range(of: "%@") else { return secret }
        return format.replacingCharacters(in: placeholder, with: secret)
    }

    private func key(_ e: Element, _ s: ElementStyle) -> TextKey { e.withStyle { key($0, font: e.effectiveFont, foreground: e.effectiveForeground, align: s.textAlign, indentsFromRight: s.indentsFromRight) } }

    func key(_ s: borrowing Style, font: FontSpec, foreground: ColorRef?, align: Align? = nil, indentsFromRight: Bool = false) -> TextKey {
        let align = align ?? s.textAlign
        guard let t = s.leafText else {
            return TextKey(text: s.rawText, font: font, lineLimit: s.lineLimit, align: align, strike: false, underline: false, naturalAlignment: s.naturalTextAlignment)
        }
        if !t.secretText.isEmpty {
            var secretKey = TextKey(text: secretText(for: t.secretText, format: t.secretFormat) ?? "", font: font, lineLimit: s.lineLimit, align: align, strike: t.strike, underline: t.underline, truncation: t.truncation, smooth: t.smooth, legacyStrike: t.legacyStrike, firstLineIndent: t.firstLineIndent, indentsFromRight: indentsFromRight, naturalAlignment: s.naturalTextAlignment)
            secretKey.secret = true; secretKey.kern = t.kerning
            return secretKey
        }
        let text = t.spans.isNull ? s.rawText : ""
        var k = TextKey(text: text, font: font, lineLimit: s.lineLimit, align: align, strike: t.strike, underline: t.underline, markdown: t.markdown, ink: TextSystem.ink(text, spans: t.spans, markdown: t.markdown, markdownInk: t.markdownInk, foreground: foreground), boldInk: t.markdownInk, spans: t.spans, linkWeight: t.markdownLink, truncation: t.truncation, smooth: t.smooth, legacyStrike: t.legacyStrike, firstLineIndent: t.firstLineIndent, indentsFromRight: indentsFromRight, naturalAlignment: s.naturalTextAlignment, linkInk: t.markdownLinkInk)
        k.kern = t.kerning
        return k
    }

    private typealias HostEntry = (layout: LoomHostTextLayout, generation: UInt64)

    private struct HostSnapshot {
        let resolves: Bool
        let paletteIdentity: Int
        let filter: LoomHostTextContentFilter?
    }

    private func hostSnapshot(generation g: Int? = nil) -> HostSnapshot {
        lock.lock()
        defer { lock.unlock() }
        return HostSnapshot(resolves: (g == nil || g == generation) && canResolveHostLocked(),
                            paletteIdentity: current.identity, filter: current.hostTextContentFilter)
    }

    private func hostEntryLocked(_ id: String) -> HostEntry? {
        guard canResolveHostLocked(), let entry = hostRegistry.entry(id), entry.layout.supported,
              entry.layout.matchesPalette(current.identity) else { return nil }
        return entry
    }

    private func matchesHostLocked(_ host: HostTextIdentity, id: String, entry: HostEntry) -> Bool {
        host.matchesRegistration(id: id, generation: entry.generation, paletteIdentity: entry.layout.paletteIdentity, filterID: current.hostTextContentFilter?.id)
    }

    private func hostEntry(_ id: String, _ snapshot: HostSnapshot) -> HostEntry? {
        guard snapshot.resolves, let entry = hostRegistry.entry(id), entry.layout.supported,
              entry.layout.matchesPalette(snapshot.paletteIdentity) else { return nil }
        return entry
    }

    private func hostStatus(_ id: String?, existing: HostTextIdentity?, for e: Element) -> (matches: Bool, resolves: Bool) {
        guard let id else { return (existing == nil, false) }
        let snapshot = hostSnapshot()
        if let existing = existing as? RegisteredHostTextIdentity,
           existing.id == id, existing.paletteIdentity == snapshot.paletteIdentity, snapshot.resolves,
           hostRegistry.isNewestRegistration(existing.generation) {
            let matches = existing.filterID == snapshot.filter?.id
                && existing.smooth == e.style.smoothFonts && existing.font == e.effectiveFont
            return (matches, true)
        }
        guard let entry = hostEntry(id, snapshot) else { return (existing == nil, false) }
        guard let existing else { return (false, true) }
        let matches = existing.matchesRegistration(id: id, generation: entry.generation, paletteIdentity: entry.layout.paletteIdentity, filterID: snapshot.filter?.id)
            && existing.smooth == e.style.smoothFonts && existing.font == e.effectiveFont
        return (matches, true)
    }

    private func hostBox(_ k: TextKey, id: String, generation g: Int?, reusing old: TextBox?) -> TextBox? {
        let snapshot = hostSnapshot(generation: g)
        guard snapshot.resolves else { return nil }
        let cache = lock.withLock { hostBoxes }
        let filter = snapshot.filter
        return hostRegistry.cachedBox(id, cache: cache) { layout, generation in
            guard layout.supported, layout.matchesPalette(snapshot.paletteIdentity) else { return nil }
            if let old, let host = old.key.host,
               host.matchesRegistration(id: id, generation: generation, paletteIdentity: layout.paletteIdentity, filterID: filter?.id),
               host.smooth == k.smooth, host.font == k.font { return old }
            let identity: HostTextIdentity
            if hostRegistry.keepsTextForRegistration {
                identity = RegisteredHostTextIdentity(id: id, generation: generation, paletteIdentity: layout.paletteIdentity, filterID: filter?.id, smooth: k.smooth, font: k.font)
            } else {
                identity = HostTextIdentity(id: id, generation: generation, paletteIdentity: layout.paletteIdentity, filterID: filter?.id, smooth: k.smooth, font: k.font)
            }
            return cache.box(for: identity) {
                var key = k
                key.host = identity
                let box = TextBox(key: key, width: layout.size.width, lines: layout.lines, origins: layout.origins, size: layout.size)
                box.paletteIdentity = layout.paletteIdentity
                box.links = layout.links.filter { link in
                    let range = link.range
                    return range.location >= 0 && range.location <= layout.string.length && range.length > 0 && range.length <= layout.string.length - range.location
                }
                box.actions = layout.actions.filter { action in
                    guard case let .range(range) = action.area else { return true }
                    return range.location >= 0 && range.location <= layout.string.length && range.length > 0 && range.length <= layout.string.length - range.location
                }
                box.quotes = layout.quotes
                box.imageScale = layout.quoteScale
                box.hostSpans = layout.sourceSpans
                box.backgroundFills = layout.backgroundFills
                box.fills = layout.fills
                box.hostLineFills = layout.lineFills
                if !layout.spoilers.isEmpty {
                    box.spoilers = layout.spoilers.map { $0.range }
                    box.hostSpoilerRects = layout.spoilers.map { $0.rect }
                    box.hostSpoilerColor = layout.spoilerColor
                    box.hostSpoilerMaskBounds = layout.spoilerMaskBounds
                    box.hostSpoilerReveal = layout.onSpoilerReveal
                }
                if !layout.emojis.isEmpty {
                    box.emojis = layout.emojis.map { (range: $0.range, id: $0.id) }
                    box.hostEmojiRects = layout.emojis.map { $0.rect }
                    box.hostInlineMediaTint = layout.inlineMediaTint
                }
                #if !LOOM_PORTABLE
                box.nativeParagraph = layout.nativeParagraph
                #endif
                box.hostDecoration = layout.decoration
                box.hostSplitsLetters = layout.splitsLetters
                box.hostSelectionGeometry = layout.selectionGeometry
                box.hostGlyphInk = layout.glyphInk?.bounds
                box.usesRectangularSelection = layout.usesRectangularSelection
                box.hostContentFilter = filter
                box.string = layout.string
                box.lineHeight = layout.lineHeight
                return box
            }
        }
    }

    private func resolveHost(_ k: TextKey, generation: Int? = nil, reusing old: TextBox? = nil) -> (key: TextKey, host: TextBox?) {
        guard let id = LoomHostText.id(k.spans) else { return (k, nil) }
        if let box = hostBox(k, id: id, generation: generation, reusing: old) { return (k, box) }
        return (hostFallbackKey(k), nil)
    }

    private func hostFallbackKey(_ k: TextKey) -> TextKey {
        var fallback = k
        if case let .list(items) = k.spans, case var .record(record) = items[0] {
            record["host"] = nil
            record["gen"] = nil
            fallback.spans = .list([.record(record)])
        }
        fallback.host = nil
        fallback.hostFallback = true
        return fallback.hashingContentOnce()
    }

    static let parallelMinimum = 16
    var deferring = false
    private var deferred: [(element: Element, key: TextKey, width: CGFloat)] = []

    func needsShaping(_ e: Element) -> TextKey? {
        let old = e.textLayout as? TextBox
        let stampMatches = e.textStamp == e.styleStamp
        let stale = old.map { $0.themed && $0.key.host == nil && $0.paletteIdentity != self.current.identity } ?? false
        if stampMatches, let old, !old.checksHostRegistration, !stale { return nil }
        let s = e.style
        guard s.counter.isEmpty else { return nil }
        if let id = LoomHostText.id(s.spans) {
            let host = hostStatus(id, existing: old?.key.host, for: e)
            if host.matches, host.resolves || (stampMatches && old?.checksHostRegistration == true) {
                e.textStamp = e.styleStamp
                return nil
            }
            let k = key(e, s)
            let resolvedKey = host.resolves ? k : hostFallbackKey(k)
            if host.matches, old?.key == resolvedKey {
                e.textStamp = e.styleStamp
                return nil
            }
            e.invalidateLayout()
            e.dirty.insert(.layout)
            return resolvedKey
        }
        let k = key(e, s)
        if old?.key == k, !stale {
            e.textStamp = e.styleStamp
            return nil
        }
        return k
    }

    func cachedFont(_ spec: FontSpec) -> LoomFont {
        let known = lock.withLock { fonts[spec]?.0 }
        return known ?? theme.font(spec)
    }

    func refreshPaintOnly(_ e: Element) {
        guard !e.dirty.contains(.layout), let old = e.textLayout as? TextBox else { return }
        let s = e.style
        guard s.counter.isEmpty else { return }
        let k: TextKey
        let id = LoomHostText.id(s.spans)
        if id != nil || old.key.host != nil {
            let host = hostStatus(id, existing: old.key.host, for: e)
            guard host.matches else {
                e.invalidateLayout()
                e.dirty.insert(.layout)
                onHostLayoutInvalidated?(e)
                return
            }
            if host.resolves {
                e.textStamp = e.styleStamp
                return
            }
            k = hostFallbackKey(key(e, s))
        } else {
            k = key(e, s)
        }
        if old.key == k {
            e.textStamp = e.styleStamp
            return
        }
        let next: TextBox
        if old.key.host == nil, !old.usesNativeFont, let highlights = k.highlights,
           old.string.isEqual(to: highlights.text.string),
           let reused = highlightedFromExisting(k, highlights, existing: old) {
            e.textStamp = e.styleStamp
            e.textLayout = reused
            next = reused
        } else {
            next = box(e, key: k, width: old.width)
        }
        if next.size != old.size {
            e.invalidateLayout()
            e.dirty.insert(.layout)
            onHostLayoutInvalidated?(e)
        }
    }

    private var lockedPalette: Int {
        if let paletteKey { return paletteKey }
        let key = LoomSharedTextBoxes.palette(current)
        paletteKey = key
        return key
    }

    @inline(__always)
    private func measurementContext(_ font: FontSpec, generation expected: Int? = nil, state: PrepareState? = nil)
        -> (Bool, LoomTheme, Int, Int, (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)?, Int)? {
        if let state { return (state.resizing, state.theme, state.identity, state.palette, state.fonts[font], state.revision) }
        lock.lock()
        defer { lock.unlock() }
        if let expected, expected != generation { return nil }
        return (liveResizing, current, current.identity, lockedPalette, fonts[font], generation)
    }

    private func highlightedFromExisting(_ k: TextKey, _ highlights: (text: LoomRichText, plain: TextKey), existing old: TextBox) -> TextBox? {
        let key = k.hashingContentOnce()
        if let hit = cached(key, width: old.width) {
            hits += 1
            return hit
        }
        guard let (resizing, theme, identity, palette, known, _) = measurementContext(key.font) else { return nil }
        guard theme.nativeFont(key.font) == nil else { return nil }
        let pool = key.secret ? nil : sharedBoxes
        if let pool, let shared = pool.get(LoomSharedTextBoxes.Key(palette: palette, text: key, width: old.width)),
           !shared.themed || shared.paletteIdentity == identity {
            hits += 1
            insert(shared, generation: nil)
            return shared
        }
        let font = known?.0 ?? cachedFont(key.font)
        guard font.fontName.hasPrefix("."),
              highlights.text.runs.last.map({ NSMaxRange($0.range) }) ?? .max <= 1_024 else { return nil }
        guard let box = old.highlighted(key, highlights.text, font: font, theme: theme) else { return nil }
        insert(box, generation: nil)
        if let pool, box.images.isEmpty, !resizing || box.width == .greatestFiniteMagnitude {
            let keyWidth = box.width == .greatestFiniteMagnitude ? CGFloat.greatestFiniteMagnitude : old.width
            pool.set(LoomSharedTextBoxes.Key(palette: palette, text: key, width: keyWidth), box)
        }
        return box
    }

    private static func width(_ maxWidth: CGFloat) -> CGFloat {
        maxWidth.isFinite ? max(0, (maxWidth + 1e-6).rounded(.down)) : .greatestFiniteMagnitude
    }

    private func current(_ e: Element, width: CGFloat, maxWidth: CGFloat) -> TextBox? {
        guard e.textStamp == e.styleStamp, let b = e.textLayout as? TextBox,
              b.serves(b.key.host == nil ? width : maxWidth) else { return nil }
        if b.themed, b.key.host == nil, b.paletteIdentity != self.current.identity { return nil }
        if b.checksHostRegistration {
            guard let id = b.key.host?.id ?? LoomHostText.id(e.style.spans),
                  hostStatus(id, existing: b.key.host, for: e).matches else { return nil }
        }
        return b
    }

    private func attachHost(_ box: TextBox, to e: Element) {
        e.textLayout = box
        e.textStamp = e.styleStamp
    }

    static var prepareWorkerLimit = 4

    private struct PrepareWork {
        let key: TextKey; var existingIdeal: TextBox?; var needsIdeal: Bool; var widths: [CGFloat]
        let ownerJob: Int, ownerExact: Bool, reuseBase: TextBox?
    }

    private final class PrepareChunkResult {
        var ideals: [(job: Int, box: TextBox)] = [], boxes: [TextBox] = [], shaped = 0
    }

    private struct PrepareState {
        let resizing: Bool, theme: LoomTheme, identity: Int, palette: Int, revision: Int
        let fonts: [FontSpec: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)]
    }

    private var prepareWork: [PrepareWork] = [], prepareFirst: [TextKey: (job: Int, work: Int)] = [:], prepareProduced: [TextBox] = [], prepareChunks: [PrepareChunkResult] = []

    func prepare(_ jobs: [(key: TextKey, widths: [CGFloat])], exact: Set<Int> = [], attach owners: [Element]? = nil) {
        var work: [PrepareWork] = [], first: [TextKey: (job: Int, work: Int)] = [:], produced: [TextBox] = [], chunks: [PrepareChunkResult] = []
        swap(&work, &prepareWork); swap(&first, &prepareFirst); swap(&produced, &prepareProduced); swap(&chunks, &prepareChunks)
        defer {
            for c in chunks { c.ideals.removeAll(keepingCapacity: c.ideals.capacity <= 64); c.boxes.removeAll(keepingCapacity: c.boxes.capacity <= 64); c.shaped = 0 }
            if prepareChunks.isEmpty { if chunks.count > 8 { chunks.removeAll() }; prepareChunks = chunks }
            if prepareProduced.isEmpty { produced.removeAll(keepingCapacity: produced.capacity <= 128); prepareProduced = produced }
            if prepareFirst.isEmpty { first.removeAll(keepingCapacity: first.capacity <= 256); prepareFirst = first }
            if prepareWork.isEmpty { work.removeAll(keepingCapacity: work.capacity <= 128); prepareWork = work }
        }
        if first.capacity < jobs.count { first.reserveCapacity(jobs.count) }
        if work.capacity < jobs.count { work.reserveCapacity(jobs.count) }
        var ideal = [TextBox?](repeating: nil, count: owners == nil ? 0 : jobs.count), duplicates: [(job: Int, of: Int)] = []
        for (j, job) in jobs.enumerated() {
            let key = job.key.hashingContentOnce()
            let probed = job.widths.isEmpty
            if probed, let b = cached(key, width: .greatestFiniteMagnitude) {
                if owners != nil { ideal[j] = b }
                continue
            }
            let isExact = !probed && exact.contains(j)
            if let f = first[key] {
                if owners != nil { duplicates.append((j, f.job)) }
                var wi = f.work
                if !isExact {
                    if wi >= 0 {
                        if !work[wi].needsIdeal && work[wi].existingIdeal == nil {
                            if let b = cached(key, width: .greatestFiniteMagnitude) {
                                work[wi].existingIdeal = b
                            } else {
                                work[wi].needsIdeal = true
                            }
                        }
                    } else if cached(key, width: .greatestFiniteMagnitude) == nil {
                        wi = work.count
                        first[key] = (f.job, wi)
                        work.append(PrepareWork(key: key, existingIdeal: nil, needsIdeal: true, widths: [], ownerJob: -1, ownerExact: false, reuseBase: nil))
                    }
                }
                if !probed {
                    let known = wi >= 0 ? work[wi].existingIdeal : nil
                    for w in job.widths {
                        if let known, known.serves(w) { continue }
                        if wi >= 0, work[wi].widths.contains(w) { continue }
                        if cached(key, width: w) != nil { continue }
                        if wi < 0 {
                            wi = work.count
                            first[key] = (f.job, wi)
                            work.append(PrepareWork(key: key, existingIdeal: cached(key, width: .greatestFiniteMagnitude), needsIdeal: false, widths: [w], ownerJob: -1, ownerExact: false, reuseBase: nil))
                        } else {
                            work[wi].widths.append(w)
                        }
                    }
                }
                continue
            }
            let knownIdeal: TextBox?
            let needsIdeal: Bool
            var pendingWidths: [CGFloat] = []
            var ownerJob = -1
            if isExact {
                let firstWidth = job.widths[0]
                if let b = cached(key, width: firstWidth) {
                    if owners != nil { ideal[j] = b }
                    knownIdeal = b.width == .greatestFiniteMagnitude ? b : nil
                    needsIdeal = false
                    for w in job.widths where w != firstWidth {
                        if b.serves(w) || pendingWidths.contains(w) { continue }
                        if cached(key, width: w) == nil { pendingWidths.append(w) }
                    }
                } else {
                    knownIdeal = cached(key, width: .greatestFiniteMagnitude)
                    needsIdeal = false
                    for w in job.widths {
                        if let knownIdeal, knownIdeal.serves(w) { continue }
                        if pendingWidths.contains(w) { continue }
                        if w == firstWidth || cached(key, width: w) == nil { pendingWidths.append(w) }
                    }
                    if owners != nil { ownerJob = j }
                }
            } else {
                if !probed, let b = cached(key, width: .greatestFiniteMagnitude) {
                    knownIdeal = b
                    needsIdeal = false
                    if owners != nil { ideal[j] = b }
                } else {
                    knownIdeal = nil
                    needsIdeal = true
                    if owners != nil { ownerJob = j }
                }
                for w in job.widths {
                    if let knownIdeal, knownIdeal.serves(w) { continue }
                    if pendingWidths.contains(w) { continue }
                    if cached(key, width: w) == nil { pendingWidths.append(w) }
                }
            }
            guard needsIdeal || !pendingWidths.isEmpty else {
                first[key] = (j, -1)
                continue
            }
            let reuseBase = owners.flatMap { !$0[j].awaitsMeasure ? ($0[j].textLayout as? TextBox) : nil }
            first[key] = (j, work.count)
            work.append(PrepareWork(key: key, existingIdeal: knownIdeal, needsIdeal: needsIdeal, widths: pendingWidths, ownerJob: ownerJob, ownerExact: isExact, reuseBase: reuseBase))
        }
        if !work.isEmpty {
            lock.lock()
            let theme = current, palette = lockedPalette
            let state = PrepareState(resizing: liveResizing, theme: theme, identity: theme.identity, palette: palette, revision: generation, fonts: fonts)
            lock.unlock()
            let workers = work.count < 4 ? 1 : min(work.count, max(1, Self.prepareWorkerLimit)), total = work.count
            var totalShaped = 0
            do {
                let items = work
                func shape(_ worker: Int, into boxes: inout [TextBox], shaped: inout Int, own: (Int, TextBox) -> Void) {
                    if boxes.capacity < (total + workers - 1) / workers { boxes.reserveCapacity((total + workers - 1) / workers) }
                    autoreleasepool {
                        var idx = worker
                        while idx < total {
                            let item = items[idx]
                            let out = layoutGroup(item.key, existingIdeal: item.existingIdeal, needsIdeal: item.needsIdeal, widths: item.widths, generation: nil, state: state, reuseBase: item.reuseBase)
                            if item.ownerJob >= 0, let b = item.ownerExact ? (out.boxes.first(where: { $0.key == item.key }) ?? out.ideal) : out.ideal { own(item.ownerJob, b) }
                            boxes.append(contentsOf: out.boxes); shaped += out.shaped; idx += workers
                        }
                    }
                }
                if workers == 1 {
                    shape(0, into: &produced, shaped: &totalShaped) { ideal[$0] = $1 }
                } else {
                    while chunks.count < workers { chunks.append(PrepareChunkResult()) }
                    let group = DispatchGroup()
                    for worker in 0..<workers {
                        let chunk = chunks[worker]
                        prepareQueue.async(group: group) { shape(worker, into: &chunk.boxes, shaped: &chunk.shaped) { chunk.ideals.append(($0, $1)) } }
                    }
                    group.wait()
                    let needed = (0..<workers).reduce(0) { $0 + chunks[$1].boxes.count }
                    if produced.capacity < needed { produced.reserveCapacity(needed) }
                    for worker in 0..<workers {
                        let chunk = chunks[worker]
                        for pair in chunk.ideals { ideal[pair.job] = pair.box }
                        produced.append(contentsOf: chunk.boxes); totalShaped += chunk.shaped
                    }
                }
            }
            if totalShaped > 0 { lock.lock(); layoutCount += totalShaped; lock.unlock() }
            insertBatch(produced, generation: nil)
        }
        guard let owners else { return }
        for d in duplicates { ideal[d.job] = ideal[d.of] }
        for j in 0..<owners.count {
            guard let b = ideal[j] else { continue }
            let e = owners[j]
            if e.awaitsMeasure {
                e.textLayout = b
                e.textStamp = e.styleStamp
            } else if let old = e.textLayout as? TextBox, b.size == old.size, b.serves(old.width) {
                e.textLayout = b
                e.textStamp = e.styleStamp
            }
        }
    }

    func isCached(_ k: TextKey, width: CGFloat) -> Bool { cached(k, width: TextSystem.width(width)) != nil }

    func cachedBox(_ k: TextKey, width: CGFloat, generation: Int? = nil) -> TextBox? {
        cached(k, width: TextSystem.width(width), generation: generation)
    }

    func takeDeferred() -> [(element: Element, key: TextKey, width: CGFloat)] {
        defer { deferred = [] }
        return deferred
    }

    private func estimate(_ e: Element, key k: TextKey, width: CGFloat) -> CGSize? {
        if let b = e.textLayout as? TextBox, b.key == k, b.serves(width) { return nil }
        guard cached(k, width: width) == nil, let ideal = cached(k, width: .greatestFiniteMagnitude), ideal.lineHeight > 0 else { return nil }
        deferred.append((e, k.hashingContentOnce(), width))
        var lines = max(1, Int((ideal.size.width / max(1, width)).rounded(.up)))
        if k.lineLimit > 0 { lines = min(lines, k.lineLimit) } else if k.truncates { lines = 1 }
        let spacing = k.font.lineHeightBits != 0 ? 0 : floor(ideal.lineHeight * 0.12)
        return CGSize(width: min(ideal.size.width, width), height: CGFloat(lines) * (ideal.lineHeight + spacing))
    }

    func box(_ e: Element, maxWidth: CGFloat) -> TextBox {
        let width = TextSystem.width(maxWidth)
        if let b = current(e, width: width, maxWidth: maxWidth) { hits += 1; return b }
        let (k, hosted) = resolveHost(key(e), reusing: e.textLayout as? TextBox)
        if let hosted { attachHost(hosted, to: e); return hosted }
        return box(e, key: k, width: width)
    }

    func box(_ s: borrowing Style, font: FontSpec, foreground: ColorRef?, maxWidth: CGFloat) -> TextBox {
        let width = TextSystem.width(maxWidth), (k, hosted) = resolveHost(key(s, font: font, foreground: foreground))
        return hosted ?? resolveBox(k, width: width)
    }

    private func box(_ e: Element, key k: TextKey, width: CGFloat) -> TextBox {
        if let b = e.textLayout as? TextBox, b.key == k, b.serves(width), adopt(b) { hits += 1; e.textStamp = e.styleStamp; return b }
        e.textStamp = e.styleStamp
        let b = resolveBox(k, width: width, node: e.node)
        e.textLayout = b
        return b
    }

    private func resolveBox(_ raw: TextKey, width: CGFloat, node: Int32? = nil) -> TextBox {
        let k = raw.hashingContentOnce()
        if !k.spans.isNull, Thread.isMainThread, let tail = lock.withLock({ preparingTail }), tail.width == width, tail.key == k { tail.job.wait() }
        if let b = cached(k, width: width) { hits += 1; return b }
        lock.lock(); measuring = (k, width); lock.unlock()
        let b = layout(k, width: width, generation: nil) ?? TextBox(key: k, width: width, lines: [], origins: [], size: .zero)
        mainLayouts += 1
        if let node, b.wrapped && width < .greatestFiniteMagnitude { learn(node, width) }
        insert(b, generation: nil)
        lock.lock(); measuring = nil; lock.unlock()
        return b
    }

    func cached(_ k: TextKey, width: CGFloat, generation g: Int? = nil) -> TextBox? {
        let (k, hosted) = resolveHost(k, generation: g)
        if let hosted { return hosted.serves(width) ? hosted : nil }
        lock.lock()
        defer { lock.unlock() }
        var c = BoxCache()
        swap(&c, &boxCache)
        defer { swap(&c, &boxCache) }
        guard g == nil || g == generation, let i = c.find(k), let j = c.entries[Int(i)].boxes.firstIndex(where: { $0.serves(width) }) else { return nil }
        let b = c.entries[Int(i)].boxes[j]
        guard adoptLocked(b) else {
            if c.entries[Int(i)].boxes.count == 1 {
                c.remove(i)
            } else {
                c.entries[Int(i)].boxes.remove(at: j)
            }
            tally(-1, c.entries[Int(i)])
            return nil
        }
        c.touch(i)
        if liveResizing, b.width < .greatestFiniteMagnitude {
            c.entries[Int(i)].boxes.remove(at: j)
            c.entries[Int(i)].boxes.append(b)
        }
        return b
    }

    @inline(__always) private func adoptLocked(_ b: TextBox) -> Bool {
        if let host = b.key.host {
            guard let entry = hostEntryLocked(host.id) else { return false }
            return matchesHostLocked(host, id: host.id, entry: entry)
        }
        guard b.paletteIdentity != current.identity else { return true }
        guard b.themed, !b.keepsColors(current) else {
            b.paletteIdentity = current.identity
            return true
        }
        guard b.recolorable, !b.backgroundInks.contains(where: { (current.colorOrNil($0)?.alpha ?? 0) == 0 }),
              !b.inkRanges.contains(where: { current.color(b.inks[$0.ink].ref, default: "text").alpha == 0 }) else { return false }
        b.recolor(current)
        return true
    }

    func standsInForRegisteredText(_ b: TextBox, _ e: Element) -> Bool {
        b.key.hostFallback && hostStatus(LoomHostText.id(e.style.spans), existing: nil, for: e).resolves
    }

    func adopt(_ b: TextBox) -> Bool { lock.withLock { adoptLocked(b) } }

    private func insert(_ b: TextBox, generation g: Int?) {
        guard b.key.host == nil else { return }
        withBoxCache(g) { insertLocked(b, into: &$0) }
    }

    private func insertBatch(_ boxes: [TextBox], generation g: Int?) {
        guard !boxes.isEmpty else { return }
        withBoxCache(g) { c in
            for b in boxes where b.key.host == nil { insertLocked(b, into: &c) }
        }
    }

    private func insertLocked(_ b: TextBox, into c: inout BoxCache) {
        if let i = c.find(b.key) {
            if b.width == .greatestFiniteMagnitude {
                if c.entries[Int(i)].boxes.contains(where: { $0.width == .greatestFiniteMagnitude }) {
                    c.touch(i)
                    return
                }
            } else {
                let finiteLimit = liveResizing ? 4 : 2
                var finiteCount = 0
                var oldestFinite = -1
                for (j, existing) in c.entries[Int(i)].boxes.enumerated() where existing.width < .greatestFiniteMagnitude {
                    if existing.width == b.width {
                        c.touch(i)
                        return
                    }
                    if oldestFinite < 0 { oldestFinite = j }
                    finiteCount += 1
                }
                while finiteCount >= finiteLimit, oldestFinite >= 0 {
                    c.entries[Int(i)].boxes.remove(at: oldestFinite)
                    tally(-1, c.entries[Int(i)])
                    finiteCount -= 1
                    oldestFinite = c.entries[Int(i)].boxes.firstIndex(where: { $0.width < .greatestFiniteMagnitude }) ?? -1
                }
            }
            c.entries[Int(i)].boxes.append(b)
            c.touch(i)
            tally(1, c.entries[Int(i)])
        } else {
            let i: Int32
            let units = b.sharesLines ? 1 : TextSystem.cacheUnits(b.key)
            let spans = !b.key.spans.isNull && !b.sharesLines
            if let slot = c.freeSlots.popLast() {
                i = slot
                c.entries[Int(i)].boxes = [b]
                c.entries[Int(i)].units = units
                c.entries[Int(i)].spans = spans
            } else {
                i = Int32(c.entries.count)
                c.entries.append(Entry(boxes: [b], older: -1, newer: -1, units: units, spans: spans))
            }
            c.index.insert(i, hash: b.key.hashValue)
            c.linkNewest(i)
            tally(1, c.entries[Int(i)])
        }
        while c.oldest >= 0 && (cacheCount > cacheLimit || (cacheUnits > cacheUnitLimit && c.oldest != c.newest)) {
            evictLocked(c.oldest, from: &c)
        }
        var i = c.oldest
        while cacheSpanUnits > cacheUnitLimit && i != c.newest {
            let newer = c.entries[Int(i)].newer
            if c.entries[Int(i)].spans { evictLocked(i, from: &c) }
            i = newer
        }
    }

    private func evictLocked(_ i: Int32, from c: inout BoxCache) {
        tally(-c.entries[Int(i)].boxes.count, c.entries[Int(i)])
        c.remove(i)
        evictionCount += 1
    }

    private func tally(_ boxes: Int, _ entry: Entry) {
        cacheCount += boxes
        if entry.spans { cacheSpanUnits += boxes * entry.units } else { cacheUnits += boxes * entry.units }
    }

    static func ink(_ text: String, _ e: Element) -> ColorRef? { ink(text, e, e.style) }

    static func cacheUnits(_ key: TextKey) -> Int {
        max(1, key.text.utf16.count + LoomSpans.plainUTF16Count(key.spans) + key.markdown.utf16.count)
    }

    static func ink(_ text: String, _ e: Element, _ s: ElementStyle) -> ColorRef? { ink(text, spans: s.spans, markdown: s.markdown, markdownInk: s.markdownInk, foreground: e.effectiveForeground) }

    static func ink(_ text: String, spans: Value, markdown: String, markdownInk: ColorRef?, foreground: ColorRef?) -> ColorRef? {
        if case let .spans(parsed) = spans, parsed.isPlain, markdown.isEmpty { return nil }
        if !spans.isNull || markdown == LoomRichMarkdown.mode { return foreground ?? .token("text") }
        guard !markdown.isEmpty, text.contains("[") || (markdownInk != nil && text.contains("**")) else { return nil }
        return foreground ?? .token("text")
    }

    static func hasMarkup(_ e: Element) -> Bool { e.style.hasMarkup }

    static func markup(_ e: Element) -> (string: String, links: [(range: NSRange, target: String)]) {
        if !e.style.spans.isNull { let r = spanText(e.style.spans, markdown: e.style.markdown, boldInk: e.style.markdownInk, linkWeight: e.style.markdownLink); return (r.string, r.links) }
        if e.style.markdown == LoomRichMarkdown.mode { let r = LoomRichMarkdown.parse(e.style.text); return (r.string, r.links) }
        let md = LoomMarkdown.parse(e.style.text, bold: e.style.markdown != LoomMarkdown.linksOnly)
        return (md.string, md.links)
    }

    static func spanText(_ spans: Value, markdown: String, boldInk: ColorRef?, linkWeight: String = "") -> LoomRichText {
        LoomSpans.parse(spans, markdown: markdown, boldInk: boldInk, linkWeight: linkWeight)
    }

    public static func key(text: String, like e: Element) -> TextKey {
        let s = e.style
        let text = s.spans.isNull ? text : ""
        var k = TextKey(text: text, font: e.effectiveFont, lineLimit: s.lineLimit, align: s.textAlign, strike: s.strikethrough, underline: s.underline, markdown: s.markdown, ink: TextSystem.ink(text, e, s), boldInk: s.markdownInk, spans: s.spans, linkWeight: s.markdownLink, truncation: s.truncation, smooth: s.smoothFonts, legacyStrike: s.legacyStrike, firstLineIndent: s.firstLineIndent, indentsFromRight: s.indentsFromRight, naturalAlignment: s.naturalTextAlignment, linkInk: s.markdownLinkInk)
        k.kern = s.kerning
        return k
    }

    static func key(spans: Value, from template: TextKey, ink: ColorRef) -> TextKey {
        var k = template
        k.text = ""
        k.spans = spans
        k.ink = ink
        if case let .spans(parsed) = spans, parsed.isPlain, k.markdown.isEmpty { k.ink = nil }
        return k
    }

    public func warm(_ keys: [TextKey]) { warm(keys.map { ($0, []) }, generation: currentGeneration) }

    private func warm(_ key: TextKey, width: CGFloat, generation g: Int) -> TextBox? {
        if let known = cached(key, width: width, generation: g) { return known }
        guard let box = layout(key, width: width, generation: g) else { return nil }
        insert(box, generation: g)
        lock.withLock { warmedCount += 1 }
        return box
    }

    func warm(_ jobs: [(key: TextKey, widths: [CGFloat])], generation g: Int) {
        for (key, widths) in jobs {
            let key = key.hashingContentOnce()
            guard let ideal = warm(key, width: .greatestFiniteMagnitude, generation: g) else { return }
            for width in widths where ideal.size.width > width {
                guard warm(key, width: width, generation: g) != nil else { return }
            }
        }
    }

    func warmWrapped(_ jobs: [(key: TextKey, width: CGFloat)], generation g: Int) {
        for (key, width) in jobs {
            if lock.withLock({ measuring?.width == width && measuring?.key == key }) { continue }
            guard warm(key, width: width, generation: g) != nil else { return }
        }
    }

    func prepareTail(spans: [Value]) {
        guard (16 ... 2_048).contains(spans.count) else { return }
        let (stream, wrap, g) = lock.withLock { (preparingTail == nil && !liveResizing ? typesetters.streamed : nil, longWraps.last, generation) }
        guard let stream, let wrap, stream.label == wrap.label, case let .list(previous) = stream.key.spans,
              stream.key.host == nil, LoomHostText.id(.list(spans)) == nil else { return }
        let head = LoomRustSession.common(previous, spans).head
        guard head * 2 > spans.count, head < spans.count else { return }
        var key = stream.key
        key.spans = .list(spans)
        let job = DispatchWorkItem { [weak self, width = wrap.width] in
            self?.warmWrapped([(key.hashingContentOnce(), width)], generation: g)
            self?.lock.withLock { self?.preparingTail = nil }
        }
        lock.withLock { preparingTail = (key, wrap.width, job) }
        prepareQueue.async(execute: job)
    }

    func layout(_ k: TextKey, width: CGFloat, generation g: Int?) -> TextBox? {
        let (k, hosted) = resolveHost(k, generation: g)
        if let hosted { return hosted }
        guard let (resizing, theme, identity, palette, known, _) = measurementContext(k.font, generation: g) else { return nil }
        guard !k.secret, let pool = sharedBoxes else {
            let natural = width < .greatestFiniteMagnitude && !k.secret && (k.lineLimit == 1 || k.truncates) ? localNaturalBox(k, palette: identity) : nil
            if let natural, natural.serves(width) { return natural }
            return shape(k, width: width, generation: g, natural: natural)
        }
        let shared = LoomSharedTextBoxes.Key(palette: palette, text: k, width: width)
        if let b = pool.get(shared), !b.themed || b.paletteIdentity == identity { return b }
        var natural: TextBox?
        if width < .greatestFiniteMagnitude {
            if let ideal = pool.get(LoomSharedTextBoxes.Key(palette: palette, text: k, width: .greatestFiniteMagnitude)),
               !ideal.themed || ideal.paletteIdentity == identity {
                if ideal.serves(width) { return ideal }
                natural = ideal
            } else if k.lineLimit == 1 || k.truncates, let ideal = localNaturalBox(k, palette: identity) {
                if ideal.serves(width) { return ideal }
                natural = ideal
            }
        }
        guard let b = k.highlights.flatMap({ highlighted(k, $0, width: width, generation: g, theme: theme, font: known?.0 ?? cachedFont(k.font), pool: pool, palette: palette, identity: identity) }) ?? shape(k, width: width, generation: g, natural: natural) else { return nil }
        if b.images.isEmpty, !resizing || b.width == .greatestFiniteMagnitude {
            pool.set(b.width == .greatestFiniteMagnitude ? LoomSharedTextBoxes.Key(palette: palette, text: k, width: .greatestFiniteMagnitude) : shared, b)
        }
        return b
    }

    private func highlighted(_ k: TextKey, _ highlights: (text: LoomRichText, plain: TextKey), width: CGFloat, generation g: Int?, theme: LoomTheme, font: LoomFont, pool: LoomSharedTextBoxes?, palette: Int, identity: Int) -> TextBox? {
        guard let result = highlightedBox(k, highlights, width: width, generation: g, theme: theme, font: font, pool: pool, palette: palette, identity: identity) else { return nil }
        if let plain = result.plain { insert(plain, generation: g) }
        return result.box
    }

    private func highlightedBox(_ k: TextKey, _ highlights: (text: LoomRichText, plain: TextKey), width: CGFloat, generation g: Int?, theme: LoomTheme, font: LoomFont, pool: LoomSharedTextBoxes?, palette: Int, identity: Int) -> (box: TextBox, plain: TextBox?)? {
        let runs = highlights.text.runs
        let borders = zip(runs, runs.dropFirst()).filter { $0.color != $1.color }.map(\.1.location)
        guard theme.nativeFont(k.font) == nil, font.fontName.hasPrefix("."), runs.last.map({ NSMaxRange($0.range) }) ?? .max <= 1_024,
              borders.isEmpty || LoomGlyphCaretRules.keepsGlyphs(recoloredAt: borders, in: highlights.text.string) else { return nil }
        let plain = highlights.plain.hashingContentOnce()
        if let pool, let shared = pool.get(LoomSharedTextBoxes.Key(palette: palette, text: plain, width: width)),
           !shared.themed || shared.paletteIdentity == identity {
            guard let box = shared.highlighted(k, highlights.text, font: font, theme: theme) else { return nil }
            return (box, nil)
        }
        if let box = cached(plain, width: width, generation: g) {
            guard let out = box.highlighted(k, highlights.text, font: font, theme: theme) else { return nil }
            return (out, nil)
        }
        guard let box = layout(plain, width: width, generation: g) else { return nil }
        guard let out = box.highlighted(k, highlights.text, font: font, theme: theme) else {
            insert(box, generation: g)
            return nil
        }
        return (out, box)
    }

    private func layoutGroup(_ k: TextKey, existingIdeal: TextBox?, needsIdeal: Bool, widths: [CGFloat], generation g: Int?, state: PrepareState? = nil, reuseBase: TextBox? = nil) -> (ideal: TextBox?, boxes: [TextBox], aborted: Bool, shaped: Int) {
        let (k, hosted) = resolveHost(k, generation: g)
        if let hosted { return (hosted, [], false, 0) }
        guard let (resizing, theme, identity, palette, known, revision) = measurementContext(k.font, generation: g, state: state) else { return (nil, [], true, 0) }
        let pool = k.secret ? nil : sharedBoxes
        var ideal = existingIdeal
        var boxes: [TextBox] = []
        if ideal == nil, needsIdeal, let pool,
           let shared = pool.get(LoomSharedTextBoxes.Key(palette: palette, text: k, width: .greatestFiniteMagnitude)),
           !shared.themed || shared.paletteIdentity == identity {
            ideal = shared
            boxes.append(shared)
        }
        var pending: [CGFloat] = []
        for w in widths {
            if let ideal, ideal.serves(w) { continue }
            if let pool, let shared = pool.get(LoomSharedTextBoxes.Key(palette: palette, text: k, width: w)),
               !shared.themed || shared.paletteIdentity == identity {
                boxes.append(shared)
                continue
            }
            pending.append(w)
        }
        var needShapeIdeal = needsIdeal && ideal == nil
        guard needShapeIdeal || !pending.isEmpty else { return (ideal, boxes, false, 0) }
        let usesNativeFont = theme.nativeFont(k.font) != nil
        let nativeTruncationInk = usesNativeFont && !k.spans.isNull ? k.font.style.flatMap(theme.nativeRichTruncationInk) : nil
        let base = resolveFont(k.font, known: known, theme: theme, generation: g)
        var attrs = base.1
        attrs.apply(k, font: base.0)
        var shapedCount = 0
        defer {
            if state == nil, shapedCount > 0 {
                lock.withLock { layoutCount += shapedCount }
            }
        }
        func publish(_ box: TextBox, for width: CGFloat) {
            boxes.append(box)
            if let pool, box.images.isEmpty, !resizing || box.width == .greatestFiniteMagnitude {
                let keyWidth = box.width == .greatestFiniteMagnitude ? CGFloat.greatestFiniteMagnitude : width
                pool.set(LoomSharedTextBoxes.Key(palette: palette, text: k, width: keyWidth), box)
            }
        }
        if pool != nil, let highlights = k.highlights {
            let canReuseBase = reuseBase.map { $0.key.host == nil && !$0.usesNativeFont && $0.string.isEqual(to: highlights.text.string) && !usesNativeFont && base.0.fontName.hasPrefix(".") && (highlights.text.runs.last.map({ NSMaxRange($0.range) }) ?? .max) <= 1_024 } == true
            if needShapeIdeal {
                if canReuseBase, let reuseBase, reuseBase.width == .greatestFiniteMagnitude,
                   let reused = reuseBase.highlighted(k, highlights.text, font: base.0, theme: theme) {
                    (ideal, needShapeIdeal) = (reused, false)
                    publish(reused, for: .greatestFiniteMagnitude)
                } else if let res = highlightedBox(k, highlights, width: .greatestFiniteMagnitude, generation: g, theme: theme, font: base.0, pool: pool, palette: palette, identity: identity) {
                    (ideal, needShapeIdeal) = (res.box, false)
                    publish(res.box, for: .greatestFiniteMagnitude)
                    if let plain = res.plain { boxes.append(plain) }
                }
            }
            pending.removeAll { w in
                if ideal?.serves(w) == true || boxes.contains(where: { $0.serves(w) }) { return true }
                if canReuseBase, let reuseBase, reuseBase.width == w,
                   let reused = reuseBase.highlighted(k, highlights.text, font: base.0, theme: theme) {
                    publish(reused, for: w)
                    return true
                }
                guard let res = highlightedBox(k, highlights, width: w, generation: g, theme: theme, font: base.0, pool: pool, palette: palette, identity: identity) else { return false }
                publish(res.box, for: w)
                if let plain = res.plain { boxes.append(plain) }
                return true
            }
            guard needShapeIdeal || !pending.isEmpty else { return (ideal, boxes, false, shapedCount) }
        }
        if usesNativeFont, k.lineLimit == 1, k.align == .start, k.truncation != TextKey.clip, !k.text.isEmpty,
           k.font.lineHeightBits == 0, k.spans.isNull, k.markdown.isEmpty, k.firstLineIndent == 0, !k.strike, !k.underline, !k.text.contains(where: \.isNewline) {
            var sourceLine = ideal.flatMap { $0.key.text.utf8.elementsEqual(k.text.utf8) ? $0.lines.first : nil }
            if needShapeIdeal {
                let box = shapeNativeSingleLine(k, width: .greatestFiniteMagnitude, theme: theme, base: base, attrs: attrs, sourceLine: sourceLine)
                shapedCount += 1
                ideal = box
                sourceLine = box.lines.first
                publish(box, for: .greatestFiniteMagnitude)
            }
            for w in pending {
                if let ideal, ideal.serves(w) { continue }
                if boxes.contains(where: { $0.serves(w) }) { continue }
                let box = shapeNativeSingleLine(k, width: w, theme: theme, base: base, attrs: attrs, sourceLine: sourceLine)
                shapedCount += 1
                publish(box, for: w)
            }
            return (ideal, boxes, false, shapedCount)
        }
        if !needShapeIdeal, let natural = ideal {
            var unresolved: [CGFloat] = []
            for w in pending {
                if natural.serves(w) { continue }
                if boxes.contains(where: { $0.serves(w) }) { continue }
                if let truncated = truncateNatural(natural, key: k, width: w, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk) {
                    shapedCount += 1
                    publish(truncated, for: w)
                } else {
                    unresolved.append(w)
                }
            }
            pending = unresolved
            if pending.isEmpty { return (ideal, boxes, false, shapedCount) }
        }
        let earlier = pending.isEmpty ? (known: false, box: nil) : wrappedBefore(k, palette: theme.identity)
        let prepared = preparedLabel(k, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk, keeps: earlier.known, revision: revision)
        var before = earlier.box
        var borrowed: TypesetterCache.Entry?
        defer {
            if prepared.sharesTypesetter, let borrowed {
                lock.withLock { typesetters.put(borrowed) }
            }
        }
        if needShapeIdeal {
            let minPending = pending.min()
            let preferTypesetter = minPending.map { prepared.limit > 1 && prepared.quoteRanges.isEmpty && CGFloat(prepared.string.length) * base.0.pointSize * 0.5 > $0 && !prepared.string.containsNewline } ?? false
            let box = shapePrepared(prepared, width: .greatestFiniteMagnitude, natural: nil, preferTypesetter: preferTypesetter, borrowed: &borrowed, revision: revision)
            shapedCount += 1
            ideal = box
            publish(box, for: .greatestFiniteMagnitude)
        }
        for w in pending {
            if let ideal, ideal.serves(w) { continue }
            if boxes.contains(where: { $0.serves(w) }) { continue }
            if let ideal, let truncated = truncateNatural(ideal, key: k, width: w, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk) {
                shapedCount += 1
                publish(truncated, for: w)
                continue
            }
            let box = shapePrepared(prepared, width: w, natural: ideal, preferTypesetter: false, borrowed: &borrowed, revision: revision, before: before)
            before = box
            shapedCount += 1
            publish(box, for: w)
        }
        return (ideal, boxes, false, shapedCount)
    }

    private func localNaturalBox(_ key: TextKey, palette: Int) -> TextBox? {
        cachedBoxes(key) { $0.first { $0.width == .greatestFiniteMagnitude && $0.paletteIdentity == palette } }
    }

    private struct TypesetterCache {
        struct Entry {
            let label: LoomCoreTextBackend.Label
            let breaker: LoomTypesetter.Breaker
            let start: Int

            init(_ label: LoomCoreTextBackend.Label, from start: Int, paragraphStart: (Int) -> Int) {
                self.label = label
                if start > 0, let tail = label.tailBreaker(at: start, paragraphStart: paragraphStart) {
                    (breaker, self.start) = (tail, start)
                } else {
                    (breaker, self.start) = (label.breaker, 0)
                }
            }
        }

        private final class Prepared {
            let label: PreparedLabel
            let scale: CGFloat

            init(_ label: PreparedLabel, scale: CGFloat) {
                self.label = label
                self.scale = scale
            }
        }

        static let longest = 32_768
        private static let short = 1_024
        private var recent: [LoomCoreTextBackend.Label: Entry] = [:]
        private var older: [LoomCoreTextBackend.Label: Entry] = [:]
        private var recentUnits = 0
        private var long: Entry?
        var streamed: (key: TextKey, rich: LoomRichText, label: LoomCoreTextBackend.Label, theme: Int, scale: CGFloat)?
        private var prepared: [TextKey: Prepared] = [:]
        private var preparedUnits = 0
        private(set) var misses = 0

        func label(_ key: TextKey, theme: Int, scale: CGFloat) -> PreparedLabel? {
            guard let known = prepared[key], known.label.theme.identity == theme, known.scale == scale, known.label.key.hasSameUnits(as: key) else { return nil }
            return known.label
        }

        mutating func keep(_ label: PreparedLabel, scale: CGFloat) {
            guard !label.key.secret, !label.hasImages, label.string.length >= 24, label.string.length <= Self.longest else { return }
            if prepared.count >= 256 || preparedUnits + label.string.length > 32_768 {
                prepared.removeAll(keepingCapacity: true)
                preparedUnits = 0
            }
            if prepared.updateValue(Prepared(label, scale: scale), forKey: label.key) == nil { preparedUnits += label.string.length }
        }

        mutating func take(_ label: LoomCoreTextBackend.Label, from start: Int) -> Entry? {
            if label.length > Self.short {
                if let entry = long, entry.start <= start, entry.label == label {
                    long = nil
                    return entry
                }
            } else if let entry = recent.removeValue(forKey: label) {
                recentUnits -= entry.label.length
                if entry.start <= start { return entry }
            } else if let entry = older.removeValue(forKey: label), entry.start <= start {
                return entry
            }
            misses += 1
            return nil
        }

        mutating func put(_ entry: Entry) {
            let units = entry.label.length
            guard units <= Self.short else {
                long = entry
                return
            }
            if recent.count >= 256 || recentUnits + units > 32_768 {
                older = recent
                recent = [:]
                recentUnits = 0
            }
            if let previous = recent.updateValue(entry, forKey: entry.label) { recentUnits -= previous.label.length }
            recentUnits += units
        }
    }

    private struct KeptLines: LoomFlowBreaking {
        let breaker: LoomTypesetter.Breaker
        let box: TextBox?
        var length: Int { breaker.length }

        func suggestedCount(at start: Int, width: CGFloat) -> Int { breaker.suggestedCount(at: start, width: width) }
        func count(at start: Int, width: CGFloat) -> Int { breaker.count(at: start, width: width) }
        func line(at start: Int, count: Int) -> LoomShapedLine { box?.line(at: start, count: count) ?? breaker.line(at: start, count: count) }

        func rest(at start: Int) -> LoomShapedLine {
            if let source = box?.truncationSource, source.characterRange == NSRange(location: start, length: length - start) { return source }
            return breaker.rest(at: start)
        }
    }

    private struct PreparedLabel {
        let key: TextKey
        let theme: LoomTheme
        let base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)
        let attrs: LoomCoreTextBackend.Style
        let usesNativeFont: Bool
        let nativeTruncationInk: ColorRef?
        let string: LoomCoreTextBackend.Label
        let parsedLinks: [(range: NSRange, target: String)]
        let parsedSpoilers: [NSRange]
        let parsedEmojis: [(range: NSRange, id: String)]
        let parsedImages: [(range: NSRange, image: LoomPixelImage)]
        let backgrounds: [LoomSpanBackground<LoomColor>]
        let inks: [TextInk]
        let backgroundInks: [ColorRef]
        let imageNames: [String]
        let hiddenBackground: Bool
        let quoteRanges: [(range: NSRange, quote: LoomQuote)]
        let strikes: Bool
        let legacyStrikes: [LoomLegacyStrike]
        let usedInks: [Int]?
        let grid: LoomLineGrid
        let limit: Int
        let hasImages: Bool

        var sharesTypesetter: Bool { !key.secret && string.length <= TypesetterCache.longest }
    }

    private static func grid(_ k: TextKey, _ base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)) -> LoomLineGrid {
        LoomLineGrid(font: base.0, height: base.2, spacing: base.3, fixedHeight: k.font.lineHeightBits != 0 ? k.font.lineHeight(pointSize: base.0.pointSize) : nil)
    }

    private func resolveFont(_ spec: FontSpec, known: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat)?, theme: LoomTheme, generation g: Int?) -> (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat) {
        if let f = known { return f }
        let font = theme.font(spec)
        let attrs = LoomCoreTextBackend.Style(font: font)
        let lh = floor(font.lineAscent + font.lineDescent)
        let base = (font, attrs, lh, floor(lh * 0.12))
        lock.withLock { if g == nil || g == generation { fonts[spec] = base } }
        return base
    }

    private func shapeNativeSingleLine(_ k: TextKey, width: CGFloat, theme: LoomTheme,
                                       base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat),
                                       attrs: LoomCoreTextBackend.Style, sourceLine: LoomShapedLine?) -> TextBox {
        let original = sourceLine ?? attrs.label(k.text).breaker.rest(at: 0)
        let (line, truncated, truncationSource) = TextSystem.truncate(original, maxWidth: width, truncation: LoomCoreTextBackend.truncation(k.truncation)) {
            truncationToken(font: base.0, attributes: attrs)
        }
        let size = CGSize(width: ceil(LoomTypesetter.lineWidth(line)), height: base.2 + base.3)
        let x = line.containsRightToLeft ? line.pen(flush: 1, width: size.width) : 0
        let baseline = CGPoint(x: x, y: base.2 - base.3 * 2 + LoomTextBaseline.lift(base.0, lineHeight: base.2, spacing: base.3))
        let box = TextBox(key: k, width: truncated ? width : .greatestFiniteMagnitude, lines: [line],
                          origins: [baseline], size: size, usesNativeFont: true)
        box.lineHeight = base.2
        box.string = k.text as NSString
        box.paletteIdentity = theme.identity
        box.truncated = truncated
        box.truncationSource = truncationSource
        return box
    }

    private func truncateNatural(_ natural: TextBox, key k: TextKey, width: CGFloat, theme: LoomTheme,
                                 base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat),
                                 attrs: LoomCoreTextBackend.Style, usesNativeFont: Bool,
                                 nativeTruncationInk: ColorRef?) -> TextBox? {
        guard width < .greatestFiniteMagnitude, !natural.wrapped, natural.lines.count == 1,
              natural.inkColors == nil, natural.quotes.isEmpty, natural.images.isEmpty, natural.legacyStrikes.isEmpty,
              k.firstLineIndent == 0, k.truncation != TextKey.clip, k.truncation != TextKey.balance,
              (!usesNativeFont || (natural.inks.isEmpty && nativeTruncationInk == nil)),
              !k.spans.isNull || natural.key.text.utf8.elementsEqual(k.text.utf8) else { return nil }
        let limit = k.lineLimit > 0 ? k.lineLimit : (k.truncates ? 1 : Int.max)
        guard limit == 1, let original = natural.lines.first, width >= base.0.pointSize * 2 else { return nil }
        guard LoomTypesetter.lineWidth(original) > width else { return nil }
        guard let line = LoomCoreTextBackend.truncated(original, width: width, k.truncation, token: truncationToken(font: base.0, attributes: attrs)) else { return nil }
        let grid = Self.grid(k, base)
        let lineWidth = LoomTypesetter.lineWidth(line)
        let size = CGSize(width: ceil(min(width, lineWidth)), height: grid.advance)
        let free = size.width - lineWidth, isAside = k.naturalAlignment ? line.containsRightToLeft : k.align != .start
        let x = !isAside ? 0 : k.align == .center ? free / 2 : free
        let box = TextBox(key: k, width: width, lines: [line], origins: [CGPoint(x: x, y: grid.baseline(0))], size: size, usesNativeFont: usesNativeFont)
        box.links = natural.links
        box.spoilers = natural.spoilers
        box.emojis = natural.emojis
        box.imageScale = natural.imageScale
        box.backgrounds = natural.backgrounds
        box.inks = natural.inks
        box.backgroundInks = natural.backgroundInks
        box.imageNames = natural.imageNames
        box.hasStrike = natural.hasStrike
        box.hiddenBackground = natural.hiddenBackground
        box.paletteIdentity = theme.identity
        box.string = natural.string
        box.lineHeight = grid.lineHeight
        box.wrapped = true
        box.truncated = true
        box.truncationSource = original
        box.copyColors(from: natural, theme: theme)
        return box
    }

    private func preparedLabel(_ k: TextKey, theme: LoomTheme,
                               base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat),
                               attrs: LoomCoreTextBackend.Style, usesNativeFont: Bool,
                               nativeTruncationInk: ColorRef?, keeps: Bool, revision: Int) -> PreparedLabel {
        guard keeps else { return prepareLabel(k, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk) }
        let known = lock.withLock { revision == generation ? typesetters.label(k, theme: theme.identity, scale: scale) : nil }
        if let known { return known }
        let label = prepareLabel(k, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk)
        lock.withLock { if revision == generation { typesetters.keep(label, scale: scale) } }
        return label
    }

    private func wrappedBefore(_ k: TextKey, palette: Int) -> (known: Bool, box: TextBox?) {
        cachedBoxes(k) { boxes in
            (boxes.contains { $0.wrapped }, boxes.last { $0.wrapped && $0.paletteIdentity == palette && $0.inkColors == nil && $0.quotes.isEmpty && $0.images.isEmpty })
        }
    }

    private func grownLabel(_ k: TextKey, theme: LoomTheme) -> LoomCoreTextBackend.GrownLabel? {
        let old = lock.withLock { typesetters.streamed }
        guard let old, old.theme == theme.identity, old.scale == scale, case let .list(was) = old.key.spans, case let .list(items) = k.spans, max(was.count, items.count) <= LoomSpans.maxSpans else { return nil }
        var like = old.key
        (like.text, like.spans) = (k.text, k.spans)
        return like == k ? LoomCoreTextBackend.GrownLabel(items, after: was, old.rich, old.label) { TextSystem.spanText($0, markdown: k.markdown, boldInk: k.boldInk, linkWeight: k.linkWeight) } : nil
    }

    private func prepareLabel(_ k: TextKey, theme: LoomTheme,
                              base: (LoomFont, LoomCoreTextBackend.Style, CGFloat, CGFloat),
                              attrs: LoomCoreTextBackend.Style, usesNativeFont: Bool,
                              nativeTruncationInk: ColorRef?) -> PreparedLabel {
        var parsedLinks: [(range: NSRange, target: String)] = []
        var parsedSpoilers: [NSRange] = []
        var parsedEmojis: [(range: NSRange, id: String)] = []
        var parsedImages: [(range: NSRange, image: LoomPixelImage)] = []
        var backgrounds: [LoomSpanBackground<LoomColor>] = []
        var inks: [TextInk] = []
        var backgroundInks: [ColorRef] = []
        var imageNames: [String] = []
        var hiddenBackground = false
        var hasImages = false
        var quoteRanges: [(range: NSRange, quote: LoomQuote)] = []
        var richHasStrike: Bool?
        var richUsedInks: [Int]?
        var string: LoomCoreTextBackend.Label
        if case let .spans(parsed) = k.spans, parsed.isPlain, k.markdown.isEmpty {
            string = attrs.label(parsed.string)
        } else if !k.spans.isNull || k.markdown == LoomRichMarkdown.mode {
            let grown = grownLabel(k, theme: theme)
            let rich = grown?.rich ?? (!k.spans.isNull ? TextSystem.spanText(k.spans, markdown: k.markdown, boldInk: k.boldInk, linkWeight: k.linkWeight) : LoomRichMarkdown.parse(k.text))
            let built = LoomCoreTextBackend.richLabel(rich, k, attrs, base.0, theme: theme, scale: scale, after: grown)
            string = built.label
            if string.length > 1_024, !k.strike, !k.secret, case .list = k.spans, rich.images.isEmpty {
                lock.withLock { typesetters.streamed = (k, rich, string, theme.identity, scale) }
            }
            parsedLinks = rich.links
            parsedSpoilers = rich.spoilers
            parsedEmojis = rich.emojis
            hasImages = !rich.images.isEmpty
            for item in rich.images {
                if let image = theme.images?(item.name) {
                    parsedImages.append((item.range, image))
                    imageNames.append(item.name)
                }
            }
            backgrounds = built.backgrounds
            backgroundInks = built.backgroundInks
            inks = built.inks
            hiddenBackground = built.hiddenBackground
            richHasStrike = built.hasStrike
            richUsedInks = built.usedInks
            quoteRanges = rich.quotes
        } else if !k.markdown.isEmpty, LoomMarkdown.needsParsing(k.text, bold: k.markdown != LoomMarkdown.linksOnly) {
            let md = LoomMarkdown.parse(k.text, bold: k.markdown != LoomMarkdown.linksOnly)
            string = LoomCoreTextBackend.markdown(md, key: k, style: attrs, theme: theme, inks: &inks)
            parsedLinks = md.links
        } else {
            string = attrs.label(k.text)
        }
        let strikes = !inks.isEmpty && (k.strike || (richHasStrike ?? (string.length > 0 && string.hasStrike)))
        var legacyStrikes: [LoomLegacyStrike] = []
        if k.legacyStrike, string.length > 0 {
            (string, legacyStrikes) = string.extractingStrikes(base: base.0)
            richUsedInks = nil
        }
        let limit = k.lineLimit > 0 ? k.lineLimit : (k.truncates ? 1 : Int.max)
        return PreparedLabel(key: k, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont,
                             nativeTruncationInk: nativeTruncationInk, string: string, parsedLinks: parsedLinks,
                             parsedSpoilers: parsedSpoilers, parsedEmojis: parsedEmojis, parsedImages: parsedImages,
                             backgrounds: backgrounds, inks: inks, backgroundInks: backgroundInks,
                             imageNames: imageNames, hiddenBackground: hiddenBackground, quoteRanges: quoteRanges,
                             strikes: strikes, legacyStrikes: legacyStrikes, usedInks: richUsedInks, grid: Self.grid(k, base), limit: limit, hasImages: hasImages)
    }

    private func fill(_ box: TextBox, from prepared: PreparedLabel) {
        box.links = prepared.parsedLinks
        box.spoilers = prepared.parsedSpoilers
        box.emojis = prepared.parsedEmojis
        box.images = prepared.parsedImages
        box.imageScale = prepared.theme.resolvedImageScale(fallback: scale)
        box.backgrounds = prepared.backgrounds
        box.backgroundInks = prepared.backgroundInks
        box.imageNames = prepared.imageNames
        box.hasStrike = prepared.strikes
        box.legacyStrikes = prepared.legacyStrikes
        box.hiddenBackground = prepared.hiddenBackground
        box.paletteIdentity = prepared.theme.identity
        box.string = prepared.string.string as NSString
        box.lineHeight = prepared.grid.lineHeight
    }

    private func shapePrepared(_ prepared: PreparedLabel, width: CGFloat, natural: TextBox?,
                               preferTypesetter: Bool, borrowed: inout TypesetterCache.Entry?,
                               revision: Int, before: TextBox? = nil) -> TextBox {
        let k = prepared.key
        let theme = prepared.theme
        let base = prepared.base
        let attrs = prepared.attrs
        let string = prepared.string
        let indent = LoomFirstLineIndent(k.firstLineIndent, in: width, fromRight: k.indentsFromRight), firstLineIndent = indent.width
        let exceedsWidth = natural.map { !$0.wrapped && k.firstLineIndent == 0 && k.spans.isNull && k.markdown.isEmpty && $0.size.width > ceil(width) } ?? false
        func sharedBreaker(from start: Int = 0, paragraphStart: (Int) -> Int = { _ in 0 }) -> LoomTypesetter.Breaker {
            if let borrowed, borrowed.start <= start { return borrowed.breaker }
            if prepared.sharesTypesetter {
                let entry = lock.withLock { typesetters.take(string, from: start) }
                if let entry {
                    borrowed = entry
                    return entry.breaker
                }
            }
            let entry = TypesetterCache.Entry(string, from: start, paragraphStart: paragraphStart)
            borrowed = entry
            return entry.breaker
        }
        var measuredLine: LoomShapedLine?
        if !exceedsWidth, prepared.quoteRanges.isEmpty, CGFloat(string.length) * base.0.pointSize * 0.12 <= width - firstLineIndent, !string.containsNewline {
            let line: LoomShapedLine
            let reusable = prepared.sharesTypesetter && width == .greatestFiniteMagnitude
            let isLabel = string.length < 32 && k.spans.isNull
            let isHighlighted = !prepared.backgrounds.isEmpty && k.spans.isNull
            if preferTypesetter || CGFloat(string.length) * base.0.pointSize * 0.5 > width - firstLineIndent || (reusable && prepared.limit > 1 && !isLabel && !isHighlighted) {
                line = sharedBreaker().rest(at: 0)
                if prepared.limit == 1 { measuredLine = line }
            } else {
                line = string.line
            }
            let w = LoomTypesetter.lineWidth(line)
            let occupied = w + firstLineIndent
            if occupied <= width {
                let free = ceil(occupied) - occupied
                let trailing = k.align == .end || (k.naturalAlignment && line.containsRightToLeft)
                let x = indent.left + (k.align == .center ? free / 2 : (trailing ? free : 0))
                let cacheWidth = firstLineIndent == k.firstLineIndent ? CGFloat.greatestFiniteMagnitude : width
                let box = TextBox(key: k, width: cacheWidth, lines: [line], origins: [CGPoint(x: x, y: prepared.grid.baseline(0))], size: CGSize(width: ceil(occupied), height: prepared.grid.advance), usesNativeFont: prepared.usesNativeFont)
                box.inks = prepared.inks
                fill(box, from: prepared)
                box.noteColors(string, theme, knownInks: prepared.usedInks)
                return box
            }
        }
        let length = string.length
        lazy var isSingleParagraph = string.isSingleParagraph
        func paragraphStart(at index: Int) -> Int { isSingleParagraph ? 0 : string.paragraphStart(at: index) }
        let reusable = length > 192 && length <= 32_768 && !k.spans.isNull && !k.secret && k.host == nil
            && prepared.limit == Int.max && k.truncation != TextKey.balance && firstLineIndent == 0
            && prepared.quoteRanges.isEmpty && prepared.parsedImages.isEmpty && prepared.parsedEmojis.isEmpty
            && (isSingleParagraph || string.keepsDirection)
        let isLong = length > 1_024
        var previous: WrappedText?
        var fallbackPrevious: WrappedText?
        if reusable {
            lock.lock()
            if revision == generation {
                previous = isLong ? longWraps.at(width) : shortWraps.at(width)
                if isLong { fallbackPrevious = shortWraps.at(width) }
            }
            lock.unlock()
        }
        var flow = LoomTextFlow<LoomShapedLine>(grid: prepared.grid, width: width, indent: indent)
        func reuseLines(from candidate: WrappedText?) -> Bool {
            guard let candidate, candidate.width == width, candidate.palette == theme.identity, candidate.lines.count >= 4 else { return false }
            let count = candidate.keptLines(for: string, paragraphStart: paragraphStart)
            guard count > 0 else { return false }
            flow.reuse(candidate.lines[..<count], widths: candidate.widths, next: candidate.lines[count].characterRange.location)
            return true
        }
        if !reuseLines(from: previous) {
            _ = reuseLines(from: fallbackPrevious)
        }
        let breaker = sharedBreaker(from: flow.start, paragraphStart: paragraphStart)
        let before = prepared.quoteRanges.isEmpty && !prepared.hasImages && before?.string.isEqual(to: string.string) == true ? before : nil
        let mode = LoomCoreTextBackend.truncation(k.truncation)
        let lines: [LoomShapedLine], origins: [CGPoint], size: CGSize, truncated: Bool, truncationSource: LoomShapedLine?
        var quoteBoxes: [TextQuote] = []
        if !prepared.quoteRanges.isEmpty {
            let q = TextSystem.quotedLines(breaker, width: width, limit: prepared.limit, quotes: prepared.quoteRanges, lineHeight: prepared.grid.lineHeight, spacing: prepared.grid.spacing, truncation: Int(k.truncation), attrs: attrs, font: k.font, theme: theme)
            (lines, truncated, truncationSource, quoteBoxes) = (q.lines, q.truncated, q.source, q.boxes)
            size = CGSize(width: ceil(q.width), height: lines.isEmpty ? prepared.grid.advance : q.height)
            origins = quoteBoxes.isEmpty ? LoomTextFlow.aligned(q.lines, q.origins, width: size.width, k.align, natural: k.naturalAlignment) : q.origins
        } else {
            let breakWidth = k.truncation == TextKey.balance && prepared.limit == Int.max ? breaker.balancedWidth(width) : width
            let kept = KeptLines(breaker: breaker, box: before)
            flow.wrap(kept, breakWidth: breakWidth, limit: prepared.limit, clips: k.truncation == TextKey.clip) { start, count, lineWidth in
                let rest: LoomShapedLine
                if start == 0, let measuredLine {
                    rest = measuredLine
                } else if start == 0, exceedsWidth, let natural, let line = natural.lines.first, natural.key.text.utf8.elementsEqual(k.text.utf8) {
                    rest = line
                } else {
                    rest = kept.rest(at: start)
                }
                func token() -> LoomShapedLine {
                    var tokenAttributes = attrs
                    if prepared.usesNativeFont && (!prepared.inks.isEmpty || prepared.nativeTruncationInk != nil) {
                        var inks = prepared.inks
                        let ink: Int
                        if let nativeTruncationInk = prepared.nativeTruncationInk {
                            ink = TextSystem.ink(nativeTruncationInk, "text", &inks)
                        } else {
                            let index = min(length - 1, breaker.clusterEnd(at: start, width: lineWidth))
                            ink = string.truncationInk(near: index)
                        }
                        tokenAttributes.setInk(ink, color: theme.color(inks[ink].ref, default: inks[ink].fallback))
                    }
                    return truncationToken(font: base.0, attributes: tokenAttributes)
                }
                let line = breaker.paragraphEndLine(from: start, maxWidth: lineWidth, truncation: mode, token: token)
                    ?? LoomTypesetter.truncate(rest, maxWidth: lineWidth, truncation: mode, token: token, unfitted: { _ in breaker.line(at: start, count: count) }).line
                return (line, rest)
            }
            flow.align(k.align, natural: k.naturalAlignment)
            (lines, origins, size, truncated, truncationSource) = (flow.lines, flow.origins, flow.size, flow.truncated, flow.truncationSource)
        }
        if reusable {
            lock.lock()
            if revision == generation {
                let wrap = WrappedText(label: string, width: width, palette: theme.identity, lines: lines, widths: flow.widths)
                if isLong { longWraps.keep(wrap) } else { shortWraps.keep(wrap) }
            }
            lock.unlock()
        }
        if let before, width > before.width, k.truncation == 0 || !truncated && k.truncation != TextKey.balance, firstLineIndent == 0, before.shows(lines, at: origins, size: size, truncated: truncated) {
            before.widen(to: width)
            return before
        }
        let box = TextBox(key: k, width: width, lines: lines, origins: origins, size: size, usesNativeFont: prepared.usesNativeFont)
        var finalInks = prepared.inks
        if truncated, prepared.usesNativeFont, let nativeTruncationInk = prepared.nativeTruncationInk {
            _ = TextSystem.ink(nativeTruncationInk, "text", &finalInks)
        }
        box.inks = finalInks
        fill(box, from: prepared)
        box.wrapped = true
        box.truncated = truncated
        box.noteColors(string, theme, knownInks: prepared.usedInks)
        box.truncationSource = truncationSource
        box.quotes = quoteBoxes
        #if (DEBUG || LOOM_BENCH) && os(macOS) && !LOOM_PORTABLE
        box.canReuseWrappedLines = lines.count > 1
        #endif
        return box
    }

    private func shape(_ k: TextKey, width: CGFloat, generation g: Int?, natural: TextBox? = nil) -> TextBox? {
        lock.lock()
        if let g = g, g != generation {
            lock.unlock()
            return nil
        }
        layoutCount += 1
        let theme = current
        let known = fonts[k.font]
        let revision = generation
        lock.unlock()
        let usesNativeFont = theme.nativeFont(k.font) != nil
        let nativeTruncationInk = usesNativeFont && !k.spans.isNull ? k.font.style.flatMap(theme.nativeRichTruncationInk) : nil
        let base = resolveFont(k.font, known: known, theme: theme, generation: g)
        var attrs = base.1
        attrs.apply(k, font: base.0)
        if usesNativeFont, k.lineLimit == 1, k.align == .start, k.truncation != TextKey.clip, !k.text.isEmpty,
           k.font.lineHeightBits == 0, k.spans.isNull, k.markdown.isEmpty, k.firstLineIndent == 0, !k.strike, !k.underline, !k.text.contains(where: \.isNewline) {
            let source = natural ?? (width < .greatestFiniteMagnitude && !k.secret ? localNaturalBox(k, palette: theme.identity) : nil)
            let sourceLine = source.flatMap { $0.key.text.utf8.elementsEqual(k.text.utf8) ? $0.lines.first : nil }
            return shapeNativeSingleLine(k, width: width, theme: theme, base: base, attrs: attrs, sourceLine: sourceLine)
        }
        if let natural, let truncated = truncateNatural(natural, key: k, width: width, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk) {
            return truncated
        }
        let earlier = width < .greatestFiniteMagnitude ? wrappedBefore(k, palette: theme.identity) : (known: false, box: nil)
        let prepared = preparedLabel(k, theme: theme, base: base, attrs: attrs, usesNativeFont: usesNativeFont, nativeTruncationInk: nativeTruncationInk, keeps: earlier.known, revision: revision)
        var borrowed: TypesetterCache.Entry?
        defer {
            if prepared.sharesTypesetter, let borrowed {
                lock.withLock { typesetters.put(borrowed) }
            }
        }
        return shapePrepared(prepared, width: width, natural: natural, preferTypesetter: false, borrowed: &borrowed, revision: revision, before: earlier.box)
    }

    static func hasEmoji(_ s: ElementStyle) -> Bool {
        let spans = s.spans
        return !spans.isNull && LoomSpans.hasEmoji(spans)
    }

    static func hasSpoilers(_ s: ElementStyle) -> Bool {
        if !s.spans.isNull { return LoomSpans.hasSpoiler(s.spans) || (s.markdown == LoomRichMarkdown.mode && s.text.contains("||")) }
        return s.markdown == LoomRichMarkdown.mode && s.text.contains("||")
    }

    public func fieldBaseline(_ element: Element, height: CGFloat) -> CGFloat? {
        guard element.kind == .textField, !LoomFieldStep.takesLines(element),
              let metrics = Self.fieldMetrics(cachedFont(element.effectiveFont)) else { return nil }
        return (height - metrics.height) / 2 + metrics.baseline
    }

    public func firstBaseline(_ element: Element) -> CGFloat? {
        if let c = element.textLayout as? CounterBox { return c.baseline }
        return (element.textLayout as? TextBox)?.origins.first?.y
    }

    static func ink(_ ref: ColorRef?, _ fallback: String, _ inks: inout [TextInk]) -> Int {
        let ink = TextInk(ref: ref, fallback: fallback)
        if let i = inks.firstIndex(of: ink) { return i }
        inks.append(ink)
        return inks.count - 1
    }

    public func textBrokeLines(_ element: Element) -> Bool? {
        guard element.textStamp == element.styleStamp, let box = element.textLayout as? TextBox else { return nil }
        return textBrokeLines(box)
    }

    func textBrokeLines(_ box: TextBox) -> Bool? {
        guard !deferring, !box.checksHostRegistration, box.quotes.isEmpty, box.key.firstLineIndent == 0,
              box.key.truncation != TextKey.balance, box.size.width.rounded(.down) == box.size.width else { return nil }
        return box.truncated || box.lines.count > 1
    }

    public func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
        let width = TextSystem.width(maxWidth)
        if let b = current(element, width: width, maxWidth: maxWidth) { hits += 1; return b.size }
        if !element.style.counter.isEmpty { return counterBox(element).size }
        let (k, hosted) = resolveHost(key(element), reusing: element.textLayout as? TextBox)
        if let hosted {
            attachHost(hosted, to: element)
            return hosted.size
        }
        if deferring, let size = estimate(element, key: k, width: width) { return size }
        return box(element, key: k, width: width).size
    }

    static func key(spans: Value, style s: Style, lineLimit: Int?) -> TextKey {
        var k = TextKey(text: "", font: s.font, lineLimit: lineLimit ?? 0, align: .start, strike: false, underline: false, markdown: s.markdown, spans: spans, truncation: s.truncation)
        k.kern = s.kerning
        return k
    }

    func spanSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
        box(for: TextSystem.key(spans: spans, style: style, lineLimit: lineLimit), width: maxWidth).map { ($0.size, $0.lines.count) }
    }

    func drawnWidth(_ spans: Value, style: Style) -> CGFloat? {
        guard let box = box(for: TextSystem.key(spans: spans, style: style, lineLimit: nil), width: .greatestFiniteMagnitude) else { return nil }
        return box.lines.reduce(0) { widest, line in
            let start = line.characterRange.location
            var end = start
            box.string.getLineStart(nil, end: nil, contentsEnd: &end, for: NSRange(location: start, length: 0))
            let extent = line.glyphExtent(of: NSRange(location: start, length: end - start))
            return max(widest, extent.map { $0.maxX - $0.minX } ?? 0)
        }
    }

    func box(for k: TextKey, width: CGFloat) -> TextBox? {
        let w = TextSystem.width(width)
        if let b = cached(k, width: w) { hits += 1; return b }
        guard let b = layout(k, width: w, generation: nil) else { return nil }
        insert(b, generation: nil)
        return b
    }

    func box(for k: TextKey) -> TextBox {
        if let b = cached(k, width: .greatestFiniteMagnitude) { hits += 1; return b }
        let b = layout(k, width: .greatestFiniteMagnitude, generation: nil) ?? TextBox(key: k, width: .greatestFiniteMagnitude, lines: [], origins: [], size: .zero)
        if !k.secret { insert(b, generation: nil) }
        return b
    }

    public func imageSize(_ element: Element) -> CGSize { element.withStyle { imageSize($0, font: element.effectiveFont, note: element) } }

    func imageSize(_ s: borrowing Style, font f: FontSpec, note element: Element? = nil) -> CGSize {
        let side = f.size ?? theme.fontSizes[f.style ?? "body"]?.0 ?? 16
        if s.width == nil, s.height == nil, !s.image.isEmpty {
            if let images, images.handles(s.image) {
                let imageScale = max(1, theme.resolvedImageScale(fallback: scale)), key = ImageSizeKey(name: s.image, scale: imageScale)
                lock.lock(); let cached = imageSizes[key]; lock.unlock()
                if let cached { return cached }
                if let resolved = images.imageSize(s.image, scale: imageScale) {
                    lock.lock(); if imageSizes.count >= 512 { imageSizes.removeAll(keepingCapacity: true) }; imageSizes[key] = resolved; lock.unlock()
                    return resolved
                }
            } else if let size = TextSystem.themedImageSize(image: s.image, checkmark: s.leafImage.checkmark, theme: theme, scale: scale) {
                if let element { noteThemedImage(element, size: size) }
                return size
            } else if let size = Self.naturalSymbolSize(s, font: f) { return size }
        }
        let w = s.width.flatMap { $0.isFinite ? $0 : nil }, h = s.height.flatMap { $0.isFinite ? $0 : nil }
        return CGSize(width: w ?? h ?? side + 4, height: h ?? w ?? side + 4)
    }

    public func naturalImageSize(_ name: String) -> CGSize? {
        guard !name.isEmpty else { return nil }
        if let images, images.handles(name) { return images.imageSize(name, scale: max(1, theme.resolvedImageScale(fallback: scale))) }
        return TextSystem.themedImageSize(image: name, checkmark: "", theme: theme, scale: scale)
    }

    static func themedImageSize(image: String, checkmark: String, theme: LoomTheme, scale: CGFloat) -> CGSize? {
        guard let img = theme.images?(image) else { return nil }
        let imageScale = theme.resolvedImageScale(fallback: scale)
        if !checkmark.isEmpty, let mark = theme.images?(checkmark) {
            return CGSize(width: CGFloat(max(img.width, mark.width)) / imageScale, height: CGFloat(max(img.height, mark.height)) / imageScale)
        }
        return CGSize(width: CGFloat(img.width) / imageScale, height: CGFloat(img.height) / imageScale)
    }

    public func imagePlaced(_ element: Element) {
        let s = element.style
        guard s.width == nil, s.height == nil, !s.image.isEmpty, images?.handles(s.image) != true,
              let size = TextSystem.themedImageSize(image: s.image, checkmark: s.checkmark, theme: theme, scale: scale) else { return }
        noteThemedImage(element, size: size)
    }

    private func noteThemedImage(_ element: Element, size: CGSize) {
        lock.lock()
        defer { lock.unlock() }
        measuredThemedImages[ObjectIdentifier(element)] = MeasuredThemedImage(element: element, size: size)
        guard measuredThemedImages.count >= themedImagePruneThreshold else { return }
        measuredThemedImages = measuredThemedImages.filter { $0.value.element != nil }
        themedImagePruneThreshold = max(256, measuredThemedImages.count * 2)
    }

    func themedImagesResized(under next: LoomTheme) -> [Element] {
        let measured = lock.withLock { measuredThemedImages }
        guard !measured.isEmpty else { return [] }
        var sizes: [String: CGSize?] = [:]
        var resized: [Element] = []
        for entry in measured.values {
            guard let element = entry.element else { continue }
            let s = element.style
            guard s.width == nil, s.height == nil, !s.image.isEmpty, images?.handles(s.image) != true else { continue }
            let key = s.checkmark.isEmpty ? s.image : s.image + "\n" + s.checkmark
            let size: CGSize?
            if let known = sizes[key] {
                size = known
            } else {
                size = TextSystem.themedImageSize(image: s.image, checkmark: s.checkmark, theme: next, scale: scale)
                sizes[key] = size
            }
            if size != entry.size { resized.append(element) }
        }
        return resized
    }
}

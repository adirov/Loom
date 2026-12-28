import Foundation
import LoomCore

final class FieldTexts {
    enum Key: Hashable {
        case id(String)
        case secret(String)

        var name: String {
            switch self { case let .id(name), let .secret(name): return name }
        }
    }

    private var kept: [Key: String] = [:]
    private var searches: [SearchDraft] = []

    struct SearchDraft {
        weak var element: Element?
        let row: Value?
        var text: String
        var binding = LoomSearchFieldBinding()
    }

    static func key(_ e: Element) -> Key? {
        let s = e.style
        if !s.secretField.isEmpty { return .secret(s.secretField) }
        return s.binding == nil && s.onChange == nil && !s.id.isEmpty ? .id(s.id) : nil
    }

    static func value(_ text: String, for e: Element) -> String {
        e.kind == .codeField ? LoomCodeEntry.sanitized(text, limit: Field.limit(e)) : text
    }

    subscript(key: Key) -> String {
        get { kept[key] ?? "" }
        set { kept[key] = newValue }
    }

    private func source(_ e: Element) -> String { Self.key(e).flatMap { kept[$0] } ?? e.style.text }

    func text(_ e: Element) -> String { search(e)?.text ?? source(e) }

    public func search(_ e: Element) -> SearchDraft? {
        guard e.kind == .searchField, !Field.secret(e) else { return nil }
        return searches.first { $0.element === e }
    }

    func keepSearch(_ field: Field, in runtime: LoomRuntime) {
        guard let e = field.element, e.kind == .searchField, field.ownsInput, !Field.secret(e),
              !field.edit.text.isEmpty || search(e) != nil, LoomFocusTraversal.isVisible(e, in: runtime, forTab: false) else { return }
        var draft = SearchDraft(element: e, row: LoomLazyAnchor.rowKey(above: e, in: runtime), text: field.edit.text)
        _ = draft.binding.edited(field.synced)
        forgetSearch(e)
        searches.append(draft)
    }

    func drafts(in screen: Screen, _ way: (Element) -> [Value]?) -> [Value] {
        guard !kept.isEmpty || !searches.isEmpty else { return [] }
        var drafts: [(place: Value, text: String)] = []
        screen.forEachVisibleField { e in
            if let key = Self.key(e) {
                if !Field.secret(e), let text = kept[key] { drafts.append((.string(key.name), text)) }
            } else if e.style.binding == nil, let text = search(e)?.text, let way = way(e) { drafts.append((.list(way), text)) }
        }
        return drafts.map { .list([$0.place, .string($0.text)]) }
    }

    var holdsSecret: Bool { kept.contains { key, text in if case .secret = key { !text.isEmpty } else { false } } }
    var holdsSearch: Bool { !searches.isEmpty }

    func forgetSearch(_ e: Element) { searches.removeAll { $0.element === e } }

    func syncSearches(in runtime: LoomRuntime) -> [Element] {
        var closed: [Element] = []
        searches = searches.compactMap { held in
            guard let e = held.element, !Field.secret(e), LoomFocusTraversal.isVisible(e, in: runtime, forTab: false),
                  held.row == LoomLazyAnchor.rowKey(above: e, in: runtime) else { return nil }
            guard e.style.binding != nil || Self.key(e) != nil else { return held }
            var draft = held
            let query = source(e), change = draft.binding.received(query, fieldText: draft.text, state: .focus, isResponder: false)
            if change.replaces { draft.text = query }
            guard change.closes else { return draft }
            closed.append(e)
            return nil
        }
        return closed
    }
}

public final class Field {
    public weak var element: Element?
    private let texts: FieldTexts
    private let secretName: String
    var ownsInput: Bool { element?.style.secretField == secretName }
    var editor: LoomFieldEditor {
        didSet {
            let old = oldValue.edit, new = editor.edit
            if spot != nil || token != nil, old.anchor != new.anchor || old.caret != new.caret || !old.text.utf16.elementsEqual(new.text.utf16) { (spot, token) = (nil, nil) }
        }
    }
    private(set) var spot: FieldSpot?
    var token: UInt32?
    var markedKeys: Set<String> = []
    private(set) var synced: String
    var shift = 0.0
    var scroll = 0.0
    var revealed: [CGSize] = []
    var since: Double
    var blinks = true
    #if LOOM_PORTABLE
    var spelling = FieldSpelling()
    #endif

    init(_ element: Element, texts: FieldTexts = FieldTexts(), session: UInt32, since: Double) {
        self.element = element
        secretName = element.style.secretField
        self.texts = texts
        self.since = since
        let draft = texts.search(element)
        synced = draft?.binding.text ?? (KeyEntry.holds(element) ? "" : texts.text(element))
        editor = LoomFieldEditor(text: draft?.text ?? synced, multiline: LoomFieldStep.takesLines(element), limit: Self.limit(element), sessionID: UInt64(session))
        editor.edit.allow = element.style.allow
    }

    static let kinds: Set<NodeKind> = [.textField, .searchField, .tokenField, .codeField, .keyEntry]
    static func takes(_ e: Element) -> Bool { kinds.contains(e.kind) }
    static func takesKeys(_ e: Element) -> Bool { KeyEntry.holds(e) || e.kind == .codeField }
    static func opens(_ e: Element) -> Bool { !e.style.disabled || takesKeys(e) }
    static func secret(_ e: Element) -> Bool { e.style.secure || !e.style.secretField.isEmpty }
    static func limit(_ e: Element) -> Int { e.kind == .codeField ? max(1, e.style.columns) : max(0, e.style.limit) }
    static func multiline(_ e: Element) -> Bool { e.kind == .textField && e.style.lineLimit > 1 }
    static func wraps(_ e: Element, empty: Bool) -> Bool { multiline(e) || empty && wrapsPlaceholder(e) }
    static func wrapsPlaceholder(_ e: Element) -> Bool { e.kind == .textField && e.style.placeholderLines != 1 && !e.style.placeholder.isEmpty }
    static let margin = 5.0
    static func bare(_ e: Element) -> Bool { e.kind == .textField && [nil, .token("clear"), .rgba(0)].contains(e.style.background) }
    static func sides(_ e: Element, _ type: Typesetter) -> (leading: CGFloat, trailing: CGFloat) {
        let hosted = e.kind == .textField && type.hostsTextFields
        let edge = e.kind == .textField && !multiline(e) ? type.textFieldInset + 2 : 10
        return (max(hosted ? 0 : edge, e.style.logicalPadding.leading), hosted ? 8 : edge)
    }

    static func ink(_ e: Element, _ palette: Palette) -> Ink {
        palette.ink(e.effectiveForeground, "text").faded(e.kind == .textField && e.style.disabled ? 0.5 : 1)
    }

    static func prefix(_ e: Element) -> String { affix(e, e.style.prefix) }
    static func suffix(_ e: Element) -> String { affix(e, e.style.suffix) }

    private static func affix(_ e: Element, _ text: String) -> String {
        guard e.kind == .textField, !e.style.secure else { return "" }
        return multiline(e) ? text : LoomSingleLine.flattened(text)
    }

    static func block(_ e: Element, _ type: Typesetter, width: CGFloat, text: String? = nil) -> TextBlock {
        let s = e.style
        var shown = text ?? s.text
        if s.secure { shown = String(repeating: "•", count: shown.count) }
        shown = prefix(e) + shown
        let suffix = shown.isEmpty ? "" : suffix(e), hint = type.palette.ink(s.tint, "secondary")
        let ink = shown.isEmpty ? hint : ink(e, type.palette)
        let label = shown.isEmpty ? TokenList.hint(e) : shown, face = TokenList.face(e, type.palette)
        let wraps = wraps(e, empty: shown.isEmpty)
        let limit = !wraps ? 1 : !shown.isEmpty ? 0 : wrapsPlaceholder(e) ? s.placeholderLines : s.lineLimit
        var spans = [Span(text: label.isEmpty ? "\u{200b}" : label, face: face, ink: ink, kern: s.secure && !shown.isEmpty ? SecretDots(face).kern : 0)]
        if !suffix.isEmpty { spans.append(Span(text: suffix, face: face, ink: hint)) }
        return type.block(Typesetter.Key(spans: spans, width: wraps ? Double(max(1, width)) : .infinity, limit: limit, truncation: wraps ? .end : .clip,
                                         editing: multiline(e) && !shown.isEmpty, inField: e.kind == .textField))
    }

    var edit: LoomTextEdit {
        get { editor.edit }
        set { editor.edit = newValue }
    }

    func keepsKey(_ name: String, modifiers: UInt32) -> Bool {
        if edit.marked != nil { markedKeys.insert(name) }
        else if modifiers & 32 == 0 { markedKeys.remove(name) }
        return markedKeys.contains(name)
    }

    private var hidesWords: Bool { element?.style.secure == true }

    func unit(_ clicks: Int, at offset: Int) -> Range<Int> {
        if hidesWords { return 0..<edit.length }
        guard clicks > 2 else { return edit.dictionaryWord(at: offset) }
        guard edit.multiline else { return 0..<edit.length }
        let range = (edit.text as NSString).paragraphRange(for: NSRange(location: min(offset, edit.length), length: 0))
        return range.location..<NSMaxRange(range)
    }

    func word(from offset: Int, forward: Bool, deleting: Bool) -> Int {
        if hidesWords { return forward ? edit.length : 0 }
        let edge = edit.dictionaryWord(from: offset, forward: forward)
        guard deleting, edit.multiline, LoomSystem.current != .mac, edge != offset else { return edge }
        return LoomFieldCaret.wordDeletionEdge(in: edit.text as NSString, from: offset, to: edge)
    }

    func place(_ spot: FieldSpot, extending: Bool = false) {
        edit.place(spot.offset, extending: extending)
        self.spot = edit.caret == spot.offset ? spot : nil
        token = nil
    }

    func whole(_ spot: FieldSpot) -> FieldSpot { FieldSpot(offset: edit.character(at: spot.offset), line: spot.line, isAtGlyph: spot.isAtGlyph) }

    public var session: UInt32 { UInt32(truncatingIfNeeded: editor.sessionID) }

    func sync() -> Bool {
        guard let element, !KeyEntry.holds(element) else { return false }
        edit.limit = Self.limit(element)
        edit.multiline = LoomFieldStep.takesLines(element)
        edit.allow = element.style.allow
        guard FieldTexts.key(element) != nil || element.style.binding != nil && edit.marked == nil else { return false }
        return sync(text: texts.text(element))
    }

    private func matchesSyncedText(_ text: String) -> Bool {
        if let element, FieldTexts.key(element) != nil {
            return text.utf16.elementsEqual(synced.utf16)
        }
        return text == synced
    }

    func sync(text: String) -> Bool {
        guard !matchesSyncedText(text) else { return false }
        synced = text
        let caret = LoomFieldCaret.location(after: text, replacing: edit.text, caret: edit.selection)
        let changed = editor.reset(text: synced).anyChange
        if changed { edit.place(caret) }
        return changed
    }

    func unsaved() -> String? {
        guard edit.marked == nil || edit.allow.isEmpty && (edit.limit <= 0 || edit.text.count <= edit.limit) else { return nil }
        let text = element?.kind == .searchField ? LoomSearchFieldText.query(edit.text) : edit.text
        guard !matchesSyncedText(text) else { return nil }
        synced = text
        return synced
    }
}

struct SecretDots {
    let diameter: Double
    let kern: Double
    let rise: Double

    init(_ face: Face) {
        let boldness = (face.weight - 400) / 300
        diameter = face.size * (0.426 + 0.065 * boldness)
        kern = face.size * (0.159 + 0.03 * boldness)
        rise = face.size * 0.3525
    }
}

struct FieldSpot {
    var offset: Int
    var line: Int
    var column: Double?
    var isAtGlyph = false
}

struct FieldLayout {
    let block: TextBlock
    let area: CGRect
    let clip: CGRect
    let textWidth: Double
    let left: Double
    let hang: Double
    let top: Double
    let align: Align
    let overflow: Double
    public let search: SearchLayout?
    private let spot: FieldSpot?
    let edit: LoomTextEdit
    private let secure: Bool
    private let wraps: Bool
    private let mirrored: Bool
    let prefix: Int
    private let opening: String
    private let hasSuffix: Bool
    let showsHint: Bool

    init(_ e: Element, _ type: Typesetter, field: Field?, texts: FieldTexts) {
        let sides = Field.sides(e, type), multiline = Field.multiline(e)
        edit = field?.edit ?? LoomTextEdit(texts.text(e))
        opening = Field.prefix(e)
        prefix = opening.utf8.count
        hasSuffix = !Field.suffix(e).isEmpty
        showsHint = edit.text.isEmpty && prefix == 0
        let wrapped = Field.wraps(e, empty: showsHint)
        let plain = CGRect(x: e.rightToLeft ? sides.trailing : sides.leading, y: 0, width: max(0, e.frame.width - sides.leading - sides.trailing), height: e.frame.height)
        let isSearch = e.kind == .searchField || e.kind == .textField && type.alignsTextFieldsByWritingDirection
        mirrored = !multiline && (isSearch && !showsHint ? edit.marked?.lowerBound != 0 && LoomTextDirection.startsRightToLeft(edit.committedText)
            : e.rightToLeft && (e.kind == .searchField || e.kind == .tokenField || e.style.textAlign == .end))
        block = Field.block(e, type, width: plain.width, text: edit.text)
        search = e.kind == .searchField ? SearchLayout(e, block: block, images: type.images, focused: field != nil || texts.search(e) != nil, hasText: !edit.text.isEmpty) : nil
        area = search?.area ?? (e.kind == .tokenField ? type.tokens(e).area(e) : plain)
        overflow = multiline ? max(0, Double(block.size.height - area.height) + Field.margin * 2) : 0
        let rounding = e.kind == .textField ? type.fieldLine(block.layout.face).rounding : 0
        top = multiline ? Field.margin - min(overflow, field?.scroll ?? 0) : Double(area.minY) + Double(area.height - block.size.height - rounding) / 2
        clip = multiline ? area.insetBy(dx: 0, dy: min(CGFloat(Field.margin), area.height / 2)) : area
        spot = field?.spot
        let end = multiline ? 0 : block.x(0, block.end(0))
        hang = showsHint ? 0 : max(0, -end)
        textWidth = max(Double(block.size.width), end) + hang
        left = Double(area.minX) + (mirrored ? max(0, Double(area.width) - textWidth - 1) : 0) - (field?.shift ?? 0)
        align = multiline ? e.style.textAlign : .start
        secure = e.style.secure
        wraps = wrapped
    }

    var sizes: [CGSize] { [area.size, CGSize(width: textWidth, height: Double(block.size.height))] }

    private func byte(_ offset: Int) -> Int { secure ? edit.characters(before: offset) * 3 : prefix + edit.bytes(before: offset) }

    private func offset(byte: Int) -> Int { secure ? edit.offset(character: byte / 3) : edit.offset(byte: byte - prefix) }

    func lead(_ line: Int) -> Double { left + hang + block.lead(line, width: Double(area.width), align: align) }

    private func line(_ offset: Int, _ byte: Int, _ place: FieldSpot? = nil) -> Int {
        if let spot = place ?? spot, spot.offset == offset, spot.line < block.lines, block.start(spot.line) <= byte, byte <= block.end(spot.line) { return spot.line }
        return (0..<block.lines).last { block.start($0) <= byte } ?? 0
    }

    func secrets(_ line: Int) -> Range<Int> {
        let lead = lead(line), start = block.start(line), end = block.end(line)
        let edges = [clip.minX, clip.maxX].map { block.byte(line, Double($0) - lead) / 3 * 3 }
        let first = max(start, min(edges[0], edges[1]) - 3), last = min(end, max(edges[0], edges[1]) + 6)
        return first..<max(first, last)
    }

    var dots: [CGRect] {
        guard secure, !edit.text.isEmpty else { return [] }
        let dots = SecretDots(block.layout.face), size = CGFloat(dots.diameter)
        return (0..<block.lines).flatMap { line -> [CGRect] in
            let y = CGFloat(top + block.baselines[line] - dots.rise) - size / 2
            guard y < clip.maxY, y + size > clip.minY else { return [] }
            let lead = lead(line), shown = secrets(line)
            return stride(from: shown.lowerBound, to: shown.upperBound, by: 3).compactMap { byte in
                let x = lead + (block.x(line, byte) + block.x(line, byte + 3)) / 2
                let dot = CGRect(x: CGFloat(x) - size / 2, y: y, width: size, height: size)
                return dot.intersects(clip) ? dot : nil
            }
        }
    }

    func caret(_ offset: Int, at place: FieldSpot? = nil) -> CGRect {
        let byte = byte(offset)
        let line = line(offset, byte, place)
        let baseline = block.baselines.indices.contains(line) ? block.baselines[line] : 0
        let x = showsHint && (mirrored || align == .end) ? Double(area.maxX) - 1 : lead(line) + along(offset, byte, line, place ?? spot)
        return CGRect(x: !wraps ? x : max(left, min(x, Double(area.maxX) - 1)), y: top + baseline - block.ascent, width: 1, height: block.ascent + block.descent)
    }

    func reach(_ offset: Int) -> ClosedRange<Double> {
        let x = Double(caret(offset).minX) - left
        let edge = offset == 0 && prefix > 0 ? 0 : offset == edit.length && hasSuffix ? block.end(0) : nil
        guard !wraps, !showsHint, let edge else { return x...x }
        let end = lead(0) - left + block.x(0, edge)
        return abs(end - x) + 2 <= Double(area.width) ? min(x, end)...max(x, end) : x...x
    }

    func rects(_ range: Range<Int>) -> [CGRect] {
        guard !range.isEmpty, !edit.text.isEmpty else { return [] }
        return block.rects(byte(range.lowerBound), byte(range.upperBound), lineBreak: { isRightToLeft($0) || lead($0) + block.widths[$0] + 4 > Double(area.maxX) ? -4 : 4 }) { CGPoint(x: lead($0), y: top) }
    }

    func spot(_ p: CGPoint) -> FieldSpot {
        spot(max(0, min(block.lines - 1, Int((Double(p.y) - top) / max(1, block.height)))), x: Double(p.x))
    }

    private func spot(_ line: Int, x: Double) -> FieldSpot {
        guard !edit.text.isEmpty else { return FieldSpot(offset: 0, line: 0) }
        let local = (wraps && isRightToLeft(line) ? min(x, Double(area.maxX)) : x) - lead(line), found = block.byte(line, local)
        let byte = secure ? found : min(found, content(line)?.upperBound ?? found)
        let offset = secure ? offset(byte: byte) : edit.character(at: offset(byte: byte))
        let glyph = FieldSpot(offset: offset, line: line, isAtGlyph: true)
        func distance(_ place: LoomCaretPlaces.Place) -> Double { abs(Double(place.x) - local) }
        guard let places = places(line), let nearest = places.places.min(by: { distance($0) < distance($1) }) else { return glyph }
        guard distance(nearest) + 0.5 < abs(block.x(line, self.byte(offset)) - local) else { return glyph }
        let isNear = places.place(of: offset).map { distance($0) <= distance(nearest) + 0.5 } == true
        return FieldSpot(offset: isNear ? offset : nearest.index, line: line)
    }

    private func covered(_ line: Int, _ x: Double) -> Int? {
        guard block.isTwoWay, !secure, !edit.text.isEmpty, let content = content(line) else { return nil }
        guard content.upperBound - content.lowerBound <= Self.longestSeenLine else { return nil }
        let text = edit.text
        let from = text.utf8.index(text.startIndex, offsetBy: content.lowerBound - prefix)
        var byte = content.lowerBound, offset = from.utf16Offset(in: text)
        for character in text[from...] {
            let next = byte + character.utf8.count
            guard next <= content.upperBound else { break }
            if block.extents(line, byte..<next).contains(where: { x >= $0.lowerBound && x < $0.upperBound }) { return offset }
            byte = next
            offset += character.utf16.count
        }
        return nil
    }

    func character(under p: CGPoint) -> Int {
        let found = spot(p), offset = found.offset, line = found.line
        if let shown = covered(line, Double(p.x) - lead(line)) { return shown }
        guard offset > 0 else { return 0 }
        let before = edit.before(offset), start = byte(before), end = byte(offset)
        guard start >= block.start(line) else { return offset }
        if line + 1 < block.lines, end >= block.start(line + 1) { return before }
        return block.covers(line, start..<end, Double(p.x) - lead(line)) ? before : offset
    }

    func isRightToLeft(at offset: Int) -> Bool { !edit.text.isEmpty && !secure && isRightToLeft(line(offset, byte(offset))) }

    private func isRightToLeft(_ line: Int) -> Bool {
        guard block.lines == 1, block.isTwoWay, !block.isRightToLeft(line) else { return block.isRightToLeft(line) }
        return LoomTextDirection.lines(opening + edit.text, starts: [0]) == [true]
    }

    private static let longestSeenLine = 4096

    private func scalar(before byte: Int) -> Unicode.Scalar? {
        let text = edit.text
        guard byte > prefix, byte <= prefix + text.utf8.count else { return nil }
        return text.unicodeScalars[..<text.utf8.index(text.startIndex, offsetBy: byte - prefix)].last
    }

    private func continues(_ line: Int) -> Bool {
        line + 1 < block.lines && !(scalar(before: block.start(line + 1)).map { Character($0).isNewline } ?? false)
    }

    private func passesOnItsEnd(_ line: Int, _ end: Int) -> Bool { continues(line) && block.start(line + 1) == end }

    private func content(_ line: Int) -> ClosedRange<Int>? {
        let first = max(prefix, block.start(line))
        var last = min(prefix + edit.text.utf8.count, block.end(line))
        if line + 1 < block.lines, !continues(line) {
            while last > first, let scalar = scalar(before: last), Character(scalar).isNewline { last -= scalar.utf8.count }
        }
        return first <= last ? first...last : nil
    }

    private func places(_ line: Int) -> LoomCaretPlaces? {
        guard block.isTwoWay, !secure, !edit.text.isEmpty, let content = content(line) else { return nil }
        var byte = content.lowerBound
        let last = content.upperBound
        guard byte < last, last - byte <= Self.longestSeenLine else { return nil }
        let text = edit.text
        var letters: [LoomCaretPlaces.Letter] = []
        let key = [line, prefix, last]
        if let made = block.caretPlaces[key] { return made }
        let from = text.utf8.index(text.startIndex, offsetBy: byte - prefix), to = text.utf8.index(text.startIndex, offsetBy: last - prefix)
        var offset = from.utf16Offset(in: text)
        for character in text[from..<to] {
            let glyph = block.glyph(line, byte), next = byte + character.utf8.count
            let isLigature = next < last && block.glyph(line, next).start == glyph.start
            let isAlone = glyph.start == byte && glyph.glyphs > 0 && !isLigature
            letters.append(.init(range: offset..<offset + character.utf16.count, leading: CGFloat(!isAlone ? block.x(line, byte) : glyph.backwards ? glyph.right : glyph.left),
                                 trailing: CGFloat(isLigature ? block.x(line, next) : glyph.backwards ? glyph.left : glyph.right), isRightToLeft: glyph.backwards))
            byte = next
            offset += character.utf16.count
        }
        let made = LoomCaretPlaces(letters, isRightToLeft: isRightToLeft(line), isContinued: passesOnItsEnd(line, last))
        block.caretPlaces[key] = made
        return made
    }

    private func isAtGlyph(_ offset: Int, _ line: Int, _ spot: FieldSpot?) -> Bool { spot.map { $0.isAtGlyph && $0.offset == offset && $0.line == line } ?? false }

    private func along(_ offset: Int, _ byte: Int, _ line: Int, _ spot: FieldSpot?) -> Double {
        let seen = isAtGlyph(offset, line, spot) ? nil : places(line)?.place(of: offset)
        return seen.map { Double($0.x) } ?? block.x(line, byte)
    }

    func beside(_ offset: Int, right: Bool) -> FieldSpot? {
        guard block.isTwoWay, !secure, !edit.text.isEmpty else { return nil }
        let byte = byte(offset), line = line(offset, byte)
        if let found = inside(line, offset, byte, right: right) { return found }
        var reached = line
        while let next = following(reached, right: right) {
            if let found = entry(next, right: right) { return found }
            reached = next
        }
        return spot.flatMap { $0.offset == offset ? $0 : nil } ?? FieldSpot(offset: offset, line: line)
    }

    private func inside(_ line: Int, _ offset: Int, _ byte: Int, right: Bool) -> FieldSpot? {
        if let places = places(line) {
            let from = isAtGlyph(offset, line, spot) ? nil : offset, x = CGFloat(along(offset, byte, line, spot))
            return places.stop(besides: from, x: x, right: right).map { FieldSpot(offset: $0.index, line: line) }
        }
        guard let content = content(line), content.upperBound - content.lowerBound > Self.longestSeenLine else { return nil }
        let next = right != isRightToLeft(line) ? edit.after(offset) : edit.before(offset), at = self.byte(next)
        guard next != offset, content.contains(at), at < content.upperBound || !passesOnItsEnd(line, at) else { return nil }
        return FieldSpot(offset: next, line: line)
    }

    private func entry(_ line: Int, right: Bool) -> FieldSpot? {
        if let places = places(line) {
            return (right ? places.stops.first : places.stops.last).map { FieldSpot(offset: $0.index, line: line) }
        }
        guard let content = content(line) else { return nil }
        let first = offset(byte: content.lowerBound), last = offset(byte: content.upperBound)
        let isShared = passesOnItsEnd(line, content.upperBound)
        if first == last { return isShared ? nil : FieldSpot(offset: first, line: line) }
        if right != isRightToLeft(line) { return FieldSpot(offset: first, line: line) }
        return FieldSpot(offset: isShared ? edit.before(last) : last, line: line)
    }

    private func paragraph(_ line: Int) -> ClosedRange<Int> {
        var first = line, last = line
        while first > 0, continues(first - 1) { first -= 1 }
        while continues(last) { last += 1 }
        return first...last
    }

    private func following(_ line: Int, right: Bool) -> Int? {
        let isForward = right != isRightToLeft(line)
        if isForward ? continues(line) : line > 0 && continues(line - 1) { return isForward ? line + 1 : line - 1 }
        let own = paragraph(line)
        let other = right != LoomTextDirection.startsRightToLeft(edit.text) ? own.upperBound + 1 : own.lowerBound - 1
        guard other >= 0, other < block.lines else { return nil }
        let next = paragraph(other)
        return right != isRightToLeft(other) ? next.lowerBound : next.upperBound
    }

    func edge(_ offset: Int, end: Bool) -> FieldSpot {
        guard block.lines > 1 else { return FieldSpot(offset: end ? edit.length : 0, line: 0) }
        let line = line(offset, byte(offset))
        return FieldSpot(offset: self.offset(byte: end ? content(line)?.upperBound ?? block.end(line) : block.start(line)), line: line)
    }

    func step(_ offset: Int, lines: Int) -> FieldSpot {
        let last = max(0, block.lines - 1), line = edit.text.isEmpty ? 0 : line(offset, byte(offset))
        let target = max(0, min(last, line + lines))
        guard target != line else { return FieldSpot(offset: lines < 0 ? 0 : edit.length, line: line) }
        let column = spot.flatMap { $0.offset == offset ? $0.column : nil } ?? Double(caret(offset).minX)
        var found = spot(target, x: column)
        found.column = column
        return found
    }

    var page: Int { LoomTextEdit.linesPerPage(height: Double(area.height) - Field.margin * 2, lineHeight: block.height) }
}

extension Screen {
    public var alignsTextFieldsByWritingDirection: Bool {
        get { type.alignsTextFieldsByWritingDirection }
        set { type.alignsTextFieldsByWritingDirection = newValue }
    }

    public var hostsTextFields: Bool {
        get { type.hostsTextFields }
        set { type.hostsTextFields = newValue }
    }
}

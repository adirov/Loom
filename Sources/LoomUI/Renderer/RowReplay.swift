import CLoomHost
import Foundation
import LoomCore

final class PictureSlot {
    weak var pass: AnyObject?, host: AnyObject?
    static func generation(_ item: Element) -> ObjectIdentifier? {
        guard let slot = item.renderObject as? PictureSlot, slot.pass != nil else { return nil }
        return slot.host.map(ObjectIdentifier.init)
    }
}

final class RowRecording {
    struct Picture {
        let id: UInt32
        let stamp: UInt32
        var tint: UInt32 = 0
        let hosted: (name: String, size: CGSize, mode: String)?
        var isHeld = false
        var isPending = false
    }

    struct Setting: Equatable {
        let place: Affine
        let alpha: Double
        let fade: Double
        let scale: Double
        let palette: Int
        let icons: Int
        let foreground: ColorRef?
        let reducesMotion: Bool
    }

    static let longest = 120
    static let longestRest = 8
    public let element: Element
    var turn = 0
    var fits = true
    var isKnown = true
    var reach: CGRect?
    var animated: [Element] = []
    var changes: [ShownContent] = []

    var setting: Setting?
    var origin = CGPoint.zero
    var last: CGPoint?
    var visible = Area.nowhere
    var isCut = false
    var number: UInt32 = 0
    var record = LoomStretch()
    var age = 0
    var pictures: [Picture] = []
    var media: [(Element, ObjectIdentifier?)] = []
    var notes: [Images.Note] = []
    var emoji: [(pictures: () -> [InlineEmoji.Picture?], shown: [InlineEmoji.Picture?])] = []
    var blocks: [TextBlock] = []
    var wait = 1
    var resumes = 0
    var isUsed = false
    var rest = 0
    var rests = 0

    init(_ element: Element) { self.element = element }
}

extension Painter {
    func startRows() {
        if rowsShown < rows.count { rows = rows.filter { $0.value.turn == turn - 1 } }
        rowsShown = 0
        lively.removeAll(keepingCapacity: true)
        func mark(_ host: Element?) {
            var element = host
            while let e = element {
                guard lively.insert(ObjectIdentifier(e)).inserted else { break }
                element = e.parent
            }
        }
        mark(hoverColored)
        mark(hoverContent)
        mark(selection?.element)
        for layer in layers.values { mark(layer.element) }
        for element in overMedia.values { mark(element) }
        for host in lights.hosts { mark(host) }
    }

    func row(_ e: Element) -> RowRecording? {
        let id = ObjectIdentifier(e), isChanging = animations.isChanging
        guard !isChanging || rows[id] != nil, !animations.displaces(e) else { return nil }
        let known = rows[id].flatMap { $0.element === e && $0.isKnown ? $0 : nil }
        if let known, !e.isRevised || turn < known.rests {
            show(known)
            return known
        }
        guard !isChanging else { return nil }
        let made = RowRecording(e)
        if let known, !known.isUsed {
            made.rest = known.rest
            if known.rests == 0 {
                made.rest = min(RowRecording.longestRest, max(1, known.rest * 2))
                (made.rests, made.fits) = (turn + made.rest, false)
            }
        }
        if made.rests == 0 {
            made.reach = .null
            survey(e, made, at: .zero)
        }
        rows[id] = made
        show(made)
        return made
    }

    private func show(_ row: RowRecording) {
        guard row.turn != turn else { return }
        row.turn = turn
        rowsShown += 1
    }

    func setting(of e: Element, on c: Canvas) -> RowRecording.Setting? {
        guard c.clips.isEmpty, c.blend == nil, c.frame == nil, c.mixing == nil, lively.isEmpty || !lively.contains(ObjectIdentifier(e)) else { return nil }
        let ancestry = ancestry(of: e)
        guard !ancestry.isHovered else { return nil }
        return RowRecording.Setting(place: Affine(a: c.t.a, d: c.t.d), alpha: c.alpha, fade: c.fade, scale: c.scale, palette: type.generation, icons: images.generation, foreground: ancestry.foreground, reducesMotion: reducesMotion)
    }

    private func ancestry(of e: Element) -> (isHovered: Bool, foreground: ColorRef?) {
        guard let parent = e.parent else { return (false, nil) }
        let id = ObjectIdentifier(parent)
        if let ancestry, ancestry.parent == id, ancestry.turn == turn { return (ancestry.isHovered, ancestry.foreground) }
        let isHovered = hoverContent != nil && below(hoverContent, parent), foreground = parent.effectiveForeground
        ancestry = (id, turn, isHovered, foreground)
        return (isHovered, foreground)
    }

    func stands(_ row: RowRecording) -> Bool { row.animated.allSatisfy { stands($0) && !transitions.changes($0) } }

    func isAway(_ row: RowRecording, on c: Canvas, _ visible: Area) -> Bool {
        guard let reach = row.reach else { return false }
        let area = c.t.area(reach.offsetBy(dx: row.element.frame.minX, dy: row.element.frame.minY))
        guard !area.touches(visible, within: 60) else { return false }
        row.isUsed = true
        let isFar = !area.touches(visible, within: 400)
        return row.animated.allSatisfy { !transitions.changes($0) && (stands($0) || isFar && cycles($0)) }
    }

    func replay(_ row: RowRecording, _ setting: RowRecording.Setting, at origin: CGPoint, on c: Canvas, _ visible: Area) -> Bool {
        guard row.setting == setting, row.age < RowRecording.longest, row.number &+ 1 == loom_replay_number(), row.notes.allSatisfy(\.isHeld), !row.blocks.contains(where: \.isOutdated) else { return false }
        let x = Double(origin.x - row.origin.x), y = Double(origin.y - row.origin.y), dx = x * c.scale, dy = y * c.scale
        guard row.visible.moved(x, y) == visible || !row.isCut && row.visible == visible else { return false }
        guard abs(dx - dx.rounded()) < 0.001, abs(dy - dy.rounded()) < 0.001 else { return false }
        for (element, generation) in row.media where PictureSlot.generation(element) != generation { return false }
        for emoji in row.emoji where emoji.pictures() != emoji.shown { return false }
        for picture in row.pictures {
            if let hosted = picture.hosted {
                if picture.id == 0, picture.isPending != images.hostHandles(hosted.name) { return false }
                let shown = images.hosted(hosted.name, hosted.size, mode: hosted.mode)
                if let next = shown?.next { expect(next) }
                guard picture.isHeld || shown?.id ?? 0 == picture.id else { return false }
            }
            guard picture.id == 0 || loom_image_keep(picture.id, picture.tint) == picture.stamp else { return false }
        }
        let record = loom_replay(row.number, row.record.start, row.record.end, Float(dx.rounded() / c.scale), Float(dy.rounded() / c.scale))
        guard record.whole else { return false }
        (row.record, row.number, row.origin, row.visible) = (record, loom_replay_number(), origin, visible)
        row.age += 1
        row.isUsed = true
        row.wait = 1
        replayed += 1
        row.notes.forEach(images.keep)
        row.blocks.forEach(type.keep)
        row.changes.forEach { $0.keep(turn: turn) }
        return true
    }

    func postpone(_ row: RowRecording) {
        (row.setting, row.pictures, row.notes, row.emoji, row.blocks, row.media) = (nil, [], [], [], [], [])
        row.resumes = turn + row.wait
        row.wait = min(32, row.wait * 2)
    }

    func record(_ row: RowRecording, _ setting: RowRecording.Setting, at origin: CGPoint, on c: Canvas, _ visible: Area, _ paint: () -> Void) {
        let before = (spoils, culls)
        (row.setting, row.age, row.pictures, row.emoji, row.media) = (nil, 0, [], [], [])
        recording = row
        images.recorded = []
        type.recorded = []
        loom_record_begin()
        paint()
        row.record = loom_record_end()
        recording = nil
        row.notes = images.recorded ?? []
        images.recorded = nil
        row.blocks = type.recorded ?? []
        type.recorded = nil
        guard row.record.whole, spoils == before.0 else {
            return postpone(row)
        }
        row.setting = setting
        row.origin = origin
        row.visible = visible
        row.isCut = row.record.cut || culls != before.1 || !c.t.area(row.element.frame).isInside(visible)
        row.number = loom_replay_number()
    }

    func spoil() { if recording != nil { spoils &+= 1 } }

    func cull() { if recording != nil { culls &+= 1 } }

    func recordPicture(_ id: UInt32, tint: Ink? = nil, hosted: (name: String, size: CGSize, mode: String)? = nil, isHeld: Bool = false) {
        guard let recording else { return }
        let tint = tint?.packed ?? 0, stamp = loom_image_keep(id, tint)
        if stamp == 0 { spoil() }
        recording.pictures.append(RowRecording.Picture(id: id, stamp: stamp, tint: tint, hosted: hosted, isHeld: isHeld))
    }

    func recorded(_ id: UInt32) -> UInt32 {
        recordPicture(id)
        return id
    }

    private func survey(_ e: Element, _ row: RowRecording, at origin: CGPoint) {
        e.acceptRevision()
        if e !== row.element, !rows.isEmpty { rows[ObjectIdentifier(e)] = nil }
        let look = look(e)
        if look.skipped {
            if look.cuts { row.fits = false }
            return
        }
        if let pose = transitions.pose(e), pose.opacity <= 0.001 {
            (row.fits, row.isKnown, row.reach) = (false, false, nil)
            return
        }
        let children = e.children
        if row.fits { row.fits = look.repeats && look.children == nil && Self.repeats(e.kind) && e.renderObject === look && (children.isEmpty || showsAll(e)) }
        if let changes = look.changes { row.changes.append(changes) }
        if !animations.leaves(e) || transitions.changes(e) { row.animated.append(e) }
        if let reach = row.reach {
            let isBound = look.isPlain && look.children == nil && !e.rightToLeft && !e.kind.isScroll && e.kind != .hscroll && Self.staysNear(look.shadow?.plan) && e.style.replicate == .null && !animations.matches(e)
            row.reach = isBound ? e.kind.isTransparent ? reach : reach.union(CGRect(origin: origin, size: e.frame.size)) : nil
        }
        guard row.fits || row.reach != nil else { return }
        for child in children {
            survey(child, row, at: child.kind.isTransparent ? origin : CGPoint(x: origin.x + child.frame.minX, y: origin.y + child.frame.minY))
        }
    }

    private static func staysNear(_ shadow: LoomShadowPlan?) -> Bool {
        guard let shadow else { return true }
        return shadow.radius + max(abs(shadow.offset.width), abs(shadow.offset.height)) <= 40
    }

    private static func repeats(_ kind: NodeKind) -> Bool {
        switch kind {
        case .vstack, .hstack, .zstack, .text, .image, .spacer, .divider, .button, .list, .grid, .conditional, .forEach, .rect, .circle, .group, .wrap, .media, .bind: return true
        default: return false
        }
    }
}

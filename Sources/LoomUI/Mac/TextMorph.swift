import CLoomBridge
import Foundation
import LoomCore

final class TextMorph {
    static var maxGlyphs: Int { LoomTextMorph.maxLetters }
    static let timing = LoomCurve.timingFunction(TextMorphTiming.easeTiming)
    static let easeOut = CAMediaTimingFunction(name: .easeOut)

    let container: CALayer
    let target: UInt64
    let size: CGSize
    let total: Double
    let counts: Counts
    let drawn: Drawn?
    private(set) var ended = false

    #if DEBUG
    static var live = 0
    #endif

    struct Counts: Equatable {
        let moved: Int
        let removed: Int
        let inserted: Int
        let lines: Int
    }

    struct Side {
        let box: TextBox
        let color: CGColor
        let bounds: CGRect
        let inset: Insets
        let align: Align

        var at: CGPoint { TextLayer.origin(box, bounds: bounds, inset: inset, align: align) }
        var isHosted: Bool { box.key.host != nil }

        func matchesLines(of other: Side) -> Bool {
            !box.truncated && !other.box.truncated && CFEqual(color, other.color) && box.key.font == other.box.key.font
        }

        func atlas(scale: CGFloat, space: CGColorSpace, limit: Int, range: NSRange? = nil) -> LoomGlyphAtlas.BuildResult {
            LoomGlyphAtlas.makeResult(box: box, color: color, bounds: bounds, scale: scale, inset: inset, align: align, space: space, limit: limit, range: range)
        }

        func image(scale: CGFloat, space: CGColorSpace) -> CGImage? {
            TextRasterizer.draw(box, color: color, size: bounds.size, scale: scale, inset: inset, align: align, space: space)
        }

        func lines(ranged: Bool) -> [LoomTextMorphLine] {
            let at = at
            return zip(box.lines, box.origins).map { line, origin in
                let range = ranged ? line.characterRange : NSRange(), metrics = line.metrics
                return LoomTextMorphLine(start: range.location, end: NSMaxRange(range), x: at.x + origin.x, baseline: at.y + origin.y,
                                         ascent: metrics.ascent, descent: metrics.descent, mixed: !line.runsLeftToRight)
            }
        }
    }

    struct Drawn {
        let side: Side
        let ink: Int
        let atlas: LoomGlyphAtlas
        let scale: CGFloat
        let space: CGColorSpace

        func matches(_ other: Side, scale: CGFloat, space: CGColorSpace) -> Bool {
            side.box === other.box && ink == other.box.inkVersion && other.box.key.host == nil && side.bounds == other.bounds && side.inset == other.inset && side.align == other.align
                && self.scale == scale && self.space === space && CFEqual(side.color, other.color)
        }
    }

    private init(container: CALayer, target: UInt64, size: CGSize, total: Double, counts: Counts, drawn: Drawn? = nil) {
        self.container = container
        self.target = target
        self.size = size
        self.total = total
        self.counts = counts
        self.drawn = drawn
        #if DEBUG
        TextMorph.live += 1
        #endif
    }

    deinit {
        #if DEBUG
        TextMorph.live -= 1
        #endif
    }

    static func make(from old: Side, to new: Side, shift: CGPoint, scale: CGFloat, space: CGColorSpace, curve: LoomCurve?, drawn: Drawn? = nil) -> TextMorph? {
        let build = Build(old: old, new: new, shift: shift, scale: scale, space: space, curve: curve)
        return build.letters(drawn) ?? build.window() ?? build.bands()
    }

    static func clips(of glyphs: [TextMorphGlyph], shift: CGPoint) -> [CGRect] {
        Dictionary(grouping: glyphs, by: \.line).sorted { $0.key < $1.key }.map { line in
            line.value.reduce(CGRect.null) { $0.union($1.frame) }.offsetBy(dx: shift.x, dy: shift.y).insetBy(dx: -2, dy: -4)
        }
    }

    static func clipped(_ rect: CGRect, to clips: [CGRect]) -> [CGRect] {
        clips.compactMap { clip in
            let hit = rect.intersection(clip)
            return !hit.isNull && hit.width > 0.1 && hit.height > 0.1 ? hit : nil
        }
    }

    private final class Build {
        let old: Side
        let new: Side
        let shift: CGPoint
        let scale: CGFloat
        let space: CGColorSpace
        let curve: LoomCurve?
        private let units: [UInt16]
        private lazy var keepsLines = old.matchesLines(of: new)
        private lazy var oldLines = old.lines(ranged: keepsLines)
        private lazy var lines = oldLines + new.lines(ranged: keepsLines)
        private lazy var size = LoomTextMorphSize(old_units: old.box.string.length, new_units: new.box.string.length, old_lines: oldLines.count, new_lines: lines.count - oldLines.count, keeps_lines: keepsLines)
        private lazy var edit = loom_text_morph_edit(units, units.count, lines, lines.count, size)

        init(old: Side, new: Side, shift: CGPoint, scale: CGFloat, space: CGColorSpace, curve: LoomCurve?) {
            (self.old, self.new, self.shift, self.scale, self.space, self.curve) = (old, new, shift, scale, space, curve)
            units = Array((old.box.string as String).utf16) + Array((new.box.string as String).utf16)
        }

        private var lineCount: Int { max(old.box.lines.count, new.box.lines.count) }

        func letters(_ drawn: Drawn?) -> TextMorph? {
            func count(_ box: TextBox) -> Int { box.lines.reduce(0) { $0 + $1.glyphCount } }
            guard LoomGlyphAtlas.supports(old.box), LoomGlyphAtlas.supports(new.box), count(old.box) + count(new.box) <= maxGlyphs + maxGlyphs / 2 else { return nil }
            let kept = drawn.flatMap { $0.matches(old, scale: scale, space: space) ? $0.atlas : nil }
            guard case .atlas(let a) = kept.map(LoomGlyphAtlas.BuildResult.atlas) ?? old.atlas(scale: scale, space: space, limit: maxGlyphs),
                  case .atlas(let b) = new.atlas(scale: scale, space: space, limit: maxGlyphs - a.glyphs.count),
                  let motion = motion(0, a.glyphs, b.glyphs) else { return nil }
            let stage = Stage(self, motion)
            stage.show(a, b)
            for side in [old, new] where side.isHosted { stage.fill(side, nil) }
            return stage.morph(lines: lineCount, drawn: Drawn(side: new, ink: new.box.inkVersion, atlas: b, scale: scale, space: space))
        }

        func window() -> TextMorph? {
            guard keepsLines else { return nil }
            let redrawn = edit.redrawn, a = NSRange(redrawn.old_start..<redrawn.old_end), b = NSRange(redrawn.new_start..<redrawn.new_end)
            guard LoomGlyphAtlas.supports(old.box), LoomGlyphAtlas.supports(new.box), a.length + b.length <= maxGlyphs * 3,
                  let before = atlas(old, a, limit: maxGlyphs), let after = atlas(new, b, limit: maxGlyphs - (before.atlas?.glyphs.count ?? 0)),
                  let image = new.image(scale: scale, space: space), let slices = slices(raster(new, image), raster(new, image), bands: false) else { return nil }
            let kept = slices.filter { $0.place == 0 }, left = before.atlas?.glyphs ?? []
            guard let motion = motion(1, left, after.atlas?.glyphs ?? [], kept) else { return nil }
            let stage = Stage(self, motion)
            stage.show(before.atlas, after.atlas, kept: kept, of: image)
            if old.isHosted { stage.fill(old, TextMorph.clips(of: left, shift: shift)) }
            if new.isHosted { stage.fill(new, slices.filter { $0.place == 1 }.map(\.frame.rect)) }
            return stage.morph(lines: lineCount)
        }

        func bands() -> TextMorph? {
            guard [old.box, new.box].allSatisfy({ $0.emojis.isEmpty && $0.spoilers.isEmpty && !$0.lines.isEmpty && $0.origins.count >= $0.lines.count }),
                  let b = new.image(scale: scale, space: space) else { return nil }
            let isKept = edit.lines.old_start == edit.lines.old_end, a = isKept ? nil : old.image(scale: scale, space: space)
            guard isKept || a != nil, let slices = slices(raster(old, a ?? b), raster(new, b), bands: true) else { return nil }
            let kept = slices.filter { $0.place == 0 }, leaving = slices.filter { $0.place == 2 }, entering = slices.filter { $0.place == 3 }
            guard let motion = motion(2, [], [], kept, bands: (leaving.count, entering.count)) else { return nil }
            let stage = Stage(self, motion)
            for track in motion.tracks {
                let slice = track.kept ? kept[track.index] : track.role == 0 ? leaving[track.index] : entering[track.index]
                if let image = track.role == 0 ? a : b { stage.show(track, image, slice.contents.rect, slice.frame.rect) }
            }
            let isPartial = edit.lines.old_start > 0 || edit.lines.old_end < size.old_lines
            return stage.morph(lines: isPartial ? lineCount : max(leaving.count, entering.count))
        }

        private func atlas(_ side: Side, _ range: NSRange, limit: Int) -> (atlas: LoomGlyphAtlas?, Void)? {
            guard range.length > 0 else { return (nil, ()) }
            switch side.atlas(scale: scale, space: space, limit: limit, range: range) {
            case .atlas(let built): return (built, ())
            case .empty: return (nil, ())
            case .failed: return nil
            }
        }

        private func raster(_ side: Side, _ image: CGImage) -> LoomTextMorphRaster {
            LoomTextMorphRaster(width: image.width, height: image.height, scale: max(1, scale), outset_x: side.box.outset.width, outset_y: side.box.outset.height)
        }

        private func slices(_ a: LoomTextMorphRaster, _ b: LoomTextMorphRaster, bands: Bool) -> [LoomTextMorphSlice]? {
            var carets = [Double](repeating: 0, count: units.count + lines.count)
            if !bands, !edit.whole {
                for (side, changed, start) in [(old, edit.lines.old_start..<edit.lines.old_end, 0), (new, edit.lines.new_start..<edit.lines.new_end, size.old_units + size.old_lines)] {
                    for index in changed {
                        let line = side.box.lines[index], range = line.characterRange
                        for unit in range.location...NSMaxRange(range) { carets[start + index + unit] = line.caret(at: unit).primary }
                    }
                }
            }
            var slices = [LoomTextMorphSlice](repeating: LoomTextMorphSlice(), count: size.new_lines * 2 + maxGlyphs + LoomTextMorph.maxBands * 2)
            let count = loom_text_morph_slices(units, units.count, lines, lines.count, carets, carets.count, size, a, b, shift.x, shift.y, bands, &slices, slices.count)
            return count < 0 ? nil : Array(slices.prefix(count))
        }

        private func motion(_ mode: UInt32, _ a: [TextMorphGlyph], _ b: [TextMorphGlyph], _ kept: [LoomTextMorphSlice] = [], bands: (old: Int, new: Int)? = nil) -> Motion? {
            let letters = (a + b).map {
                LoomTextMorphLetter(unit: $0.location, line: $0.line, x: $0.ink.x, y: $0.ink.y, width: $0.frame.width, height: $0.frame.height, style: Int64($0.style))
            }
            var springs = false
            if case .spring = curve?.kind { springs = true }
            let counts = bands ?? (a.count, b.count), from = kept.flatMap { [$0.x, $0.y] }
            let change = LoomTextMorphChange(old_units: old.box.string.length, new_units: new.box.string.length, old_letters: counts.old, new_letters: counts.new, window: mode == 1 ? edit.redrawn : LoomTextWindow(), mode: mode,
                                             x: shift.x, y: shift.y, duration: curve?.duration ?? 0, delay: curve?.delay ?? 0,
                                             recolors: mode == 0 && !CFEqual(old.color, new.color), curved: curve != nil, springs: springs)
            var tracks = [LoomTextMorphTrack](repeating: LoomTextMorphTrack(), count: counts.old * 2 + counts.new + kept.count)
            let timing = loom_text_morph_tracks(units, units.count, letters, letters.count, from, from.count, change, &tracks, tracks.count)
            return timing.total > 0 ? Motion(tracks: Array(tracks.prefix(timing.count)), timing: timing) : nil
        }
    }

    private struct Motion {
        let tracks: [LoomTextMorphTrack]
        let timing: LoomTextMorphTiming

        func end(_ role: UInt32) -> Double? { tracks.lazy.filter { $0.role == role }.map { $0.fade_delay + $0.fade }.max() }
    }

    private struct Stage {
        let build: Build
        let motion: Motion
        let container = LetterLayer()
        private let outgoing = LetterLayer(), moving = LetterLayer(), incoming = LetterLayer()

        init(_ build: Build, _ motion: Motion) {
            self.build = build
            self.motion = motion
            container.frame = build.new.bounds
            container.contentsScale = max(1, build.scale)
            for l in [outgoing, moving, incoming] {
                l.frame = container.bounds
                container.addSublayer(l)
            }
        }

        func morph(lines: Int, drawn: Drawn? = nil) -> TextMorph {
            let tracks = motion.tracks
            let counts = Counts(moved: tracks.count { $0.role == 2 && (!$0.kept || $0.from.x != 0 || $0.from.y != 0) },
                                removed: tracks.count { $0.role == 0 }, inserted: tracks.count { $0.role == 3 }, lines: lines)
            return TextMorph(container: container, target: build.new.box.serial, size: build.new.bounds.size, total: motion.timing.total, counts: counts, drawn: drawn)
        }

        func show(_ a: LoomGlyphAtlas?, _ b: LoomGlyphAtlas?, kept: [LoomTextMorphSlice] = [], of image: CGImage? = nil) {
            for track in motion.tracks {
                if track.kept {
                    if let image { show(track, image, kept[track.index].contents.rect, kept[track.index].frame.rect) }
                } else if let atlas = track.role < 2 ? a : b {
                    show(track, atlas.image, atlas.glyphs[track.index].cell, atlas.glyphs[track.index].frame)
                }
            }
            if let end = motion.end(0) ?? (build.old.isHosted ? motion.timing.fade_out : nil) { blur(outgoing, from: 0, to: 2.5, duration: end) }
            if let end = motion.end(3) { blur(incoming, from: 3, to: 0, duration: end) }
        }

        func show(_ track: LoomTextMorphTrack, _ image: CGImage, _ contents: CGRect, _ frame: CGRect) {
            let l = LetterLayer()
            l.contents = image
            l.contentsScale = container.contentsScale
            l.contentsRect = contents
            l.frame = frame
            (track.role == 0 ? outgoing : track.role == 3 ? incoming : moving).addSublayer(l)
            let rest = l.position, from = CGPoint(x: rest.x + track.from.x, y: rest.y + track.from.y), to = CGPoint(x: rest.x + track.to.x, y: rest.y + track.to.y)
            func travel(_ key: String, _ from: Any, _ to: Any) -> CAAnimation {
                if !track.eases, let curve = build.curve { return curve.animation(keyPath: key, from: from, to: to) }
                return delayed(CABasicAnimation(key, from: from, to: to, seconds: track.travel, curve: timing), track.travel_delay)
            }
            if from != to {
                l.position = to
                l.add(travel("position", NSValue(point: from), NSValue(point: to)), forKey: "morph.position")
            }
            if track.from.scale != track.to.scale {
                let small = CATransform3DMakeScale(track.from.scale, track.from.scale, 1), full = CATransform3DMakeScale(track.to.scale, track.to.scale, 1)
                l.transform = full
                l.add(travel("transform", NSValue(caTransform3D: small), NSValue(caTransform3D: full)), forKey: "morph.transform")
            }
            if track.from.opacity != track.to.opacity {
                fade(l, from: Float(track.from.opacity), to: Float(track.to.opacity), duration: track.fade, delay: track.fade_delay)
            }
        }

        func fill(_ side: Side, _ clips: [CGRect]?) {
            let leaving = side.box === build.old.box, parent = leaving ? outgoing : incoming, at = side.at
            for (fills, isBehind) in [(side.box.backgroundFills, true), (side.box.fills, false)] {
                var place: UInt32 = 0
                for fill in fills {
                    let rect = fill.rect.offsetBy(dx: at.x + (leaving ? build.shift.x : 0), dy: at.y + (leaving ? build.shift.y : 0))
                    for piece in clips.map({ TextMorph.clipped(rect, to: $0) }) ?? [rect] {
                        let l = LetterLayer()
                        l.frame = piece
                        l.backgroundColor = fill.color
                        if isBehind { parent.insertSublayer(l, at: place) } else { parent.addSublayer(l) }
                        place += 1
                        fade(l, from: leaving ? 1 : 0, to: leaving ? 0 : 1, duration: leaving ? motion.timing.fade_out : motion.timing.fade_in, delay: leaving ? 0 : motion.timing.lead)
                    }
                }
            }
        }

        private func delayed(_ a: CABasicAnimation, _ delay: Double) -> CAAnimation {
            guard delay > 0 else { return a }
            a.beginTime = delay
            a.fillMode = .backwards
            let group = CAAnimationGroup()
            group.animations = [a]
            group.duration = delay + a.duration
            return group
        }

        private func fade(_ l: CALayer, from: Float, to: Float, duration: Double, delay: Double) {
            l.opacity = to
            l.add(delayed(CABasicAnimation("opacity", from: from, to: to, seconds: duration, curve: easeOut), delay), forKey: "morph.opacity")
        }

        private func blur(_ l: CALayer, from: CGFloat, to: CGFloat, duration: Double) {
            l.filters = [LoomBlur.filter(to)]
            l.add(LoomBlur.basic(from: from, to: to, duration: duration, timing: easeOut), forKey: LoomBlur.animationKey)
        }
    }

    func run(in layer: CALayer, _ done: @escaping () -> Void) {
        container.opacity = 0
        container.masksToBounds = true
        layer.addSublayer(container)
        let clock = CABasicAnimation("opacity", from: 1, to: 1, seconds: total)
        container.add(clock, forKey: "morph.clock")
        guard SnapshotReplay.time == nil else { return SnapshotReplay.queue.schedule(after: total, done) }
        LoomFrameCommit.afterAnimations(on: container, keys: ["morph.clock"], done)
    }

    func reveal(from height: CGFloat, curve: LoomCurve?) {
        guard abs(height - size.height) > 0.5 else { return }
        let slack: CGFloat = 8, reveal = CALayer()
        reveal.backgroundColor = CGColor(gray: 0, alpha: 1)
        reveal.anchorPoint = .zero
        reveal.frame = CGRect(x: -size.width, y: -slack, width: size.width * 3, height: size.height + slack)
        let from = NSValue(rect: CGRect(x: 0, y: 0, width: size.width * 3, height: height + slack)), to = NSValue(rect: reveal.bounds)
        reveal.add(curve?.animation(keyPath: "bounds", from: from, to: to) ?? CABasicAnimation("bounds", from: from, to: to, seconds: 0.2, curve: .init(name: .easeOut)), forKey: "bounds")
        container.mask = reveal
    }

    func finish() {
        guard !ended else { return }
        ended = true
        container.retireFromSuperlayer()
    }
}

final class LoomMorphingText: LoomInlineEmoji {
    private static let restKey = "morph.rest"
    private static let clear = CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra)?.makeImage()
    private(set) var shown: (side: TextMorph.Side, position: CGPoint)?
    private weak var layer: CALayer?
    private(set) var morph: TextMorph?

    func show(_ side: TextMorph.Side, in layer: CALayer, scale: CGFloat, space: CGColorSpace, curve: LoomCurve?, morphs: Bool, slides: Bool, plain: Bool) {
        let old = shown, place = layer.presentation()?.position ?? shown?.position ?? layer.position
        self.layer = layer
        shown = (side, layer.position)
        guard let old, old.side.box.string != side.box.string else {
            if let morph, morphs, plain, isEmpty, covers.isEmpty, morph.target == side.box.serial, morph.size == side.bounds.size {
                rest(layer, morph)
            } else {
                end()
            }
            return
        }
        let drawn = morph?.drawn
        end()
        guard morphs else { return }
        let by = CGPoint(x: place.x - layer.position.x, y: place.y - layer.position.y), near = max(old.side.bounds.width, side.bounds.width)
        let shift = slides || abs(by.x) > near || abs(by.y) > max(old.side.bounds.height, side.bounds.height) ? .zero : by
        guard plain, isEmpty, covers.isEmpty, !TextLayer.reducesMotion(), layer.superlayer != nil, !old.side.bounds.isEmpty, !side.bounds.isEmpty,
              let next = TextMorph.make(from: old.side, to: side, shift: shift, scale: scale, space: space, curve: curve, drawn: drawn) else {
            if let swap = LoomContentTransition.text("textMorph", from: old.side.box.string as String, to: side.box.string as String, reducesMotion: TextLayer.reducesMotion()) {
                layer.add(CATransition(swap), forKey: kCATransition)
            }
            return
        }
        morph = next
        next.reveal(from: old.side.bounds.height, curve: curve)
        next.run(in: layer) { [weak self, weak next] in
            if let self, let next, self.morph === next { self.end() }
        }
        rest(layer, next)
    }

    private func rest(_ layer: CALayer, _ morph: TextMorph) {
        guard let left = LoomFrameCommit.timeLeft(on: morph.container, keys: ["morph.clock"]) ?? (layer.animation(forKey: Self.restKey) == nil ? morph.total : nil) else { return }
        if layer.animation(forKey: Self.restKey) == nil {
            layer.add(CABasicAnimation("contents", from: Self.clear, to: Self.clear, seconds: left), forKey: Self.restKey)
        }
        for ink in layer.sublayers ?? [] where ink !== morph.container && ink.animation(forKey: Self.restKey) == nil {
            ink.add(CABasicAnimation("opacity", from: 0, to: 0, seconds: left), forKey: Self.restKey)
        }
    }

    func end() {
        guard let morph else { return }
        self.morph = nil
        LoomLayerTransaction.still {
            morph.finish()
            layer?.removeAnimation(forKey: Self.restKey)
            layer?.sublayers?.forEach { $0.removeAnimation(forKey: Self.restKey) }
        }
    }

    override func removeAll() {
        end()
        shown = nil
        super.removeAll()
    }
}

extension LoomView {
    public func textMorph(_ element: Element) -> (moved: Int, removed: Int, inserted: Int, lines: Int, duration: Double)? {
        guard let morph = rustPage?.textMorph(of: element), !morph.ended else { return nil }
        return (morph.counts.moved, morph.counts.removed, morph.counts.inserted, morph.counts.lines, morph.total)
    }
}

private extension LoomPaintBounds {
    var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

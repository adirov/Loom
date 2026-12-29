import Foundation
import LoomCore

typealias WallpaperMotion = LoomWallpaperMotion

extension LoomWallpaperMotion {
    func picture(_ wallpaper: Wallpaper, in frame: CGSize, at time: Double, reducesMotion: Bool = false) -> (picture: Picture, moving: Bool)? {
        picture(colors: wallpaper.colors, phase: wallpaper.phase, duration: wallpaper.duration, in: frame, at: time, reducesMotion: reducesMotion)
    }

    func picture(_ wallpaper: Wallpaper, in frame: CGSize, at time: Double, reducesMotion: Bool = false, cache: inout [PictureKey: Picture], cachesStill: Bool = true) -> (picture: Picture, moving: Bool)? {
        picture(colors: wallpaper.colors, phase: wallpaper.phase, duration: wallpaper.duration, in: frame, at: time, reducesMotion: reducesMotion, cache: &cache, cachesStill: cachesStill)
    }
}

struct Wallpaper {
    let inks: [Ink]
    let phase: Int
    let duration: Double
    let rotation: CGFloat
    let canvas: Value?
    let pattern: WallpaperPattern?

    init?(_ value: Value, _ palette: Palette, maxDuration: Double = LoomMotionLimits.trusted.duration) {
        guard case let .record(g) = value, let plan = LoomWallpaperPlan(g, isDark: palette.isDark, maxDuration: maxDuration, theme: palette.wallpaper) else { return nil }
        inks = (plan.themeColors?.compactMap { Ink($0) } ?? plan.items.map { palette.ink(ColorRef($0), plan.fallback) }).map { $0.opaque(1) }
        pattern = WallpaperPattern(plan)
        (phase, duration, rotation, canvas) = (plan.phase, plan.duration, plan.rotation, plan.canvas)
    }

    var colors: [[Float]] { inks.map { [Float($0.r), Float($0.g), Float($0.b)] } }
}

struct WallpaperPattern {
    static let blend = Blend("softLightBlendMode")

    let name: String
    let picture: LoomPixelImage?
    let args: LoomWallpaperPatternArgs

    init?(_ plan: LoomWallpaperPlan) {
        guard plan.hasPattern else { return nil }
        (name, picture, args) = (plan.patternName, plan.themePicture, plan.pattern)
    }

    var blends: Bool { args.blend }

    func tiles(_ picture: CGSize, in frame: CGRect) -> [CGRect] {
        LoomWallpaperLayout.tileFrames(in: frame, image: args.size ?? picture, tiled: args.tiled, fromBottom: args.fromBottom)
    }
}

extension Painter {
    func paint(_ wallpaper: Wallpaper, _ e: Element, _ c: Canvas, _ bounds: CGRect, _ radii: Radii) {
        let frame = CGRect(origin: bounds.origin, size: LoomWallpaperLayout.canvas(wallpaper.canvas, screen: screen) ?? bounds.size)
        let inks = wallpaper.inks
        let visible = bounds.intersection(frame)
        guard visible.width > 0, visible.height > 0 else { return }
        defer { if let pattern = wallpaper.pattern { paint(pattern, c, visible, frame, radii) } }
        switch inks.count {
        case 0: return
        case 1: c.fill(visible, radii, inks[0])
        case 2:
            let (from, to) = LoomWallpaperLayout.points(size: frame.size, rotation: wallpaper.rotation)
            func point(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x * frame.width, y: p.y * frame.height) }
            let end = Self.stretched(point(from), point(to), frame.size)
            c.fill(visible, radii, nil, gradient: Self.linear(point(from), end, [(0, inks[1]), (1, inks[0])], visible.size))
        default:
            let motion = wallpapers[ObjectIdentifier(e)] ?? WallpaperMotion()
            wallpapers[ObjectIdentifier(e)] = motion
            motion.turn = turn
            guard let (picture, moving) = motion.picture(wallpaper, in: frame.size, at: time, reducesMotion: reducesMotion, cache: &wallpaperPictures) else { return }
            c.pixels(picture.bgra, width: picture.width, visible, picture: picture.frame(over: frame), radii)
            if moving { again(1.0 / 60) }
        }
    }

    private func paint(_ pattern: WallpaperPattern, _ c: Canvas, _ bounds: CGRect, _ frame: CGRect, _ radii: Radii) {
        guard let (id, size) = picture(of: pattern, in: frame.size) else { return }
        let tiles = pattern.tiles(size, in: frame)
        guard let first = tiles.first else { return }
        guard pattern.blends else {
            c.clipping(bounds, radii) { clipped in
                for tile in tiles {
                    if pattern.picture != nil || images.hostHandles(pattern.name), let id { _ = clipped.image(id, tile, picture: tile, Radii(), time: time, tint: nil) } else {
                        draw(pattern.name, clipped, tile, Radii(), mode: "stretch", current: Ink(0, 0, 0), tint: nil)
                    }
                }
            }
            return
        }
        guard let id, let blend = WallpaperPattern.blend else {
            Log.note("no blending for the vector pattern \(pattern.name)")
            return
        }
        c.pattern(id, blend, bounds, tile: first, columns: tiles.count, radii, opacity: min(1, Double(pattern.args.opacity)))
    }

    private func picture(of pattern: WallpaperPattern, in frame: CGSize) -> (id: UInt32?, size: CGSize)? {
        if let image = pattern.picture { return picture(of: image) }
        if images.hostHandles(pattern.name) {
            guard let shown = images.host?(pattern.name, pattern.args.size ?? frame) else { return nil }
            if let next = shown.next { pace(next) }
            return (shown.id, shown.size)
        }
        guard let art = images.art(pattern.name), !images.loading(pattern.name), let size = images.size(pattern.name) else { return nil }
        guard case let .bitmap(id, _) = art else { return (nil, size) }
        return (id, size)
    }

    private func picture(of image: LoomPixelImage) -> (id: UInt32?, size: CGSize)? {
        if themePattern?.image !== image || themePattern?.picture.exists == false { themePattern = OwnedDerivedImage(image.packedPixels, width: UInt32(image.width)).map { (image, $0, turn) } }
        themePattern?.turn = turn
        return themePattern.map { ($0.picture.id, image.pixelSize) }
    }

    func themeWallpaperPicture() -> UInt32? {
        guard case let .pattern(image, _, _, _, _)? = palette.wallpaper().mode else { return nil }
        return picture(of: image)?.id
    }
}

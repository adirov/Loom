import CLoomBridge
import LoomBridge
import Foundation
import LoomCore
import LoomGame

public struct LoomGamePixels {
    public let width: Int
    public let height: Int
    public let bytes: [UInt8]
    private let source = Source()

    private final class Source {
        let lock = NSLock()
        var kept: LoomBridgeObject?
    }

    public init?(width: Int, height: Int, bytes: [UInt8]) {
        guard width > 0, height > 0, width <= bytes.count / 4 / height, bytes.count == width * height * 4 else { return nil }
        (self.width, self.height, self.bytes) = (width, height, bytes)
    }

    fileprivate var atlas: LoomBridgeObject? {
        source.lock.lock()
        defer { source.lock.unlock() }
        if source.kept == nil {
            source.kept = try? LoomBridgeObject(loom_pixels_atlas(Int64(width), Int64(height), bytes, bytes.count))
        }
        return source.kept
    }

    public func scaled(_ part: LoomPixelRect, width: Int, height: Int, flipped: Bool = false) -> LoomGamePixels? {
        guard (1...16384).contains(width), (1...16384).contains(height), let atlas else { return nil }
        let count = width * height * 4
        var rgba = [UInt8](repeating: 0, count: count)
        guard atlas.use({ loom_pixels_sprite($0, part.region(width, height), flipped, &rgba, count) }) else { return nil }
        return LoomGamePixels(width: width, height: height, bytes: rgba)
    }
}

public struct LoomPixelRect: Hashable {
    public let x: Int
    public let y: Int
    public let width: Int
    public let height: Int

    fileprivate func region(_ w: Int, _ h: Int) -> LoomPixelRegion {
        LoomPixelRegion(x: Int64(x), y: Int64(y), width: Int64(width), height: Int64(height), outWidth: Int64(w), outHeight: Int64(h))
    }

    public init(x: Int, y: Int, width: Int, height: Int) {
        (self.x, self.y, self.width, self.height) = (x, y, width, height)
    }
}

public struct LoomGameAtlas {
    public let key: String
    public let image: String
    let art: LoomPixelArt?

    public func pixels() -> LoomGamePixels? { art.flatMap { LoomGamePixels(width: $0.width, height: $0.height, bytes: $0.premultipliedRGBA()) } }
}

public struct LoomSpritePicture {
    public let atlas: LoomGameAtlas
    public let part: LoomPixelRect
    public let flipped: Bool
}

public struct LoomTilemapPicture {
    public struct Chunk {
        public let index: Int
        public let frame: CGRect
        public let change: Int
    }

    public static let chunkDrawsPerFrame = 6

    public let chunks: [Chunk]
    public let atlases: [LoomGameAtlas]
    public let chunkWidth: Int
    public let chunkHeight: Int
    private let map: LoomTilemap
    private let draw: Set<String>?

    init(_ t: LoomGameRules2D.Tilemap, visible: CGRect, arts: [String: LoomPixelArt]) {
        let layout = t.layout, columns = layout.columns
        (map, draw) = (t.map, t.draw)
        (chunkWidth, chunkHeight) = (P2TileLayout.chunkTiles * t.map.tileWidth, P2TileLayout.chunkTiles * t.map.tileHeight)
        atlases = zip(t.atlasKeys, t.map.tilesets).map { LoomGameAtlas(key: $0, image: $1.image, art: arts[$0]) }
        guard let range = layout.chunks(in: visible), range.x <= range.z, range.y <= range.w else {
            chunks = []
            return
        }
        chunks = (Int(range.y)...Int(range.w)).flatMap { cy in
            (Int(range.x)...Int(range.z)).map { cx in
                Chunk(index: cy * columns + cx, frame: layout.chunkFrame(cx, cy), change: t.changes[cy * columns + cx])
            }
        }
    }

    public func pixels(of chunk: Chunk, _ part: LoomPixelRect, width: Int, height: Int, atlases: [LoomGamePixels?]) -> LoomGamePixels? {
        guard let drawn = drawn(chunk, part, width: width, height: height, atlases: atlases) else { return nil }
        guard (drawn.width, drawn.height) != (width, height) else { return drawn }
        return drawn.scaled(LoomPixelRect(x: 0, y: 0, width: drawn.width, height: drawn.height), width: width, height: height)
    }

    func drawn(_ chunk: Chunk, _ part: LoomPixelRect, width: Int, height: Int, atlases: [LoomGamePixels?]) -> LoomGamePixels? {
        let request = LoomTileChunk(width: Int64(map.width), height: Int64(map.height), tileWidth: Int64(map.tileWidth),
                                    tileHeight: Int64(map.tileHeight), index: chunk.index, region: part.region(width, height))
        let sets = map.tilesets.enumerated().map { index, tiles in
            let id = atlases.indices.contains(index) ? atlases[index]?.atlas?.id : nil
            return LoomTileAtlas(id: id ?? 0, first: tiles.firstGid, width: Int64(tiles.tileWidth), height: Int64(tiles.tileHeight),
                                 columns: Int64(tiles.columns), count: Int64(tiles.tileCount), margin: Int64(tiles.margin), spacing: Int64(tiles.spacing))
        }
        let answer = withExtendedLifetime(atlases) { loom_pixels_chunk(request, sets, sets.count) }
        guard let canvas = try? LoomBridgeObject(answer) else { return nil }
        return canvas.use { id in
            for layer in map.layers where layer.visible && (draw?.contains(layer.name) ?? true) {
                let result = loom_pixels_layer(id, Int64(layer.width), Int64(layer.height), layer.opacity, layer.gids, layer.gids.count)
                guard result == LOOM_BRIDGE_DONE else { return nil }
            }
            let image = loom_pixels_finish(id)
            guard let rgba = try? image.rgba.bytes() else { return nil }
            return LoomGamePixels(width: Int(image.width), height: Int(image.height), bytes: rgba)
        }
    }
}

extension LoomPhysicsSimulation {
    public func camera(of container: Element) -> (offset: CGPoint, zoom: CGFloat)? {
        guard container.style.physics != .null, let shown = worlds.first(where: { $0.container === container })?.cameraView else { return nil }
        let origin = shown.contentOrigin, zoom = CGFloat(shown.zoom)
        return (CGPoint(x: -origin.x * zoom, y: -origin.y * zoom), zoom)
    }

    public func sprite(of element: Element) -> LoomSpritePicture? {
        for w in worlds {
            guard let i = w.game.spriteIndex[ObjectIdentifier(element)], w.game.sprites[i].element === element else { continue }
            let s = w.game.sprites[i], r = s.sheet.sourceRect(frame: s.animator.frame(in: s.sheet))
            return LoomSpritePicture(atlas: LoomGameAtlas(key: s.atlas, image: s.sheet.image, art: w.game.arts[s.atlas]),
                                     part: LoomPixelRect(x: r.x, y: r.y, width: r.width, height: r.height), flipped: w.facesLeft(s))
        }
        return nil
    }

    public func tilemap(of element: Element) -> LoomTilemapPicture? {
        for w in worlds {
            guard let i = w.game.tilemapIndex[ObjectIdentifier(element)], w.game.tilemaps[i].element === element else { continue }
            return LoomTilemapPicture(w.game.tilemaps[i], visible: w.visibleRect(), arts: w.game.arts)
        }
        return nil
    }
}

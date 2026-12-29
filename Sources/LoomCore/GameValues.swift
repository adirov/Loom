import Foundation
import LoomGame

public enum LoomGameValues {
    static func int(_ v: Value?, _ fallback: Int = 0, _ range: ClosedRange<Int> = Int.min...Int.max) -> Int {
        guard let i = v?.asInt else { return fallback }
        return min(max(i, range.lowerBound), range.upperBound)
    }

    static func float(_ v: Value?, _ fallback: Float = 0) -> Float {
        v?.clampedFloat(limit: 1e7) ?? fallback
    }

    static func string(_ v: Value?) -> String {
        String((v?.asString ?? "").prefix(256))
    }

    public static func layerBits(_ v: Value?, names: inout [String], limit: Int) -> UInt32? {
        guard let v else { return nil }
        if let n = v.asDouble, n.isFinite { return UInt32(clamping: Int64(min(max(n, 0), Double(UInt32.max)))) }
        let wanted: [String]
        if let s = v.asString { wanted = [s] } else if let l = v.asList { wanted = l.prefix(64).compactMap { $0.asString } } else { return nil }
        var out: UInt32 = 0
        for n in wanted {
            if let i = names.firstIndex(of: n) {
                out |= 1 << UInt32(i)
            } else if names.count < limit {
                names.append(n)
                out |= 1 << UInt32(names.count - 1)
            }
        }
        return out
    }

    public static func pixels(_ v: Value?) -> LoomPixelArt? {
        guard case let .record(r)? = v, let w = r["w"]?.asInt, let h = r["h"]?.asInt, let colors = r["palette"]?.asList, let grid = r["grid"]?.asString,
              colors.count <= LoomPixelArt.maxColors + 1,
              let indices = LoomPixelArt.decode(grid, width: w, height: h, colors: colors.count) else { return nil }
        return LoomPixelArt(width: w, height: h, palette: colors.map { UInt32(truncatingIfNeeded: $0.asInt ?? 0) }, indices: indices)
    }

    public static func tilemap(_ map: LoomTilemap, pixels: [String: Value] = [:]) -> Value {
        let tilesets: [Value] = map.tilesets.map { ts in
            var pairs: [(String, Value)] = [
                ("first", .int(Int(ts.firstGid))), ("image", .string(ts.image)),
                ("iw", .int(ts.imageWidth)), ("ih", .int(ts.imageHeight)), ("tw", .int(ts.tileWidth)), ("th", .int(ts.tileHeight)),
                ("cols", .int(ts.columns)), ("count", .int(ts.tileCount)), ("margin", .int(ts.margin)), ("spacing", .int(ts.spacing)),
                ("tiles", .list(ts.tiles.sorted(by: { $0.key < $1.key }).map { id, info in
                    .list([.int(Int(id)), .int(Int(info.collision.rawValue)), .string(info.trigger ?? ""),
                           .list(info.shapes.map { .list($0.points.flatMap { [.double(Double($0.x)), .double(Double($0.y))] }) })])
                })),
            ]
            if let art = pixels[ts.image] { pairs.append(("pixels", art)) }
            return .record(LoomRecord(pairs: pairs))
        }
        let layers: [Value] = map.layers.indices.map { i in
            let l = map.layers[i]
            return .record(LoomRecord(pairs: [
                ("name", .string(l.name)), ("w", .int(l.width)), ("h", .int(l.height)), ("gids", .string(map.encodedGids(layer: i))),
                ("visible", .bool(l.visible)), ("opacity", .double(Double(l.opacity))), ("collides", .bool(l.collides)),
                ("ox", .double(Double(l.offset.x))), ("oy", .double(Double(l.offset.y))), ("px", .double(Double(l.parallax.x))), ("py", .double(Double(l.parallax.y))),
            ]))
        }
        let objects: [Value] = map.objects.map { o in
            .record(LoomRecord(pairs: [
                ("id", .int(o.id)), ("name", .string(o.name)), ("type", .string(o.type)),
                ("x", .double(Double(o.x))), ("y", .double(Double(o.y))), ("w", .double(Double(o.width))), ("h", .double(Double(o.height))),
                ("props", .record(LoomRecord(o.properties.mapValues { .string($0) }))),
            ]))
        }
        return .record(LoomRecord(pairs: [
            ("w", .int(map.width)), ("h", .int(map.height)), ("tw", .int(map.tileWidth)), ("th", .int(map.tileHeight)),
            ("tilesets", .list(tilesets)), ("layers", .list(layers)), ("objects", .list(objects)),
        ]))
    }

    public static func tilemap(_ v: Value?) -> (map: LoomTilemap, pixels: [String: LoomPixelArt])? {
        guard case let .record(r)? = v else { return nil }
        let w = int(r["w"], 0, 0...LoomTilemap.maxSide), h = int(r["h"], 0, 0...LoomTilemap.maxSide)
        let tw = int(r["tw"], 16, 1...1024), th = int(r["th"], 16, 1...1024)
        guard w > 0, h > 0, w * h <= LoomTilemap.maxCells else { return nil }
        var pixelArt: [String: LoomPixelArt] = [:]
        var tilesets: [LoomTileset] = []
        for t in (r["tilesets"]?.asList ?? []).prefix(LoomTilemap.maxTilesets) {
            guard case let .record(ts) = t else { continue }
            var tiles: [UInt32: LoomTileInfo] = [:]
            for item in (ts["tiles"]?.asList ?? []).prefix(65_536) {
                guard let f = item.asList, f.count == 4, let id = f[0].asInt, id >= 0, id < 1 << 28 else { continue }
                let collision = LoomTileCollision(rawValue: UInt8(clamping: f[1].asInt ?? 0)) ?? .none
                let shapes: [LoomTilePolygon] = (f[3].asList ?? []).prefix(8).compactMap { poly in
                    guard let flat = poly.asList, flat.count >= 6, flat.count <= 16, flat.count % 2 == 0 else { return nil }
                    var points: [SIMD2<Float>] = []
                    var k = 0
                    while k < flat.count {
                        points.append(SIMD2(max(-1, min(2, float(flat[k]))), max(-1, min(2, float(flat[k + 1])))))
                        k += 2
                    }
                    return LoomTilePolygon(points)
                }
                let trigger = string(f[2])
                tiles[UInt32(id)] = LoomTileInfo(collision: collision, shapes: shapes, trigger: trigger.isEmpty ? nil : trigger)
            }
            let image = string(ts["image"])
            if let art = pixels(ts["pixels"]) { pixelArt[image] = art }
            tilesets.append(LoomTileset(firstGid: UInt32(int(ts["first"], 1, 1...(1 << 28))), image: image,
                                        imageWidth: int(ts["iw"], 0, 0...16384), imageHeight: int(ts["ih"], 0, 0...16384),
                                        tileWidth: int(ts["tw"], tw, 1...1024), tileHeight: int(ts["th"], th, 1...1024),
                                        columns: int(ts["cols"], 1, 1...4096), tileCount: int(ts["count"], 0, 0...(1 << 24)),
                                        margin: int(ts["margin"], 0, 0...1024), spacing: int(ts["spacing"], 0, 0...1024), tiles: tiles))
        }
        var layers: [LoomTileLayer] = []
        var cells = 0
        for item in (r["layers"]?.asList ?? []).prefix(LoomTilemap.maxLayers) {
            guard case let .record(l) = item else { continue }
            let lw = int(l["w"], w, 0...LoomTilemap.maxSide), lh = int(l["h"], h, 0...LoomTilemap.maxSide)
            cells += lw * lh
            guard lw > 0, lh > 0, cells <= LoomTilemap.maxCells, let gids = LoomGIDPayload.decode(l["gids"]?.asString ?? "", count: lw * lh) else { return nil }
            layers.append(LoomTileLayer(name: string(l["name"]), width: lw, height: lh, gids: gids, visible: l["visible"]?.isTruthy ?? true,
                                        opacity: max(0, min(1, float(l["opacity"], 1))), collides: l["collides"]?.isTruthy ?? true,
                                        offset: SIMD2(float(l["ox"]), float(l["oy"])), parallax: SIMD2(float(l["px"], 1), float(l["py"], 1))))
        }
        let objects: [LoomMapObject] = (r["objects"]?.asList ?? []).prefix(LoomTilemap.maxObjects).compactMap { item in
            guard case let .record(o) = item else { return nil }
            var props: [String: String] = [:]
            if case let .record(p)? = o["props"] {
                for k in p.keys.prefix(64) { props[String(k.prefix(256))] = string(p[k]) }
            }
            return LoomMapObject(id: int(o["id"]), name: string(o["name"]), type: string(o["type"]),
                                 x: float(o["x"]), y: float(o["y"]), width: float(o["w"]), height: float(o["h"]), properties: props)
        }
        return (LoomTilemap(width: w, height: h, tileWidth: tw, tileHeight: th, tilesets: tilesets, layers: layers, objects: objects), pixelArt)
    }

    public static func spriteSheet(_ sheet: LoomSpriteSheet, pixels: Value?) -> Value {
        var pairs: [(String, Value)] = [
            ("image", .string(sheet.image)), ("fw", .int(sheet.frameWidth)), ("fh", .int(sheet.frameHeight)),
            ("cols", .int(sheet.columns)), ("margin", .int(sheet.margin)), ("spacing", .int(sheet.spacing)),
            ("clips", .list(sheet.clips.map { c in
                .list([.string(c.name), .list(c.frames.map { .int(Int($0)) }), .double(Double(c.fps)), .bool(c.loop), .string(c.next ?? ""),
                       .list(c.events.map { .list([.int(Int($0.frame)), .string($0.name)]) })] + (c.holds.isEmpty ? [] : [.list(c.holds.map { .double($0) })]))
            })),
        ]
        if let pixels { pairs.append(("pixels", pixels)) }
        return .record(LoomRecord(pairs: pairs))
    }

    public static func spriteSheet(_ v: Value?) -> (sheet: LoomSpriteSheet, pixels: LoomPixelArt?)? {
        guard case let .record(r)? = v else { return nil }
        let clips: [LoomSpriteClip] = (r["clips"]?.asList ?? []).prefix(LoomSpriteSheet.maxClips).compactMap { item in
            guard let f = item.asList, f.count == 6 || f.count == 7, let name = f[0].asString else { return nil }
            let frames = (f[1].asList ?? []).prefix(LoomSpriteSheet.maxFramesPerClip).map { Int32(int($0, 0, 0...65_535)) }
            let events = (f[5].asList ?? []).prefix(LoomSpriteSheet.maxEventsPerClip).compactMap { e -> LoomSpriteEvent? in
                guard let p = e.asList, p.count == 2, let n = p[1].asString else { return nil }
                return LoomSpriteEvent(frame: Int32(int(p[0], 0, 0...65_535)), name: String(n.prefix(64)))
            }
            let holds = (f.count == 7 ? f[6].asList ?? [] : []).prefix(LoomSpriteSheet.maxFramesPerClip).map { h -> Double in
                let value = h.asDouble ?? 0
                return value.isFinite ? value : 0
            }
            let next = string(f[4])
            return LoomSpriteClip(name: String(name.prefix(64)), frames: Array(frames), fps: float(f[2], 10), holds: holds, loop: f[3].isTruthy, next: next.isEmpty ? nil : next, events: events)
        }
        let sheet = LoomSpriteSheet(image: string(r["image"]), frameWidth: int(r["fw"], 16, 1...4096), frameHeight: int(r["fh"], 16, 1...4096),
                                    columns: int(r["cols"], 1, 1...4096), margin: int(r["margin"], 0, 0...1024), spacing: int(r["spacing"], 0, 0...1024), clips: clips)
        return (sheet, pixels(r["pixels"]))
    }
}

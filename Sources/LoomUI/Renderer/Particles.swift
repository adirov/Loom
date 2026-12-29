import CLoomHost
import Foundation
import LoomCore

struct Spark: Equatable {
    var x = 0.0, y = 0.0, scale = 1.0, turn = 0.0
    var ink = Ink.clear
}

struct TurnedSparks {
    private struct Picture: Hashable {
        let id: UInt32
        let tint: UInt32?
        let detail: Double
    }

    private static let most = 1_048_576.0
    private var pictures: Set<Picture> = []
    private var pixels = 0.0

    mutating func takes(_ id: UInt32, _ tint: Ink?, _ detail: Double, _ size: CGSize, scale: Double) -> Bool {
        let picture = Picture(id: id, tint: tint?.packed, detail: detail)
        if pictures.contains(picture) { return true }
        let next = pixels + Double(size.width) * Double(size.height) * scale * scale
        guard next <= Self.most else { return false }
        pixels = next
        pictures.insert(picture)
        return true
    }
}

struct PausableTime {
    private(set) var now = 0.0
    private var delay = 0.0
    private var runs = true

    mutating func move(to time: Double, runs: Bool) {
        if runs && !self.runs { delay = time - now }
        if runs { now = time - delay }
        self.runs = runs
    }
}

struct ParticlePicture {
    struct Cell {
        let name: String
        let side: Double
        let tinted: Bool
    }

    let cells: [Cell]
    let sparks: ArraySlice<LoomPanelSpark>
    let isSprite: Bool
    let additive: Bool

    init?(_ handle: UInt64, _ instance: Int) {
        var records = [LoomPanelCell](repeating: .init(), count: 16)
        var points = [LoomPanelSpark](repeating: .init(), count: 64)
        var names = [UInt8](repeating: 0, count: 256)
        func read() -> LoomPanelEmission {
            loom_panel_emission_copy(handle, instance, &records, records.count, &points, points.count, &names, names.count)
        }
        var frame = read()
        if frame.sparks > points.count || frame.bytes > names.count {
            guard frame.sparks <= 1500, frame.bytes <= 1 << 20 else { return nil }
            points = Array(repeating: .init(), count: max(1, frame.sparks))
            names = Array(repeating: 0, count: max(1, frame.bytes))
            frame = read()
        }
        guard frame.cells > 0, frame.cells <= records.count, frame.sparks <= points.count, frame.bytes <= names.count else { return nil }
        var start = 0
        var textures: [Cell] = []
        for index in 0..<frame.cells {
            let cell = records[index]
            guard cell.end >= start, cell.end <= frame.bytes else { return nil }
            textures.append(Cell(name: String(decoding: names[start..<cell.end], as: UTF8.self), side: cell.side, tinted: frame.tints & (1 << index) != 0))
            start = cell.end
        }
        cells = textures
        sparks = points.prefix(frame.sparks)
        isSprite = frame.sprite
        additive = frame.additive
    }
}

final class ParticleOverlay {
    weak var owner: Element?
    var turn = 0
    var dust: MediaDust?

    init(_ owner: Element) { self.owner = owner }
}

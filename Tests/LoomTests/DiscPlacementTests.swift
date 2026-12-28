import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class DiscPlacementTests: XCTestCase {
    private func place(_ spec: Value) throws -> Value {
        let runtime = try loomRuntime("state out = nil\non run(arg) { out = placeDisc(arg) }\nText(\"\")")
        _ = runtime.handle("run", [spec])
        return runtime.value(of: "out") ?? .null
    }

    private func list(_ numbers: [Double]) -> Value { .list(numbers.map(Value.double)) }

    private struct Scene {
        var width: Double
        var height: Double
        var rects: [[Double]]
        var discs: [[Double]]
    }

    private func grid(_ scene: Scene, margin: Double, step: Double) -> [(Double, Double)] {
        var points: [(Double, Double)] = []
        var y = margin
        while y <= scene.height - margin {
            var x = margin
            while x <= scene.width - margin {
                points.append((x, y))
                x += step
            }
            y += step
        }
        return points
    }

    private func rectRoom(_ scene: Scene, _ x: Double, _ y: Double) -> Double {
        scene.rects.reduce(Double.greatestFiniteMagnitude) { room, r in
            min(room, hypot(min(max(x, r[0]), r[0] + r[2]) - x, min(max(y, r[1]), r[1] + r[3]) - y))
        }
    }

    private func referenceNearest(_ scene: Scene, step: Double, to: (Double, Double), reach: Double?, inset: Double, clearance: Double) -> [Double]? {
        let box = CGRect(x: 0, y: 0, width: scene.width, height: scene.height).insetBy(dx: inset, dy: inset)
        let candidates = grid(scene, margin: inset, step: step).filter { p in
            box.contains(CGPoint(x: p.0, y: p.1))
                && !scene.rects.contains { r in hypot(min(max(p.0, r[0]), r[0] + r[2]) - p.0, min(max(p.1, r[1]), r[1] + r[3]) - p.1) < clearance }
                && !scene.discs.contains { d in hypot(d[0] - p.0, d[1] - p.1) < d[2] }
                && reach.map { hypot(p.0 - to.0, p.1 - to.1) <= $0 } ?? true
        }
        var best: (Double, Double)?
        var distance = Double.greatestFiniteMagnitude
        for p in candidates where hypot(p.0 - to.0, p.1 - to.1) < distance {
            best = p
            distance = hypot(p.0 - to.0, p.1 - to.1)
        }
        return best.map { [$0.0, $0.1] }
    }

    private func referenceBest(_ scene: Scene, step: Double, margin: Double, limit: Double, minimum: Double, room: [Double], seed: Int, aim: (Double, Double)) -> [Double]? {
        var best = -Double.greatestFiniteMagnitude
        var result: [Double]?
        for (index, p) in grid(scene, margin: margin, step: step).enumerated() {
            let (x, y) = p
            let edgeRoom = min(min(x, scene.width - x), min(y, scene.height - y))
            let obstacleRoom = rectRoom(scene, x, y)
            var sc = min(limit, edgeRoom / room[0], obstacleRoom / room[1])
            for d in scene.discs { sc = min(sc, hypot(d[0] - x, d[1] - y) / room[2] - d[2]) }
            sc *= 0.9 + 0.1 * min(1, max(0, (edgeRoom - room[0] * sc) / 14))
            guard sc >= minimum else { continue }
            var gap = Double.greatestFiniteMagnitude
            for d in scene.discs { gap = min(gap, hypot(d[0] - x, d[1] - y) - 30 * (d[2] + sc)) }
            var aligned = 0.0
            for d in scene.discs { aligned += max(0, 1 - abs(d[1] - y) / 9) + max(0, 1 - abs(d[0] - x) / 9) }
            var mx = x * sc * sc, my = y * sc * sc, mw = sc * sc
            for d in scene.discs {
                let w = d[2] * d[2]
                mx += d[0] * w
                my += d[1] * w
                mw += w
            }
            var score = 0.0
            score += 1.2 * (gap < 0 ? gap * 2.5 : min(gap, 25))
            score += 0.9 * sc * 80
            score += 0.2 * min(min(edgeRoom, obstacleRoom), 80)
            score += -0.35 * hypot(mx / mw - scene.width / 2, my / mw - scene.height / 2)
            score += -80 * aligned * 0.08
            score += -0.04 * hypot(x - aim.0, y - aim.1)
            score += 10 * noise(seed &+ index)
            if score > best {
                best = score
                result = [x, y, sc]
            }
        }
        return result
    }

    private func spec(_ scene: Scene, _ fields: [String: Value]) -> Value {
        var all: [String: Value] = [
            "size": list([scene.width, scene.height]),
            "rects": .list(scene.rects.map(list)),
            "discs": .list(scene.discs.map(list)),
        ]
        all.merge(fields) { $1 }
        return .record(all)
    }

    private func noise(_ seed: Int) -> Double {
        var random = LoomParticleRandom(UInt64(bitPattern: Int64(seed)))
        return random.unit()
    }

    private func scenes() -> [Scene] {
        var scenes: [Scene] = []
        for i in 0..<24 {
            let width = 300 + Double(i % 5) * 17.5
            let height = 180 + Double(i % 3) * 21.25
            let rects = (0..<(i % 6)).map { k -> [Double] in
                [noise(i * 97 + k) * width * 0.7, noise(i * 89 + k) * height * 0.7, 20 + noise(i * 83 + k) * 70, 10 + noise(i * 79 + k) * 30]
            }
            let discs = (0..<(i % 10)).map { k -> [Double] in
                [noise(i * 71 + k) * width, noise(i * 67 + k) * height, 0.4 + noise(i * 61 + k) * 0.7]
            }
            scenes.append(Scene(width: width, height: height, rects: rects, discs: discs))
        }
        return scenes
    }

    func testNearestMatchesBruteForce() throws {
        for (i, scene) in scenes().enumerated() {
            let step = 4 * scene.width / 361
            let inset = 12 + Double(i % 4) * 7
            let to = (noise(i) * scene.width, noise(i + 1000) * scene.height)
            let discs = scene.discs.map { [$0[0], $0[1], $0[2] * 40] }
            let near = Scene(width: scene.width, height: scene.height, rects: scene.rects, discs: discs)
            for reach in [nil, 26.0] as [Double?] {
                var fields: [String: Value] = ["mode": .string("nearest"), "step": .double(step), "margin": .double(inset), "to": list([to.0, to.1]), "inset": .double(inset), "clearance": .double(inset * 0.72)]
                if let reach { fields["reach"] = .double(reach) }
                let expected = referenceNearest(near, step: step, to: to, reach: reach, inset: inset, clearance: inset * 0.72)
                XCTAssertEqual(try place(spec(near, fields)), expected.map(list) ?? .null, "scene \(i) reach \(String(describing: reach))")
            }
        }
    }

    func testBestMatchesBruteForce() throws {
        for (i, scene) in scenes().enumerated() {
            let step = 5 * scene.width / 361
            let room = [40.0, 35.2, 23.2]
            let aim = (scene.width * 0.3, scene.height * 0.6)
            let terms: [Value] = [
                .record(["term": .string("gap"), "weight": .double(1.2), "spacing": .double(30), "overlap": .double(2.5), "cap": .double(25)]),
                .record(["term": .string("size"), "weight": .double(0.9), "times": .double(80)]),
                .record(["term": .string("room"), "weight": .double(0.2), "cap": .double(80)]),
                .record(["term": .string("balance"), "weight": .double(-0.35), "to": list([scene.width / 2, scene.height / 2])]),
                .record(["term": .string("align"), "weight": .double(-80), "times": .double(0.08), "width": .double(9)]),
                .record(["term": .string("distance"), "weight": .double(-0.04), "to": list([aim.0, aim.1])]),
                .record(["term": .string("noise"), "weight": .double(10), "seed": .int(i * 1000)]),
            ]
            let fields: [String: Value] = ["mode": .string("best"), "step": .double(step), "margin": .double(15), "limit": .double(1.05), "min": .double(0.38), "room": list(room), "ease": list([0.9, 0.1, 14]), "terms": .list(terms)]
            let expected = referenceBest(scene, step: step, margin: 15, limit: 1.05, minimum: 0.38, room: room, seed: i * 1000, aim: aim)
            XCTAssertEqual(try place(spec(scene, fields)), expected.map(list) ?? .null, "scene \(i)")
        }
    }

    func testMalformedOrOversizedSpecsReturnNil() throws {
        let scene = Scene(width: 360, height: 220, rects: [], discs: [])
        let nearest: [String: Value] = ["mode": .string("nearest"), "step": .double(4), "margin": .double(10), "to": list([1, 2]), "inset": .double(10), "clearance": .double(5)]
        XCTAssertEqual(try place(spec(scene, nearest)), list([10, 10]))
        XCTAssertEqual(try place(spec(scene, nearest.merging(["step": .double(0.5)]) { $1 })), .null)
        XCTAssertEqual(try place(spec(scene, nearest.merging(["mode": .string("other")]) { $1 })), .null)
        XCTAssertEqual(try place(spec(scene, nearest.merging(["inset": .double(200)]) { $1 })), .null)
        XCTAssertEqual(try place(spec(Scene(width: 360, height: 220, rects: Array(repeating: [0, 0, 1, 1], count: 65), discs: []), nearest)), .null)
        XCTAssertEqual(try place(spec(scene, nearest.merging(["terms": .string("x"), "mode": .string("best")]) { $1 })), .null)
        XCTAssertEqual(try place(.string("x")), .null)
        XCTAssertEqual(try place(spec(Scene(width: 1, height: 1e12, rects: [], discs: []), nearest.merging(["step": .double(1)]) { $1 })), .null)
        XCTAssertEqual(try place(spec(Scene(width: 4e19, height: 4e19, rects: [], discs: []), nearest.merging(["margin": .double(2e19 - 2), "inset": .double(1), "step": .double(1)]) { $1 })), .null)
        XCTAssertEqual(try place(spec(Scene(width: 360, height: 220, rects: [], discs: []), nearest.merging(["margin": .double(1e19), "step": .double(1)]) { $1 })), .null)
        let crowd = Scene(width: 400, height: 400, rects: [], discs: Array(repeating: [10, 10, 1], count: 64))
        let terms: [Value] = Array(repeating: .record(["term": .string("gap"), "weight": .double(1), "spacing": .double(1), "overlap": .double(1), "cap": .double(1)]), count: 16)
        let heavy: [String: Value] = ["mode": .string("best"), "step": .double(3), "margin": .double(0), "limit": .double(1), "min": .double(0), "room": list([1, 1, 1]), "ease": list([1, 0, 1]), "terms": .list(terms)]
        XCTAssertEqual(try place(spec(crowd, heavy)), .null)
        XCTAssertNotEqual(try place(spec(crowd, heavy.merging(["step": .double(40)]) { $1 })), .null)
        let fits: [String: Value] = ["mode": .string("nearest"), "to": list([50, 50]), "inset": .double(10), "clearance": .double(5), "points": .list([list([50, 50])])]
        XCTAssertEqual(try place(spec(scene, fits)), list([50, 50]))
        XCTAssertEqual(try place(spec(Scene(width: 360, height: 220, rects: [[52, 52, 10, 10]], discs: []), fits)), .null)
        XCTAssertEqual(try place(spec(Scene(width: 360, height: 220, rects: [], discs: [[60, 50, 10.5]]), fits)), .null)
        XCTAssertEqual(try place(spec(scene, fits.merging(["to": list([45, 50]), "points": .list([list([350, 50]), list([60, 50]), list([40, 50])])]) { $1 })), list([40, 50]))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(str(placeDisc()))"))
    }
}

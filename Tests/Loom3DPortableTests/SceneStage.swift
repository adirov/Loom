import Foundation
@testable import Loom3D
import LoomCompiler
@testable import LoomCore
import LoomSIMD
import XCTest

final class SceneStage {
    let runtime: LoomTestPage
    let scene = Scene3DModel()
    let game = Scene3DGame()
    private(set) var physics: ScenePhysics?
    private let trust: LoomTrust

    init(_ source: String, trust: LoomTrust = .app) throws {
        self.trust = trust
        runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: trust)
        scene.trust = trust
        scene.limits = .forTrust(trust)
        try sync()
    }

    convenience init(nodes: String, states: String = "", trust: LoomTrust = .app) throws {
        try self.init("""
        \(states)
        Scene3D(camera: .perspective(position: [0, 8, 12], target: [0, 0, 0])) {
            \(nodes)
        }.frame(height: 300)
        """, trust: trust)
        finishMeshing()
    }

    private func container(_ element: Element) -> Element? {
        if element.style.scene3d != .null { return element }
        for child in element.children { if let found = container(child) { return found } }
        return nil
    }

    func sync() throws {
        _ = scene.sync(try XCTUnwrap(container(runtime.sceneRoot)))
        syncPhysics()
    }

    func set(_ name: String, _ value: Value) throws {
        runtime.set(name, value)
        try sync()
    }

    private func syncPhysics() {
        guard scene.bodiesChanged else { return }
        scene.bodiesChanged = false
        if physics == nil {
            guard scene.hasBodies, let config = container(runtime.root)?.style.scene3d.asRecord else { return }
            let made = ScenePhysics(trust: trust, gravity: Scene3DModel.vec(config["gravity"], F3(0, -9.81, 0)), handlers: ["arrive3d"])
            made.layerNames = (config["layers"]?.asList ?? []).compactMap(\.asString)
            made.setTiming(timeScale: config["timeScale"]?.asDouble ?? 1, tickHz: nil, ticking: false, cap: scene.limits.ticksPerSecond)
            physics = made
        }
        scene.update()
        physics?.sync(scene)
    }

    func step(_ dt: Double = 1 / 120) {
        if scene.hasTerrainWork {
            let ready = scene.prepareTerrainHeights()
            syncPhysics()
            guard ready else { return }
            scene.buildTerrainChunks()
        }
        scene.time += dt
        _ = physics?.advance(dt)
        scene.update(dt: Float(dt))
        if scene.batchesDirty { scene.rebuildBatches() }
        if let physics, physics.staticTweens > 0 { physics.placeStaticTweens() }
    }

    func run(_ seconds: Double, rate: Double = 120) {
        for _ in 0..<Int(seconds * rate) { step(1 / rate) }
    }

    func finishMeshing(file: StaticString = #filePath, line: UInt = #line) {
        let deadline = Date().addingTimeInterval(10)
        while scene.hasTerrainWork && Date() < deadline {
            step()
            if scene.hasTerrainWork { Thread.sleep(forTimeInterval: 0.001) }
        }
        XCTAssertFalse(scene.hasTerrainWork, file: file, line: line)
    }

    func node(_ id: String, file: StaticString = #filePath, line: UInt = #line) throws -> Node3D {
        try XCTUnwrap(scene.node(id), id, file: file, line: line)
    }

    func sculpt(_ id: String, x: Float, z: Float, radius: Float, by amount: Float) throws {
        _ = scene.sculpt(try node(id), x: x, z: z, radius: radius, amount: amount)
    }

    func body(_ id: String) throws -> F3 { try node(id).bodyPos }
}

struct AsciiRandom {
    var state: UInt64

    mutating func below(_ count: Int) -> Int {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return Int((state >> 33) % UInt64(count))
    }

    mutating func unit() -> Float { Float(below(4096)) / 4095 }
    mutating func byte() -> UInt8 { UInt8(below(256)) }
}

func asciiFrame(_ random: inout AsciiRandom, cols: Int, rows: Int, width: Int, height: Int) -> AsciiInput3D {
    var input = AsciiInput3D(width: width, height: height, cols: cols, rows: rows, pixels: [], depth: [], info: [], config: Ascii3DConfig())
    let isSmooth = random.below(3) == 0
    for y in 0..<height {
        for x in 0..<width {
            let block = (x / 5 + y / 3) % 3, isNoise = random.below(4) == 0
            input.depth.append(isNoise ? random.unit() : isSmooth ? 0.5 + Float(x) * 0.001 : [0.2, 0.6, 1][block])
            input.info.append(SIMD4(random.byte(), isNoise ? UInt8(random.below(8)) : UInt8(block), UInt8(random.below(3)), isNoise ? random.byte() : UInt8(block * 90)))
            input.pixels += isNoise ? [random.byte(), random.byte(), random.byte(), 255] : [UInt8(block * 100), 80, UInt8(block * 60), 255]
        }
    }
    input.sets = [AsciiNodeSets.defaults, F4(0.7, 0.4, 1, 1), F4(1.6, 0, 0, 1)]
    input.tints = [.zero, F4(0.6, 0.1, -0.1, 0.7), .zero]
    return input
}

func asciiEdges(_ input: AsciiInput3D) -> [UInt8] {
    let width = input.width, height = input.height
    func at(_ x: Int, _ y: Int) -> Int { min(max(y, 0), height - 1) * width + min(max(x, 0), width - 1) }
    func luma(_ x: Int, _ y: Int) -> Float {
        let i = at(x, y) * 4
        return Float(input.pixels[i]) / 255 * 0.2126 + Float(input.pixels[i + 1]) / 255 * 0.7152 + Float(input.pixels[i + 2]) / 255 * 0.0722
    }
    func narrow(_ x: Int, _ y: Int) -> Float { (luma(x - 1, y) + 2 * luma(x, y) + luma(x + 1, y)) / 4 }
    func wide(_ x: Int, _ y: Int) -> Float { (luma(x - 2, y) + 4 * luma(x - 1, y) + 6 * luma(x, y) + 4 * luma(x + 1, y) + luma(x + 2, y)) / 16 }
    func detail(_ i: Int) -> Float {
        let x = i % width, y = i / width
        let fine = (narrow(x, y - 1) + 2 * narrow(x, y) + narrow(x, y + 1)) / 4
        let side = wide(x, y - 2) + 4 * wide(x, y - 1) + 4 * wide(x, y + 1) + wide(x, y + 2)
        return fine - (side + 6 * wide(x, y)) / 16 > 0.004 ? 1 : 0
    }
    func direction(_ x: Float, _ y: Float) -> UInt8 {
        let angle = atan2(y, x)
        return UInt8((angle < 0 ? angle + 3.1415927 : angle) / 0.7853982 + 0.5) & 3
    }
    func edge(_ i: Int) -> UInt8 {
        func signs(_ x: Int, _ y: Int) -> F3 {
            let p = at(i % width + x, i / width + y)
            return F3(input.depth[p], Float(input.info[p].w) / 255, detail(p))
        }
        let a = signs(-1, -1), b = signs(0, -1), c = signs(1, -1), d = signs(-1, 0), e = signs(1, 0), f = signs(-1, 1), g = signs(0, 1), h = signs(1, 1)
        let right: F3 = c + 2 * e + h, left: F3 = a + 2 * d + f, below: F3 = f + 2 * g + h, above: F3 = a + 2 * b + c
        let x = right - left, y = below - above, strength = x * x + y * y, center = input.depth[i]
        let bend = abs(4 * center - b.x - g.x - d.x - e.x), near = max(1e-6, 1 - max(center, b.x, g.x, d.x, e.x))
        if bend > 0.6 * near, strength.x > 0 { return 5 + direction(x.x, y.x) }
        if strength.y > 0.55 * 0.55, center < 1 { return 1 + direction(x.y, y.y) }
        return input.info[i].y != 1 && input.info[i].y != 2 && strength.z > 2.25 ? 1 + direction(x.z, y.z) : 0
    }
    return (0..<width * height).map(edge)
}

extension LoomTestPage {
    var sceneRoot: Element {
        let tree = root!
        tree.forEachDescendant { $0.touched = true }
        return tree
    }

    func scene3D(_ width: CGFloat, _ height: CGFloat? = nil) throws -> Element {
        try sceneRoot.scene3D(width, height)
    }
}

extension LoomRuntime {
    func scene3D(_ width: CGFloat) throws -> Element {
        _ = flush()
        return try root.scene3D(width, nil)
    }
}

private extension Element {
    func scene3D(_ width: CGFloat, _ height: CGFloat?) throws -> Element {
        var found: Element?
        forEachInSubtree { if $0.kind == .scene3D { found = $0 } }
        let scene = try XCTUnwrap(found)
        scene.frame = CGRect(x: 0, y: 0, width: width, height: height ?? width)
        return scene
    }
}

extension SceneDriver3D {
    func pixel(_ x: Int, _ y: Int) -> SIMD4<UInt8> {
        let at = (y * width + x) * 4
        return SIMD4(pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3])
    }
}

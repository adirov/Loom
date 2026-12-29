import Foundation
@testable import Loom3D
import LoomSIMD
@testable import LoomCore
import LoomModelPayload

extension Data {
    mutating func word(_ x: UInt32) {
        var value = x.littleEndian
        Swift.withUnsafeBytes(of: &value) { append(contentsOf: $0) }
    }

    mutating func count(_ x: Int) { word(UInt32(x)) }
    mutating func float(_ x: Float) { word(x.bitPattern) }
    mutating func vector(_ v: F3) { float(v.x); float(v.y); float(v.z) }
    mutating func vector(_ v: F4) { float(v.x); float(v.y); float(v.z); float(v.w) }

    mutating func matrix(_ m: M4) {
        let (a, b, c, d) = m.columns
        vector(a); vector(b); vector(c); vector(d)
    }
}

struct Draw {
    var mesh: MeshData
    var transform: M4 = M3D.identity
    var color: UInt32 = 0xffff_ffff
    var kind: UInt8 = 0
    var roughness: UInt8 = 128
    var metalness: UInt8 = 0
    var culls = true
    var flipsBack = false
    var style: UInt8 = 0
    var set: UInt8 = 0

    func add(to raster: SceneRaster3D, _ view: SceneView3D) {
        var surface = RasterSurface3D(material: kind, roughness: roughness, metalness: metalness)
        (surface.culls, surface.flipsBack) = (culls, flipsBack)
        (surface.asciiStyle, surface.asciiSet) = (style, set)
        raster.add(mesh, transform, color: color, surface, view)
    }

    func write(to data: inout Data, previous: MeshData?) {
        data.matrix(transform)
        data.word(color)
        data.append(contentsOf: [kind, roughness, metalness, culls ? 1 : 0, flipsBack ? 1 : 0, style, set])
        if let previous, previous.vertices == mesh.vertices, previous.indices == mesh.indices {
            data.append(1)
            return
        }
        data.append(0)
        data.count(mesh.vertices.count)
        for v in mesh.vertices {
            data.vector(v.position)
            data.vector(MeshEntry.unpackedNormal(v.normal))
            data.word(v.color)
        }
        data.count(mesh.indices.count)
        for index in mesh.indices { data.word(index) }
    }
}


protocol Buffers {
    var pixels: [UInt8] { get }
    var asciiDepth: [Float] { get }
    var asciiInfo: [SIMD4<UInt8>] { get }
    var asciiSets: [F4] { get }
    var asciiTints: [F4] { get }
}

extension SceneRaster3D: Buffers {}

#if !DRIVER
final class Prepared: Buffers {
    var frame = RasterFrame3D()
    var pixels: [UInt8] = []
    var asciiDepth: [Float] = []
    var asciiInfo: [SIMD4<UInt8>] = []
    var asciiSets: [F4] = []
    var asciiTints: [F4] = []

    init(_ picture: Picture) {
        let (view, width, height) = (picture.view, picture.width, picture.height)
        frame.begin(view, width: width, height: height)
        if let maps = picture.maps {
            maps.paint(self, view, picture.draws[0])
        } else if let model = picture.model {
            model.paint(self, view)
        } else if let detail = picture.detail {
            detail.paint(self, view)
        }
        let lane = RasterLane3D(), size = width * height
        lane.resize(width: width, bands: frame.bands.count, ascii: view.ascii)
        lane.draw(frame, bands: stride(from: 0, to: frame.bands.count, by: 1))
        pixels = Array(lane.pixels.prefix(size * 4))
        if view.ascii {
            frame.asciiSets?.pad()
            asciiSets = frame.asciiSets?.sets ?? []
            asciiTints = frame.asciiSets?.tints ?? []
            asciiDepth = Array(lane.ascii.depth.prefix(size))
            asciiInfo = Array(lane.ascii.info.prefix(size))
        }
    }
}
#endif
extension Data {
    mutating func lights(_ view: SceneView3D) {
        let l = view.lighting
        vector(l.color)
        vector(l.ambient)
        vector(-l.direction)
        count(l.points)
        let p = l.pointPos, c = l.pointColor
        for (pos, color) in [(p.0, c.0), (p.1, c.1), (p.2, c.2), (p.3, c.3)].prefix(l.points) {
            vector(pos)
            vector(F3(color.x, color.y, color.z))
        }
        append(view.fog == nil ? 0 : 1)
        if let fog = view.fog { float(fog.near); float(fog.far) }
        vector(view.fogColor)
        float(view.atmosphere.mist)
        append(view.atmosphere.casts ? 1 : 0)
        if view.atmosphere.casts {
            vector(view.atmosphere.clouds)
            float(Float(view.phases.clouds.x)); float(Float(view.phases.clouds.y))
        }
        append(view.shadow == nil ? 0 : 1)
        if let shadow = view.shadow {
            matrix(shadow.matrix)
            float(shadow.texel)
            float(shadow.bias)
            float(view.shadows.strength)
            float(view.shadows.ambient)
        }
        float(view.vignette)
    }
}

func lighting(_ send: (Picture) -> Void) {
    func light(_ kind: Node3D.LightKind, _ color: F3, _ direction: F3, _ range: Float = 8) -> Node3D {
        let node = Node3D(Element(node: 0, kind: .rect, scope: .empty))
        (node.kind, node.lightKind, node.lightColor, node.intensity, node.direction, node.range) = (.light, kind, color, 1, direction, range)
        node.world = M3D.trs(direction, .zero, F3(repeating: 1))
        return node
    }
    let sun = light(.directional, F3(1, 0.5, 0), F3(0, 0, -1))
    let rear = light(.directional, F3(repeating: 1), F3(0, 0, 1))
    let ambient = light(.ambient, F3(repeating: 0.5), .zero)
    let point = light(.point, F3(0.3, 1, 0.5), F3(0, 0, 3), 4)
    let lights = [[], [sun], [rear], [ambient], [point], [sun, point, ambient], Array(repeating: point, count: 6)]
    let ball = Primitives.sphere(segments: 12, rings: 8)
    for (i, nodes) in lights.enumerated() {
        var view = camera(F3(0, 0, 10), size: 4)
        view.lighting = SceneLighting3D(nodes)
        let scale = M3D.trs(.zero, .zero, F3(repeating: 2))
        for kind: UInt8 in 1...2 {
            let front = Draw(mesh: Primitives.box(), transform: scale, kind: kind, roughness: 204, metalness: 255)
            send(Picture(width: 64, height: 64, view: view, draws: [front]))
            let mesh = Draw(mesh: ball, transform: scale, color: 0xff37_abd1, kind: kind, roughness: UInt8(i * 37), metalness: UInt8(i * 31))
            send(Picture(width: 91, height: 67, view: view, draws: [mesh]))
        }
    }
    let across = light(.directional, F3(0.8, 0.8, 0.7), F3(0.6, -0.8, 0))
    let floor = Draw(mesh: Primitives.plane(), transform: M3D.trs(F3(0, -0.6, 0), .zero, F3(20, 1, 20)), color: 0xff70_a2e1, kind: 1)
    let tilted = Draw(mesh: Primitives.box(), transform: M3D.trs(F3(-1, 0, 0), F3(15, 30, 0), F3(repeating: 1.2)), color: 0xff11_23cc, kind: 1)
    let polished = Draw(mesh: ball, transform: M3D.trs(F3(0.8, 0, 0), .zero, F3(repeating: 1.5)), color: 0xff5a_ff58, kind: 2, roughness: 152, metalness: 200)
    for flags in 0..<32 {
        var view = camera(F3(2, 3, 5))
        view.background = 0x92ee_4d7b
        view.lighting = SceneLighting3D([across, ambient, point])
        view.fogColor = F3(0.55, 0.16, 0.79)
        if flags & 1 != 0 { view.fog = (4, 9) }
        if flags & 2 != 0 {
            view.shadow = SceneShadows3D.fit(direction: view.lighting.direction, viewProj: view.viewProj, distance: 6, ortho: false, fogFar: nil)
            view.shadows.ambient = 0.70
        }
        if flags & 4 != 0 { view.atmosphere.clouds = F4(0.56, 2.5, 0.5, 0.8) }
        if flags & 8 != 0 { view.atmosphere.mist = 0.69 }
        view.ascii = flags & 16 != 0
        if !view.ascii && flags & 4 != 0 { view.vignette = 0.8 }
        send(Picture(width: 111, height: 89, view: view, draws: [floor, tilted, polished]))
    }
    for size in [(1, 1), (1, 100), (64, 65), (257, 256), (512, 410)] {
        var view = camera(F3(2, 3, 5))
        view.background = 0x80ab_aaff
        view.vignette = 1
        send(Picture(width: size.0, height: size.1, view: view, draws: [floor, tilted]))
    }
}

struct Picture {
    var width: Int
    var height: Int
    var view: SceneView3D
    var draws: [Draw] = []
#if !DRIVER
    var maps: LinearMaps?
    var model: ModelMaps?
    var detail: DetailCase?
#endif
    func paint(_ raster: SceneRaster3D) {
        precondition(raster.begin(view, width: width, height: height))
        for draw in draws { draw.add(to: raster, view) }
        raster.finish()
    }

#if !DRIVER
    func write(to data: inout Data) {
        data.count(width)
        data.count(height)
        data.word(view.background)
        data.append(view.ascii ? 1 : 0)
        data.vector(view.eye)
        data.matrix(view.viewProj)
        data.lights(view)
        data.count(draws.count)
        var previous: MeshData?
        for draw in draws {
            draw.write(to: &data, previous: previous)
            previous = draw.mesh
        }
        data.count(maps == nil ? 0 : 1)
        maps?.write(to: &data)
        data.count(model == nil ? 0 : model?.rig == nil ? 1 : 2)
        model?.write(to: &data, view)
        data.count(detail == nil ? 0 : 1)
        detail?.write(to: &data)
    }

    func send(_ raster: SceneRaster3D) {
        let image: Buffers
        if maps != nil || model != nil || detail != nil {
            image = Prepared(self)
        } else {
            paint(raster)
            image = raster
        }
        var data = Data()
        write(to: &data)
        var pixels = image.pixels
        if view.vignette > 0 { SceneVignette3D.apply(view.vignette, width: width, height: height, pixels: &pixels) }
        data.append(contentsOf: pixels)
        for z in image.asciiDepth { data.float(z) }
        for info in image.asciiInfo { data.append(contentsOf: [info.x, info.y, info.z, info.w]) }
        for value in image.asciiSets { data.vector(value) }
        for value in image.asciiTints { data.vector(value) }
        var size = Data()
        size.count(data.count)
        FileHandle.standardOutput.write(size)
        FileHandle.standardOutput.write(data)
    }
#endif

}

struct Random {
    var state: UInt64 = 7

    mutating func word() -> UInt32 {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return UInt32(state >> 32)
    }

    mutating func next() -> Float { Float(word() >> 8) / 16_777_216 }
    mutating func signed(_ reach: Float) -> Float { (next() * 2 - 1) * reach }
}

func camera(_ eye: F3, aspect: Float = 1, size: Float? = nil, fov: Float = 60, target: F3 = .zero) -> SceneView3D {
    var camera = SceneCamera3D(), view = SceneView3D()
    if let size { (camera.ortho, camera.size) = (true, size) }
    let lens = camera.projection(distance: simd_length(eye - target), aspect: aspect, fov: fov)
    view.viewProj = lens * M3D.lookAt(eye: eye, target: target)
    view.eye = eye
    return view
}

func triangle(_ a: F3, _ b: F3, _ c: F3) -> MeshData {
    var mesh = MeshData()
    mesh.vertices = [a, b, c].map { Vertex3D($0, F3(0, 0, 1), 0xffff_ffff) }
    mesh.indices = [0, 1, 2]
    return mesh
}

func geometry(_ send: (Picture) -> Void) {
    let red: UInt32 = 0xff00_00ff, green: UInt32 = 0xff00_ff00
    let box = Primitives.box(), ortho = camera(F3(0, 0, 10), size: 4)
    let near = Draw(mesh: box, transform: M3D.trs(F3(0.5, 0, 2), .zero, F3(repeating: 1)), color: green)
    let far = Draw(mesh: box, transform: M3D.trs(F3(0, 0, -2), .zero, F3(2, 2, 1)), color: red)
    for draws in [[near, far], [far, near]] { send(Picture(width: 64, height: 64, view: ortho, draws: draws)) }
    for size: Float in [4, 8, 16] {
        send(Picture(width: 256, height: 128, view: camera(ortho.eye, aspect: 2, size: size), draws: [Draw(mesh: box, color: red)]))
    }
    let lens = camera(.zero, fov: 90, target: F3(0, 0, -5))
    for distance: Float in [2, 4, 8] {
        let move = M3D.trs(F3(0, 0, -distance - 1), .zero, F3(repeating: 2))
        send(Picture(width: 64, height: 64, view: lens, draws: [Draw(mesh: box, transform: move, color: red)]))
    }
    for z: Float in [-129, -131] {
        let move = M3D.trs(F3(0, 0, z), .zero, F3(repeating: 1))
        send(Picture(width: 64, height: 64, view: ortho, draws: [Draw(mesh: box, transform: move, color: red)]))
    }
    for (a, b) in [(Float(0.09), Float(0.09)), (0.11, 0.11), (0, 0.2)] {
        let left = triangle(F3(-0.3, -0.3, -a), F3(0.3, -0.3, -a), F3(0.3, 0.3, -b))
        let right = triangle(F3(-0.3, -0.3, -a), F3(0.3, 0.3, -b), F3(-0.3, 0.3, -b))
        send(Picture(width: 64, height: 64, view: lens, draws: [Draw(mesh: left), Draw(mesh: right)]))
    }
    let plane = Draw(mesh: Primitives.plane(), transform: M3D.trs(.zero, .zero, F3(200, 1, 200)), color: green)
    send(Picture(width: 64, height: 64, view: camera(F3(0, 1, 0), target: F3(0, 1, -5)), draws: [plane]))
    let crossing = [Draw(mesh: triangle(F3(-2, -2, -1), F3(2, -2, 1), F3(0, 2, 0)), color: red),
                    Draw(mesh: triangle(F3(-2, -2, 1), F3(2, -2, -1), F3(0, 2, 0)), color: green)]
    var gradient = triangle(F3(-2, -2, 0), F3(6, -2, 0), F3(-2, 6, 0))
    (gradient.vertices[0].color, gradient.vertices[1].color, gradient.vertices[2].color) = (0xff00_0000, red, green)
    for ascii in [false, true] {
        var view = ortho
        view.ascii = ascii
        for draws in [crossing, [Draw(mesh: gradient)]] { send(Picture(width: 64, height: 64, view: view, draws: draws)) }
        for (width, height, bg) in [(1, 1, red), (1, 32, 0), (32, 1, green), (37, 90, 0x8000_00ff), (90, 37, 0), (400, 330, green), (457, 439, 0xffff_ffff)] {
            view.background = bg
            send(Picture(width: width, height: height, view: view))
            send(Picture(width: width, height: height, view: view, draws: [near, far]))
        }
        for value: Float in [.nan, .infinity, -.infinity, 1e30, -1e30, 0] {
            let degenerate = triangle(F3(value, 0, 0), F3(0, 1, 0), .zero)
            send(Picture(width: 8, height: 8, view: view, draws: [Draw(mesh: degenerate, culls: false)]))
        }
    }
    var ascii = SceneView3D()
    ascii.ascii = true
    ascii.eye = F3(0, 0, 8.25)
    ascii.background = 0x8000_00ff
    let tiny = Draw(mesh: triangle(F3(-0.125, -0.125, 0.25), F3(0.125, -0.125, 0.25), F3(0, 0.125, 0.25)), color: green, style: 3)
    let large = Draw(mesh: triangle(F3(-1, -1, 0.75), F3(1, -1, 0.75), F3(0, 1, 0.75)), color: red)
    for draws in [[tiny, large], [large, tiny], []] { send(Picture(width: 1, height: 1, view: ascii, draws: draws)) }
    ascii.viewProj = M4(columns: (F4(1, 0, 0, 0), F4(0, 1, 0, 0), F4(0, 0, -1, -1), F4(0, 0, -1, 0)))
    var slope = triangle(F3(-2, -2, -2), F3(2, -2, -2), F3(0, 8, -8))
    slope.vertices[0].normal = 127
    slope.vertices[1].normal = 127
    slope.vertices[2].normal = 127 << 8
    send(Picture(width: 1, height: 1, view: ascii, draws: [Draw(mesh: slope)]))
}

func randomScene(_ i: Int, _ random: inout Random) -> Picture {
    let width = 1 + Int(random.word() % 45), height = 1 + Int(random.word() % 47)
    let eye = F3(random.signed(2), random.signed(2), 3 + random.next() * 4)
    var view = camera(eye, aspect: Float(width) / Float(height), size: i % 3 == 0 ? 4 : nil)
    view.background = random.word()
    view.ascii = i % 4 == 0
    var picture = Picture(width: width, height: height, view: view)
    for j in 0..<Int(random.word() % 12) {
        func point() -> F3 { F3(random.signed(3), random.signed(3), random.signed(6)) }
        var mesh = triangle(point(), point(), point())
        if j % 3 == 1 {
            for k in mesh.vertices.indices {
                mesh.vertices[k].color = random.word()
                mesh.vertices[k].normal = random.word() & 0x00ff_ffff
            }
        }
        if j == 4 && i % 9 == 0 { mesh = Primitives.box() }
        let transform = M3D.trs(point() * 0.1, point() * 15, F3(1 + random.signed(0.8), 1, 1))
        let draw = Draw(mesh: mesh, transform: transform, color: random.word(), culls: j.isMultiple(of: 2),
                        flipsBack: j.isMultiple(of: 3), style: UInt8(j % 8))
        picture.draws.append(draw)
    }
    return picture
}

func denseGeometry(_ send: (Picture) -> Void) {
    let ball = Primitives.sphere(segments: 16, rings: 12)
    let ortho = camera(F3(0, 0, 5), size: 2)
    func sphere(_ x: Float, _ y: Float, _ z: Float, _ color: UInt32) -> Draw {
        Draw(mesh: ball, transform: M3D.trs(F3(x, y, z), .zero, F3(repeating: 1.5)), color: color)
    }
    let red = sphere(0, 0, 0, 0xff00_00ff)
    for step in -4...4 {
        let d = Float(step) * 0.25
        let blue = sphere(d, 0, d * 0.5, 0xffff_0000)
        for draws in [[red, blue], [blue, red]] {
            send(Picture(width: 91, height: 83, view: ortho, draws: draws))
        }
    }
    for (x, y): (Float, Float) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let edge = sphere(x, y, 2, 0xff00_ff00)
        send(Picture(width: 117, height: 131, view: ortho, draws: [red, edge]))
    }
    let thin = triangle(F3(-1, 0, 0), F3(1, 0, 0), F3(1, 0.0001, 0))
    var stack = triangle(F3(-1, -1, 0), F3(1, -1, 0), F3(0, 1, 0))
    stack.indices = Array(repeating: stack.indices, count: 4096).flatMap { $0 }
    send(Picture(width: 1, height: 1, view: ortho, draws: [Draw(mesh: stack), red]))
    send(Picture(width: 97, height: 81, view: ortho, draws: [Draw(mesh: thin), red]))
    for x: Float in [.nan, 1e30, -1e30] {
        let extreme = triangle(F3(x, 1, 0), F3(-1, -1, 0), F3(1, 0, 0))
        send(Picture(width: 79, height: 65, view: ortho, draws: [red, Draw(mesh: extreme)]))
    }
    for (width, height) in [(63, 57), (192, 145), (401, 251)] {
        var picture = workload(width: width, height: height, heavy: true)
        send(picture)
        picture.view = camera(F3(-1, 2, 5), aspect: Float(width) / Float(height))
        picture.draws.reverse()
        send(picture)
    }
}

func workload(width: Int, height: Int, heavy: Bool) -> Picture {
    var view = camera(F3(1, 2, 5), aspect: Float(width) / Float(height))
    view.background = 0xff40_2010
    let box = Primitives.box()
    var scene = Picture(width: width, height: height, view: view)
    if heavy {
        let ball = Primitives.sphere(segments: 16, rings: 12)
        var random = Random(state: 21)
        for z in 0..<3 {
            for y in -3...3 {
                for x in -5...5 {
                    let position = F3(Float(x) * 0.78, Float(y) * 0.78, Float(z) - 1)
                    let transform = M3D.trs(position, .zero, F3(repeating: 0.75))
                    scene.draws.append(Draw(mesh: ball, transform: transform, color: random.word() | 0xff00_0000))
                }
            }
        }
    } else {
        for x in -1...1 {
            let pose = M3D.trs(F3(Float(x) * 1.65, 0, 0), F3(20, 30, 0), F3(repeating: 1.4))
            scene.draws.append(Draw(mesh: box, transform: pose, color: [0xffcc_6600, 0xff11_ff22, 0xff22_3388][x+1]))
        }
    }
    return scene
}

#if DRIVER
try runDriver()
#else
struct LinearMaps {
    struct Image {
        var sprite: SceneSprite3D
        var wrap: Int
        var filter: Int
        var transform: F4

        func definition(_ name: String) -> GlossMap3D {
            let wraps = ["repeat", "mirror", "clamp", "zero"], filters = ["linear", "nearest", "trilinear"]
            var map = GlossMap3D(.record(LoomRecord(["asset": .string(name), "wrap": .string(wraps[wrap]),
                                                     "filter": .string(filters[filter])])))
            map.scale = SIMD2(transform.x, transform.y)
            map.offset = SIMD2(transform.z, transform.w)
            return map
        }

        func write(to data: inout Data) {
            let first = sprite.levels[0]
            data.count(first.width)
            data.count(first.height)
            for p in first.texels { data.append(contentsOf: [p.x, p.y, p.z, p.w]) }
            data.count(wrap)
            data.count(filter)
            data.vector(transform)
        }
    }

    var texture: Image?
    var glow: Image?
    var gloss: Gloss3D
    var lights: [Node3D]

    func paint(_ raster: Prepared, _ view: SceneView3D, _ draw: Draw) {
        let scene = Scene3DModel(), node = Node3D(Element(node: 0, kind: .rect, scope: .empty))
        node.become(.mesh, MeshEntry(draw.mesh))
        node.hasBounds = true
        node.lo = F3(repeating: -8)
        node.hi = F3(repeating: 8)
        node.instance = draw.transform
        node.color = draw.color
        var sprites: [String: SceneSprite3D] = [:], look = gloss
        if let texture { look.texture = texture.definition("base"); sprites["base"] = texture.sprite }
        if let glow { look.emissive = glow.definition("glow"); sprites["glow"] = glow.sprite }
        node.gloss = look
        scene.nodes = lights + [node]
        raster.frame.addLinear(scene, view, sprites)
        precondition(raster.frame.gloss?.surfaces.count == 1)
    }

    func write(to data: inout Data) {
        let source = SceneLights3D(lights)
        data.vector(source.ambient)
        data.vector(source.sun)
        data.vector(-source.direction)
        data.count(source.points.count)
        for point in source.points { data.vector(point.place); data.vector(point.color) }
        for map in [texture, glow] {
            data.count(map == nil ? 0 : 1)
            map?.write(to: &data)
        }
        data.float(gloss.emission)
        data.float(gloss.metalness)
        data.float(gloss.roughness)
        data.float(gloss.clearcoat)
        data.float(gloss.coatRoughness)
        data.float(gloss.fill)
        data.count(gloss.lit ? 1 : 0)
    }
}

func mapped() -> [Picture] {
    var random = Random(state: 0x41c7_7c56)
    func image(_ i: Int) -> LinearMaps.Image {
        let size = [(32, 32), (24, 7), (1, 1), (64, 16), (7, 3)][i % 5]
        var bgra: [UInt8] = []
        for _ in 0..<(size.0 * size.1) {
            let alpha = UInt8(truncatingIfNeeded: random.word())
            for _ in 0..<3 { bgra.append(UInt8(random.next() * Float(alpha))) }
            bgra.append(alpha)
        }
        let sprite = SceneSprite3D(width: size.0, height: size.1, bgra: bgra)!
        let scale: Float = i % 11 == 0 ? 1e9 : i % 7 == 0 ? 40 : 3
        let transform = F4(random.signed(scale), random.signed(scale), random.signed(1), random.signed(1))
        return LinearMaps.Image(sprite: sprite, wrap: i % 4, filter: i % 3, transform: transform)
    }
    var pictures: [Picture] = []
    for i in 0..<96 {
        var view = camera(F3(random.signed(0.4), 3, 1), aspect: 1.125, size: i % 4 == 0 ? 4 : nil)
        view.linear = true
        view.background = random.word()
        var gloss = Gloss3D()
        gloss.emission = 3 * random.next()
        gloss.metalness = random.next()
        gloss.roughness = random.next()
        gloss.clearcoat = max(0, random.signed(1))
        gloss.coatRoughness = random.next()
        gloss.fill = random.next()
        gloss.lit = i % 7 != 0
        var lights: [Node3D] = []
        for j in 0..<(i % 6) {
            let light = Node3D(Element(node: 0, kind: .rect, scope: .empty))
            light.kind = .light
            light.lightKind = j == 0 ? .directional : .point
            light.direction = simd_normalize(F3(random.signed(1), -1, random.signed(1)))
            light.intensity = 6 * random.next()
            light.range = 1 + 8 * random.next()
            light.lightColor = F3(random.next(), random.next(), random.next())
            light.world = M3D.trs(F3(random.signed(2), 2, random.signed(2)), .zero, F3(repeating: 1))
            lights.append(light)
        }
        let maps = LinearMaps(texture: i % 5 == 0 ? nil : image(i), glow: i % 7 == 0 ? nil : image(i + 11),
                              gloss: gloss, lights: lights)
        let mesh = i % 3 == 0 ? Primitives.sphere(segments: 10, rings: 8) : Primitives.plane()
        let pose = M3D.trs(.zero, F3(random.signed(16), random.signed(90), 0), F3(repeating: 2.5))
        let draw = Draw(mesh: mesh, transform: pose, color: random.word() | 0xff00_0000, kind: 2)
        var picture = Picture(width: 54, height: 48, view: view, draws: [draw])
        picture.maps = maps
        pictures.append(picture)
    }
    return pictures + models(&random)
}

struct ModelMaps {
    let asset: Model3DAsset
    let textures: [ModelPreviewPayload.Texture]
    var linear = false
    var rig: Node3D?

    func paint(_ raster: Prepared, _ view: SceneView3D) {
        let scene = Scene3DModel(), node = rig ?? Node3D(Element(node: 0, kind: .rect, scope: .empty))
        if rig == nil { node.become(.model) }
        node.modelAsset = asset
        node.hasBounds = true
        node.lo = asset.lo
        node.hi = asset.hi
        scene.nodes = [node]
        if linear {
            raster.frame.addLinear(scene, view, [:])
            precondition(raster.frame.gloss?.surfaces.isEmpty == false)
        } else {
            raster.frame.add(scene, view, RasterMaterials3D(), nil, nil)
            precondition(!raster.frame.surfaces.isEmpty)
        }
    }

    func write(to data: inout Data, _ view: SceneView3D) {
        if let node = rig {
            data.matrix(node.instance)
            data.vector(view.right)
            data.vector(view.up)
            data.append(node.asciiStyle)
            data.vector(F4(node.asciiExposure, node.asciiFill, node.asciiEdges ? 0 : 1, node.asciiDetail))
            data.vector(node.asciiTint)
            let pose = node.animPlayer?.skinMatrices ?? []
            data.count(pose.count)
            for transform in pose { data.matrix(transform) }
            let contacts = view.lighting.contacts
            data.count(contacts.count)
            let packed = contacts.packed
            for i in 0..<(contacts.count * 8) { data.float(packed[i]) }
        }
        data.count(linear ? 1 : 0)
        data.count(textures.count)
        for image in textures {
            data.count(image.width)
            data.count(image.height)
            data.append(image.pixels)
        }
        data.count(asset.submeshes.count)
        for mesh in asset.submeshes {
            let paint = asset.material(at: mesh.materialIndex)
            data.word(paint.packedColor)
            data.append(contentsOf: [paint.materialKind, paint.roughness, paint.metalness, paint.isDoubleSided ? 1 : 0])
            data.count(paint.textureIndex + 1)
            data.count(paint.normalIndex + 1)
            data.float(paint.normalScale)
            data.count(paint.finishIndex + 1)
            data.word(paint.wrap.u.rawValue)
            data.word(paint.wrap.v.rawValue)
            data.vector(paint.emission.color)
            data.count(Int(paint.emission.texture) + 1)
            data.word(paint.emission.wrap.u.rawValue)
            data.word(paint.emission.wrap.v.rawValue)
            switch paint.coverage {
            case .opaque: data.count(0)
            case let .mask(cutoff): data.count(1); data.float(cutoff)
            case .blend: data.count(2)
            }
            if rig != nil {
                data.append(mesh.hasCards ? 1 : 0)
                data.append(mesh.isSkinned ? 1 : 0)
            }
            data.count(mesh.vertices.count)
            for v in mesh.vertices {
                data.vector(F3(v.px, v.py, v.pz))
                data.vector(F3(v.nx, v.ny, v.nz))
                data.word(linear ? 0xffff_ffff : ~v.pad1)
                data.float(v.u)
                data.float(v.v)
                if rig != nil {
                    for joint in [v.j0, v.j1, v.j2, v.j3] { data.word(UInt32(joint)) }
                    data.vector(F4(v.w0, v.w1, v.w2, v.w3))
                    data.word(v.pad0)
                }
            }
            data.count(mesh.indices.count)
            for index in mesh.indices { data.word(index) }
        }
    }
}

func models(_ random: inout Random) -> [Picture] {
    typealias Payload = ModelPreviewPayload
    var result: [Picture] = []
    for i in 0..<72 {
        var view = camera(F3(0, 0, 5), size: i % 3 == 0 ? nil : 4)
        view.background = random.word()
        let w = i % 2 == 0 ? 7 : 16, h = i % 2 == 0 ? 3 : 16
        var images: [Payload.Texture] = []
        for index in 0..<3 {
            var rgba = Data()
            for p in 0..<(w * h) {
                let alpha = index != 0 || p % 4 == 0 ? UInt8.max : UInt8(truncatingIfNeeded: random.word())
                for _ in 0..<3 { rgba.append(UInt8(random.next() * Float(alpha))) }
                rgba.append(alpha)
            }
            images.append(Payload.Texture(width: w, height: h, pixels: rgba))
        }
        let wraps: [Payload.Wrap.Mode] = [.repeat, .clamp, .mirror]
        let wrap = Payload.Wrap(u: wraps[i % 3], v: wraps[(i / 3) % 3])
        var materials: [Payload.Material] = [], meshes: [Payload.Mesh] = []
        let layers = i == 71 ? 24 : 1 + i % 4
        for j in 0..<layers {
            let mode = i == 71 ? 2 : (i / 4 + j) % 3
            let coverage: Payload.Coverage = mode == 0 ? .opaque : mode == 1 ? .mask(cutoff: 0.5) : .blend
            let lit: Payload.Lighting = i % 5 == 1 ? .lambert : i % 5 == 3 ? .constant : .physicallyBased
            let color = F4(random.next(), random.next(), random.next(), mode == 2 && i % 3 != 0 ? 0.6 : 1)
            let emission = Payload.Emission(color: i % 3 == 1 ? F3(0.2, 0.3, 0.5) : .zero, texture: i % 2 == 1 ? 2 : -1)
            let mapped = lit != .constant
            let mat = Payload.Material(color: color, metalness: random.next(), roughness: random.next(),
                                       texture: i % 6 == 0 ? -1 : 0, lighting: lit, isDoubleSided: i % 2 != 0,
                                       coverage: coverage, wrap: wrap, emission: emission,
                                       normalTexture: mapped && i % 4 != 0 ? 1 : -1, normalScale: 0.75,
                                       finishTexture: mapped && i % 3 != 0 ? 2 : -1)
            materials.append(mat)
            let side: Float = i == 71 ? 1.99 : 1 + 0.8 * random.next(), z = random.signed(1)
            let points: [Float] = [-side, -side, z, side, -side, z, side, side, z, -side, side, z]
            let order: [UInt32] = i % 2 != 0 && j % 2 != 0 ? [2, 1, 0, 3, 2, 0] : [0, 1, 2, 0, 2, 3]
            let uv: [Float] = [-0.25, -0.1, 2.2, 0, 2.2, 1.3, -0.25, 1.3]
            let red: [UInt8] = [255, 0, 0, 255], green: [UInt8] = [0, 255, 0, mode == 0 ? 255 : 128]
            let colors = i % 3 == 0 ? red + green + green + red : []
            meshes.append(Payload.Mesh(positions: points, normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
                                       texcoords: uv, indices: order, material: Int32(j), colors: colors))
        }
        let payload = Payload(meshes: meshes, materials: materials, textures: images)
        let asset = try! Model3DAsset(id: "glazing", payload: payload)
        var picture = Picture(width: 64, height: 64, view: view)
        picture.model = ModelMaps(asset: asset, textures: images)
        result.append(picture)
        if i % 3 == 2 {
            picture.model?.linear = true
            picture.view.linear = true
            result.append(picture)
        }
    }
    return result
}

func unlitModels() -> [Picture] {
    typealias Payload = ModelPreviewPayload
    let picture = Payload.Texture(width: 1, height: 1, pixels: Data([255, 255, 255, 255]))
    var random = Random(state: 0x3a21_90ff)
    return (0..<96).map { index in
        let i = index % 4
        let wrap = i == 1 ? Payload.Wrap(u: .clamp, v: .repeat) : .init()
        let emission = Payload.Emission(color: .zero, texture: i == 2 ? 0 : -1, wrap: i == 3 ? Payload.Wrap(u: .mirror, v: .clamp) : .init())
        let material = Payload.Material(color: F4(random.next(), random.next(), random.next(), 1), metalness: 0, roughness: 1, texture: -1, lighting: .constant,
                                        isDoubleSided: true, wrap: wrap, emission: emission)
        let mesh = Payload.Mesh(positions: [-3, -2, 2, 3, -3, 1, 2, 3, -4, -3, 2, -2], normals: Array(repeating: [0, 0, 1], count: 4).flatMap { $0 },
                                texcoords: [], indices: [0, 1, 2, 0, 2, 3], material: 0)
        let asset = try! Model3DAsset(id: "unlit", payload: Payload(meshes: [mesh], materials: [material], textures: [picture]))
        var view = camera(F3(-1.8, -1.6, 5), size: 6)
        view.fog = (3.4, 6.9)
        view.fogColor = F3(0.2, 0.14, 0.53)
        var result = Picture(width: 160, height: 160, view: view)
        result.model = ModelMaps(asset: asset, textures: [picture])
        return result
    }
}

func rigged(_ send: (Picture) -> Void) {
    typealias Payload = ModelPreviewPayload
    let skeleton = Payload.Skeleton(joints: [
        .init(name: "root", parentIndex: -1, bindTranslation: F3(-0.2, 0.1, 0.3)),
        .init(name: "left", parentIndex: 0, bindRotation: F4(0, 0.28, 0, 0.96)),
        .init(name: "right", parentIndex: 0, bindTranslation: F3(0.7, 0.2, 0.4), bindScale: F3(1.1, 0.8, 1.5)),
        .init(name: "tip", parentIndex: 2, bindRotation: F4(0, 0, 0.6, 0.8))
    ])
    var random = Random(state: 6328)
    let normals: [Float] = Array(repeating: [0, 0, 1], count: 4).flatMap { $0 }
    let quad: [UInt32] = [0, 1, 2, 0, 2, 3]
    let backdrop = Payload.Mesh(positions: [-3, -3, -1, 3, -3, -1, 3, 3, -1, -3, 3, -1],
                                normals: normals, texcoords: [], indices: quad, material: 1)
    let wall = Payload.Material(color: F4(1, 0.93, 0.84, 1), metalness: 0, roughness: 1, texture: -1,
                                lighting: .lambert, isDoubleSided: false)
    for i in 0..<48 {
        let cards = i % 3 != 0, skins = i % 3 != 1, shadows = i & 4 != 0
        let offsets: [Float] = [-0.8, -0.5, 0.8, -0.5, 0.8, 0.5, -0.8, 0.5]
        let positions: [Float] = cards ? Array(repeating: 0, count: 12) : [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0]
        let joints: [UInt16] = Array(repeating: [0, 1, 2, 3], count: 4).flatMap { $0 }
        let weights: [Float] = [1, 0, 0, 0, 0.75, 0.25, 0, 0, 0.1, 0.2, 0.3, 0.4, 0, 0, 0.8, 0.2]
        let mesh = Payload.Mesh(positions: positions, normals: normals, texcoords: [], indices: quad, material: 0,
                                jointIndices: skins ? joints : [], jointWeights: skins ? weights : [], cards: cards ? offsets : [])
        let material = Payload.Material(color: F4(0.16, 0.7, 0.4, 1), metalness: 0.32, roughness: 0.61, texture: -1,
                                        lighting: i % 2 == 0 ? .lambert : .physicallyBased, isDoubleSided: i % 5 == 1)
        let payload = Payload(meshes: shadows ? [mesh, backdrop] : [mesh], materials: [material, wall],
                              textures: [], skeleton: skins ? skeleton : nil)
        let asset = try! Model3DAsset(id: "rig", payload: payload)
        let node = Node3D(Element(node: 0, kind: .rect, scope: .empty))
        node.become(.model)
        if skins { node.animPlayer = AnimationPlayer3D(asset: asset) }
        node.instance = M3D.trs(F3(random.signed(0.3), random.signed(0.3), 0),
                                F3(random.signed(23), random.signed(33), random.signed(45)), F3(1.2, 0.85, 1))
        node.asciiStyle = UInt8(i % 8)
        node.asciiExposure = 1.5
        node.asciiFill = random.next()
        node.asciiEdges = i % 2 == 0
        node.asciiDetail = Float(1 + i % 4)
        node.asciiTint = F4(0.6, -0.1, 0.05, random.next())
        let eye = F3(random.signed(3), random.signed(2), 5)
        var view = camera(eye, size: i % 2 == 0 ? 5 : nil)
        view.right = simd_normalize(simd_cross(F3(0, 1, 0), eye))
        view.up = simd_cross(simd_normalize(eye), view.right)
        view.ascii = i & 8 != 0
        if skins && i & 2 != 0 {
            node.modelAsset = asset
            node.hasBounds = true
            node.lo = F3(-0.4, -1, 0.25)
            node.hi = F3(0.4, 1, 1.05)
            let point = Node3D(Element(node: 1, kind: .rect, scope: .empty))
            point.become(.light)
            point.lightKind = .point
            point.range = 8
            point.lightColor = F3(0.95, 0.82, 0.64)
            point.intensity = 1.2
            point.world = M3D.trs(F3(0.3, 1, 3), .zero, F3(repeating: 1))
            view.lighting = SceneLighting3D(i & 1 == 0 ? [node] : [node, point], contactTarget: .zero)
            precondition(view.lighting.contacts.count == 1)
        }
        if shadows {
            view.shadow = SceneShadows3D.fit(direction: view.lighting.direction, viewProj: view.viewProj,
                                             distance: 7, ortho: i % 2 == 0, fogFar: nil)
        }
        send(Picture(width: 96, height: 96, view: view, model: ModelMaps(asset: asset, textures: [], rig: node)))
    }
}

struct DetailCase {
    var scene = Scene3DModel()
    var panels: [PanelQuad3D] = []
    var grass: [(Node3D, GlyphGrass3D)] = []
    var particles: [(ParticleCard3D, Bool)] = []
    var sprite: SceneSprite3D?
    var terrain: MeshEntry?
    var mesh: MeshData?
    var transform = M3D.identity
    var color: UInt32 = 0xff8a4c31
    var motion: Float = 0
    var frost: Float = 0
    var wetness: Float = 0
    var masks: [UInt8: [UInt8]] = [:]
    var linear = false

    func paint(_ raster: Prepared, _ view: SceneView3D) {
        var view = view
        (view.frost, view.wetness) = (frost, wetness)
        if let entry = terrain, let tile = entry.rasterData {
            var surface = RasterSurface3D(material: 1, roughness: 128, metalness: 0)
            surface.asciiStyle = 2
            raster.frame.add(tile, M3D.identity, color: 0xffff_ffff, surface, view)
        }
        if let mesh {
            let atlas = RasterGlyphs3D()
            atlas.begin(scene, view) { text, _, _, _ in masks[text.utf8.first ?? 0] }
            raster.frame.glyphs = atlas
            var surface = RasterSurface3D(material: 3, roughness: 128, metalness: 0)
            (surface.glyph, surface.cutout, surface.motion) = (0, atlas.cutout(0), motion)
            raster.frame.add(mesh, transform, color: color, surface, view)
        }
        if !grass.isEmpty || !particles.isEmpty {
            let cards = RasterCards3D()
            cards.begin(raster.frame)
            let mask: SceneGlyph3D = { text, _, _, _ in masks[text.utf8.first ?? 0] }
            cards.addGrass(grass, scene, view, &raster.frame, mask: mask)
            var area = max(1 << 20, raster.frame.width * raster.frame.height) * 32
            for (p, lit) in particles {
                let key = Int(p.code)
                var surface = RasterSurface3D(material: lit ? 1 : 0, roughness: 0, metalness: 0)
                surface.receives = false
                guard let glyph = cards.glyph(key, codes: scene.glyphCodes, mask: mask),
                      let card = RasterCard3D(origin: p.centre + (p.along - p.across) * 0.5, across: p.across,
                                              down: -p.along, tint: F4(p.color, 1), surface: cards.add(surface),
                                              glyph: glyph, glyphShare: p.isNarrow ? ParticleFlight3D.narrowShare : 1,
                                              projection: view.viewProj, half: raster.frame.half) else { continue }
                cards.add(card, key: key, within: &area, size: raster.frame.half * 2)
            }
            raster.frame.cards = cards
        }
        if !panels.isEmpty { raster.frame.addPanels(panels, view) }
        if let sprite { raster.frame.addEmitters(scene, view, ["spark": sprite]) }
    }

    func write(to data: inout Data) {
        data.float(Float(scene.time))
        data.float(frost)
        data.float(wetness)
        data.count(linear ? 1 : 0)
        data.count(masks.count)
        for code in masks.keys.sorted() {
            data.append(code)
            data.append(contentsOf: masks[code]!)
        }
        if let terrain, let words = terrain.terrainPage?.terrainWords ?? terrain.terrainWords {
            data.count(terrain.packedQuads ? 1 : 2)
            data.word(terrain.vertexOffset)
            data.count(words.count)
            for word in words { data.word(word) }
        } else {
            data.count(0)
        }
        data.count(mesh == nil ? 0 : 1)
        if let mesh {
            data.count(mesh.vertices.count)
            for v in mesh.vertices {
                data.vector(v.position)
                data.vector(MeshEntry.unpackedNormal(v.normal))
                data.word(v.color)
            }
            data.count(mesh.indices.count)
            for i in mesh.indices { data.word(i) }
            data.matrix(transform)
            data.word(color)
            data.float(motion)
            let g = scene.glyphTable[0]
            data.vector(g.cellFillGrain)
            data.vector(g.countSparseInk)
            for i in 0..<Int(g.countSparseInk.x) { data.append(UInt8(RasterGlyphs3D.slot(g, i))) }
            data.vector(g.extra)
            data.vector(g.live)
        }
        data.count(grass.count)
        for (node, field) in grass {
            data.matrix(node.instance)
            data.word(node.color)
            data.append(node.asciiStyle)
            data.float(field.sway)
            data.vector(field.live.gpu)
            data.count(field.cards.count)
            for blade in field.cards {
                data.vector(F3(blade.x, blade.y, blade.z))
                data.float(blade.height)
                data.word(blade.color)
                data.word(blade.glyph)
            }
        }
        data.count(particles.count)
        for (p, lit) in particles {
            data.vector(p.centre)
            data.vector(p.across)
            data.vector(p.along)
            data.vector(p.color)
            data.append(contentsOf: [p.code, lit ? 1 : 0, p.isNarrow ? 1 : 0])
        }
        data.count(panels.count)
        for panel in panels {
            data.matrix(panel.world)
            data.word(panel.node.color)
            data.float(panel.bevel)
            data.float(panel.node.panelShade)
            data.append(contentsOf: [panel.isLit ? 1 : 0, panel.node.asciiStyle])
            data.count(panel.picture.width)
            data.count(panel.picture.height)
            for p in panel.picture.texels { data.append(contentsOf: [p.x, p.y, p.z, p.w]) }
        }
        data.count(sprite == nil ? 0 : 1)
        if let sprite, let emitter = scene.emitterNodes.first?.emitter {
            let image = sprite.levels[0]
            data.count(image.width)
            data.count(image.height)
            for p in image.texels { data.append(contentsOf: [p.x, p.y, p.z, p.w]) }
            data.count(emitter.additive ? 1 : 0)
            data.count(emitter.facing == nil ? 0 : 1)
            if let n = emitter.facing { data.vector(n) }
            data.count(emitter.count)
            for instance in emitter.instances() {
                data.vector(instance.place.vector)
                data.vector(instance.motion.vector)
                data.vector(instance.color.vector)
                data.vector(instance.extra.vector)
            }
        }
    }
}

func details() -> [Picture] {
    var random = Random(state: 221)
    var pictures: [Picture] = []
    func node() -> Node3D { Node3D(Element(node: 0, kind: .rect, scope: .empty)) }
    func mask(_ code: UInt8) -> [UInt8] {
        var image: [UInt8] = []
        for y in 0..<64 {
            for x in 0..<40 {
                let ink = code == 45 ? abs(y - 32) < 6 : code == 61 ? abs(abs(y - 32) - 10) < 4 :
                    abs(x - (code == 65 ? y / 2 : 32 - y / 2) - 4) < 5
                image.append(ink ? 255 : 0)
            }
        }
        return image
    }
    let masks: [UInt8: [UInt8]] = [45: mask(45), 61: mask(61), 65: mask(65), 66: mask(66)]
    for i in 0..<144 {
        let mode = i % 6
        let variable = i / 6
        var detail = DetailCase()
        let eye = mode == 5 ? F3(0.5, 3, 1.1) : F3(random.signed(0.6), random.signed(0.8), 4)
        var view = camera(eye, aspect: 1.25, size: variable % 2 == 0 ? 4 : nil)
        view.background = random.word()
        view.ascii = mode < 3 && variable % 4 >= 2
        detail.scene.time = Double(Float(i) * 0.125)
        if mode == 0 || mode == 2 || (mode == 3 && variable % 3 == 1) {
            for j in 0...variable % 2 {
                let panel = node()
                panel.color = random.word() | 0xff00_0000
                panel.asciiStyle = 5
                panel.material = UInt8(variable % 2)
                panel.panelShade = random.next()
                let rot = F3(random.signed(20), random.signed(75), random.signed(15))
                let pose = M3D.trs(F3(Float(j) * 0.65, 0, Float(j) * 0.5), rot, F3(2.4, 1.8, 1))
                let colors: [SIMD4<UInt8>] = [SIMD4(255, 0, 0, 255), SIMD4(0, 90, 0, 90), SIMD4(0, 0, 1, 1), SIMD4(0, 0, 0, 0)]
                let image = PanelPicture3D(width: 2, height: 2, extent: CGSize(width: 2, height: 2), texels: colors)!
                let bevel: Float = variable % 3 == 0 ? 0 : random.next() * 0.48
                detail.panels.append(PanelQuad3D(node: panel, world: pose, bevel: bevel, picture: image))
            }
        }
        if mode == 1 || mode == 2 {
            detail.masks = masks
            let field = node()
            field.instance = M3D.trs(F3(0, -0.9, 0), .zero, F3(1, 1.3, 1))
            field.asciiStyle = 2
            let spec = LoomRecord(["area": .list([.int(4), .int(3)]), "height": .double(0.75), "seed": .int(i),
                                   "patches": .int(0), "glyphs": .string("AB"), "live": .bool(variable % 3 != 0)])
            detail.grass.append((field, GlyphGrass3D(spec: .record(spec), budget: 80, codes: detail.scene.glyphCodes)))
            for k in 0..<8 {
                let p = ParticleCard3D(centre: F3(random.signed(1.5), random.signed(1.2), random.signed(1.5)),
                                       across: F3(0.7, random.signed(0.3), 0), along: F3(random.signed(0.3), 0.85, 0.2),
                                       color: F3(random.next(), random.next(), 1), code: k % 2 == 0 ? 65 : 66, isNarrow: k % 3 == 0)
                detail.particles.append((p, k % 2 == 0))
            }
        }
        if mode == 3 {
            let color = random.word() | 0x8000_0000
            var spec: [String: Value] = [
                "image": .string("spark"), "seed": .int(i + 1), "frames": .list([.int(2), .int(1)]), "fps": .int(3),
                "rate": .int(21), "life": .list([.int(1), .int(3)]), "velocity": .list([.double(0.5), .int(2)]),
                "area": .list([.int(3), .int(1), .int(2)]), "angle": .list([.double(-180 / Double(Float.pi)), .double(180 / Double(Float.pi))]),
                "size": .list([.double(0.12), .double(0.55)]), "stretch": .double(variable % 2 == 0 ? 0 : 0.47),
                "blend": .string(variable % 4 >= 2 ? "additive" : "alpha"), "color": .string(String(format: "#%08x", color.byteSwapped))
            ]
            if variable % 3 == 0 { spec["facing"] = .list([.double(0.7), .double(0.2), .int(1)]) }
            let emitter = Emitter3D(.record(LoomRecord(spec)))
            emitter.advance(0.5, world: M3D.identity, budget: 16)
            let source = node()
            source.emitter = emitter
            detail.scene.emitterNodes = [source]
            var bgra: [UInt8] = []
            for _ in 0..<(32 * 16) {
                let alpha = UInt8(truncatingIfNeeded: random.word())
                for _ in 0..<3 { bgra.append(UInt8(random.next() * Float(alpha))) }
                bgra.append(alpha)
            }
            detail.sprite = SceneSprite3D(width: 32, height: 16, bgra: bgra)!
            detail.linear = variable % 3 == 2
            view.linear = detail.linear
        }
        if mode >= 4 {
            detail.masks = masks
            detail.frost = random.next()
            detail.wetness = random.next()
            detail.motion = random.next()
            var g = GlyphGPU()
            let water = mode == 5
            g.cellFillGrain = F4(0.18, 0.22, 0.2, 0.6)
            g.countSparseInk = F4(2, 0.15, 1.5, water ? 4 : 0)
            g.codes = SIMD4(0x4241, 0, 0, 0)
            g.live = F4(2.7, 0.6, 1.3, 1)
            g.extra = F4(variable % 2 == 1 ? 0.42 : 0, 0.5, 0.8, 0)
            detail.scene.hasWater = water
            detail.scene.glyphTable = [g]
            detail.mesh = water ? Primitives.plane() : Primitives.box()
            detail.transform = M3D.trs(.zero, F3(0, Float(i), 0), F3(2.4, 2.2, 2.4))
        }
        var picture = Picture(width: 80, height: 64, view: view)
        picture.detail = detail
        pictures.append(picture)
    }
    for i in 0..<16 {
        let blocks = i % 2 == 0
        let height = LoomRecord(["case": .string("noise"), "amplitude": .double(0.8), "scale": .double(0.53), "seed": .int(i + 7)])
        let grid = TerrainGrid(LoomRecord(["size": .list([.int(32), .int(32)]), "style": .string(blocks ? "blocks" : "smooth"),
                                           "cell": .double(0.1), "step": .double(0.08), "height": .record(height),
                                           "colors": .list([.list([.int(0), .string("#381962")]), .list([.int(1), .string("#eaf882")])])]), trust: .app)
        let tile = TerrainTile(grid, chunk: 0)
        var detail = DetailCase()
        if blocks {
            detail.terrain = tile.blockEntry()
        } else {
            var words = [UInt32](repeating: 17, count: i)
            let entry = tile.appendSmooth(to: &words)
            let page = MeshEntry(lo: .zero, hi: .zero, triangles: entry.triangles)
            page.terrainWords = words
            page.geometry = .smoothPage
            entry.terrainPage = page
            entry.vertexOffset = UInt32(i)
            detail.terrain = entry
        }
        var view = camera(F3(random.signed(2.5), 3, 2.5), aspect: 1.25, size: i % 3 == 0 ? 4 : nil)
        view.ascii = i % 4 >= 2
        view.background = random.word()
        var picture = Picture(width: 120, height: 96, view: view)
        picture.detail = detail
        pictures.append(picture)
    }
    return pictures
}

let raster = SceneRaster3D()
let args = Array(CommandLine.arguments.dropFirst())
if args.first == "compare" {
    for value in args.dropFirst(2) where !value.hasPrefix("--") {
        guard let strength = Float(value) else { throw CocoaError(.fileReadCorruptFile) }
        var view = SceneView3D()
        view.background = 0xffab_35ee
        view.vignette = strength
        Picture(width: 5, height: 7, view: view).send(raster)
    }
    if args.contains("--panel-limits") {
        let image = PanelPicture3D(width: 1, height: 1, extent: CGSize(width: 1, height: 1), texels: [SIMD4(220, 100, 50, 255)])!
        for value in [Float.nan, .infinity, -.infinity] {
            for (shade, bevel) in [(value, 0), (0.25, value)] as [(Float, Float)] {
                let panel = Node3D(Element(node: 0, kind: .rect, scope: .empty))
                panel.color = 0xffffffff
                panel.panelShade = shade
                var detail = DetailCase()
                detail.panels = [PanelQuad3D(node: panel, world: M3D.identity, bevel: bevel, picture: image)]
                var picture = Picture(width: 16, height: 16, view: camera(F3(0, 0, 3), aspect: 1, size: 2))
                picture.detail = detail
                picture.send(raster)
            }
        }
    }
    geometry { $0.send(raster) }
    denseGeometry { $0.send(raster) }
    lighting { $0.send(raster) }
    for picture in mapped() { picture.send(raster) }
    for picture in unlitModels() { picture.send(raster) }
    for picture in details() { picture.send(raster) }
    if args.contains("--padded-terrain") {
        for picture in details() {
            guard let entry = picture.detail?.terrain, entry.packedQuads, var words = entry.terrainWords else { continue }
            let offset = 2 * (TerrainGrid.chunkSide + 1) + 1
            words.insert(.max, at: Int(words[offset]))
            words[offset] += 1
            entry.terrainWords = words
            picture.send(raster)
        }
    }
    rigged { $0.send(raster) }
    var random = Random()
    for i in 0..<(Int(args[1]) ?? 0) { randomScene(i, &random).send(raster) }
} else {
    let moving = args[3].hasSuffix("-turn")
    let picture = workload(width: Int(args[1])!, height: Int(args[2])!, heavy: args[3].hasPrefix("heavy"))
    var turned = picture
    if moving {
        let aspect = Float(turned.width) / Float(turned.height)
        turned.view = camera(F3(-1, 2, 5), aspect: aspect)
        turned.view.background = picture.view.background
    }
    #if FORCE_LANES
    raster.forcedLanes = Int(args[4])
    #endif
    if args.first == "scene" {
        picture.send(raster)
        if moving { turned.send(raster) }
    } else {
        let runs = Int(args[5])!
        for frame in 0..<3 { (frame % 2 == 0 ? picture : turned).paint(raster) }
        var times: [UInt64] = []
        for frame in 0..<runs {
            let start = DispatchTime.now().uptimeNanoseconds
            (frame % 2 == 0 ? turned : picture).paint(raster)
            times.append(DispatchTime.now().uptimeNanoseconds - start)
        }
        print(times.sorted()[runs / 2], raster.bytes)
    }
}
#endif

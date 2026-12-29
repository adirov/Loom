@testable import Loom3D
import LoomSIMD

struct RasterFrame3D {
    private var geometry = RasterMaterialFrame3D()
    var clear = SIMD4<UInt8>(0, 0, 0, 0)
    var light = RasterLight3D()
    var asciiSets: AsciiNodeSets?
    var firstPanel = UInt32.max
    var panels: [PanelPaint3D] = []
    var drawnTriangles = 0

    var width: Int {
        get { geometry.width }
        set { geometry.width = newValue }
    }
    var height: Int {
        get { geometry.height }
        set { geometry.height = newValue }
    }
    var vertices: [RasterVertex3D] {
        get { geometry.vertices }
        _modify { yield &geometry.vertices }
    }
    var triangles: [RasterTriangle3D] {
        get { geometry.triangles }
        _modify { yield &geometry.triangles }
    }
    var bands: [[UInt32]] { geometry.bands }
    var half: SIMD2<Float> { geometry.half }
    var surfaces: [RasterSurface3D] { geometry.surfaces }

    mutating func add(_ indices: ArraySlice<UInt32>, base: Int, _ surface: RasterSurface3D) {
        geometry.add(indices, base: base, surface)
    }

    mutating func begin(_ view: SceneView3D, width: Int, height: Int) {
        geometry.begin(width: width, height: height)
        drawnTriangles = 0
        asciiSets = view.ascii ? AsciiNodeSets() : nil
        firstPanel = .max
        panels.removeAll(keepingCapacity: true)
        let background = ScenePluginPolicy.premultipliedClearRGBA(packedBGRA: view.background)
        func byte(_ part: Double) -> UInt8 { UInt8((part * 255).rounded()) }
        clear = SIMD4(byte(background.r), byte(background.g), byte(background.b), view.ascii ? 255 : byte(background.a))
        var light = RasterLight3D()
        if view.lighting.ambient != .zero || view.lighting.points > 0 { light.contacts = view.lighting.contacts }
        light.eye = F4(view.eye, 0)
        light.towardsSun = F4(-view.lighting.direction, 0)
        light.sun = F4(view.lighting.color, 0)
        light.ambient = F4(view.lighting.ambient, 0)
        let positions = view.lighting.pointPos, colors = view.lighting.pointColor
        for (position, color) in [(positions.0, colors.0), (positions.1, colors.1), (positions.2, colors.2), (positions.3, colors.3)].prefix(view.lighting.points) {
            light.points.append((F4(position.x, position.y, position.z, 0), position.w, F4(color.x, color.y, color.z, 0)))
        }
        light.fogColor = F4(view.fogColor, 0)
        light.mist = view.atmosphere.mist
        if let fog = view.fog {
            light.fogStart = fog.near
            light.fogDepth = max(fog.far - fog.near, 1e-3)
        }
        if let projection = view.shadow {
            let map = self.light.shadow ?? RasterShadow3D()
            map.begin(projection)
            light.shadow = map
            light.shadows = view.shadows
        }
        self.light = light
    }

    mutating func add(_ data: MeshData, _ instance: M4, color: UInt32, _ surface: RasterSurface3D, _ view: SceneView3D) {
        let base = vertices.count, whole = view.viewProj * instance, tint = RasterMaterialFrame3D.unpacked(color), turn = RasterMaterialFrame3D.normals(instance)
        let (c0, c1, c2, c3) = whole.columns, (m0, m1, m2, m3) = instance.columns
        var lastNormal: UInt32?, lastColor: UInt32?, packed = F3.zero, normal = F3.zero, color = F4.zero
        for v in data.vertices {
            let clip = c0 * v.x + c1 * v.y + c2 * v.z + c3, world = m0 * v.x + m1 * v.y + m2 * v.z + m3
            if lastNormal != v.normal {
                lastNormal = v.normal
                packed = MeshEntry.unpackedNormal(v.normal)
                normal = turn.0 * packed.x + turn.1 * packed.y + turn.2 * packed.z
            }
            if lastColor != v.color {
                lastColor = v.color
                let own = RasterMaterialFrame3D.unpacked(v.color)
                color = F4(own.x * tint.x, own.y * tint.y, own.z * tint.z, own.w)
            }
            let vertex = RasterVertex3D(clip: clip, world: F3(world.x, world.y, world.z), normal: normal, color: color, half: half)
            vertices.append(vertex)
        }
        add(data.indices[...], base: base, surface)
    }

    mutating func add(_ scene: Scene3DModel, _ view: SceneView3D, _ materials: RasterMaterials3D, _ mask: SceneGlyph3D?, _ cached: RasterCards3D?) {
        let planes = M3D.frustumPlanes(view.viewProj)
        for node in scene.nodes where node.hasBounds && node.visible && node.shown && M3D.boxVisible(planes, node.lo, node.hi, margin: 0) {
            let surface = RasterSurface3D(material: node.material, roughness: node.roughness, metalness: node.metalness)
            if let mesh = node.deformedMesh ?? node.mesh, let data = mesh.rasterData, data.triangles <= view.triangles - drawnTriangles {
                drawnTriangles += data.triangles
                add(data, node.instance, color: node.color, surface, view)
            } else if let asset = node.modelAsset, let part = node.modelPart, part.triangles <= view.triangles - drawnTriangles {
                drawnTriangles += part.triangles
                for piece in part.pieces where asset.submeshes.indices.contains(piece.submesh) {
                    let sub = asset.submeshes[piece.submesh]
                    let shape = node.animPlayer?.morphed(submesh: piece.submesh)?.vertices ?? sub.vertices
                    var mesh = MeshData()
                    let range = piece.indexStart..<piece.indexStart + piece.indexCount
                    guard let local = sub.compact(range, shape, { v in
                        mesh.vertices.append(Vertex3D(F3(v.px, v.py, v.pz), F3(v.nx, v.ny, v.nz), ~v.pad1))
                    }) else { continue }
                    mesh.indices = local
                    add(mesh, node.instance, color: node.color, surface, view)
                }
            }
        }
    }
}

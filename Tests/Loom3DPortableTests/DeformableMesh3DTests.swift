@testable import Loom3D
import LoomSIMD
import XCTest

final class DeformableMesh3DTests: XCTestCase {
    private func models() throws -> [P3Deformable] {
        let stage = try SceneStage("""
        Scene3D(gravity: [0, -9.8, 0]) {
            Mesh(.box).size([3, 0.1, 0.1]).position([0, 3, 0]).body3d(.rope, particles: 24, pinned: true, tear: 1.3).id("rope")
            Mesh(.box).size([0.1, 3, 0.1]).position([4, 3, 0]).body3d(.chain, particles: 12).id("chain")
            Mesh(.box).size([2, 2, 0.1]).position([8, 3, 0]).body3d(.cloth, particles: 30, pinned: true, tear: 1.3).id("cloth")
            Mesh(.sphere).size([1, 1, 1]).position([12, 3, 0]).body3d(.soft, particles: 24).id("soft")
        }.frame(height: 300)
        """)
        let models = try XCTUnwrap(stage.physics).deformables
        XCTAssertEqual(models.map(\.node.id), ["rope", "chain", "cloth", "soft"])
        return models
    }

    private func reference(_ model: P3Deformable, alpha: Float) -> MeshData {
        let body = model.body, isCloth = body.kind == .cloth, white = Primitives.white
        let points = body.positions.indices.map { body.sample($0, alpha: alpha) }
        var data = MeshData()
        if body.kind == .rope || body.kind == .chain {
            for edge in body.edges where edge.intact && edge.b == edge.a + 1 {
                let a = points[edge.a], b = points[edge.b]
                guard simd_length_squared(b - a) > 0.00000001 else { continue }
                let unit = simd_normalize(b - a)
                let first = simd_normalize(simd_cross(unit, abs(unit.y) < 0.9 ? F3(0, 1, 0) : F3(1, 0, 0)))
                let ring = [first, simd_cross(unit, first), -first, -simd_cross(unit, first)]
                for i in 0..<4 {
                    let u = ring[i] * body.radius, v = ring[(i + 1) % 4] * body.radius
                    data.quad(a + u, a + v, b + v, b + u, simd_normalize(u + v), (white, white, white, white))
                }
            }
        } else {
            let faces = body.activeTriangles
            for sign in isCloth ? [Float(1), -1] : [1] {
                let base = UInt32(data.vertices.count)
                for i in points.indices {
                    var normal = F3.zero
                    for f in faces where f.x == i || f.y == i || f.z == i {
                        normal += simd_cross(points[f.y] - points[f.x], points[f.z] - points[f.x])
                    }
                    let unit = simd_length_squared(normal) > 1e-12 ? simd_normalize(normal) : F3(0, 0, 1)
                    data.vertices.append(Vertex3D(points[i], unit * sign, white))
                }
                for f in faces { data.indices += (sign > 0 ? [f.x, f.y, f.z] : [f.z, f.y, f.x]).map { UInt32($0) + base } }
            }
        }
        data.computeBounds()
        return data
    }

    private func words(_ p: F3) -> [UInt32] { [p.x.bitPattern, p.y.bitPattern, p.z.bitPattern] }

    private func check(_ model: P3Deformable, _ what: String, line: UInt = #line) throws {
        for alpha in [Float(0), 0.37, 1] {
            model.draw(alpha: alpha)
            let expected = reference(model, alpha: alpha), data = try XCTUnwrap(model.mesh.data), name = "\(model.node.id) \(what) \(alpha)"
            XCTAssertEqual(data.vertices.flatMap { words($0.position) + [$0.normal, $0.color] },
                           expected.vertices.flatMap { words($0.position) + [$0.normal, $0.color] }, name, line: line)
            XCTAssertEqual(data.indices, expected.indices, name, line: line)
            XCTAssertEqual(words(model.mesh.lo) + words(model.mesh.hi), words(expected.lo) + words(expected.hi), name, line: line)
            XCTAssertEqual(model.mesh.triangles, expected.triangles, name, line: line)
            let points = model.body.positions.indices.map { model.body.sample($0, alpha: alpha) }
            XCTAssertEqual(words(model.node.bodyPos), words(points.reduce(.zero, +) / Float(points.count)), name, line: line)
        }
    }

    func testMeshesFollowMovingAndTornBodies() throws {
        for model in try models() {
            let whole = try XCTUnwrap(model.mesh.data).indices.count
            var torn = 0
            for step in 0..<120 {
                if step == 30 { model.body.kick(F3(6, 4, 9)) }
                model.body.step(gravity: F3(0, -9.8, 0), project: { p, _, _ in step == 60 && p.y < 2.5 ? p + F3(0, -2, 0.5) : p })
                torn += model.body.torn
                try check(model, "step \(step)")
            }
            let tears = model.node.id == "rope" || model.node.id == "cloth"
            XCTAssertEqual(torn > 0, tears, model.node.id)
            XCTAssertEqual(try XCTUnwrap(model.mesh.data).indices.count < whole, tears, model.node.id)
        }
    }

    func testMeshesOfCollapsedBodiesComeBack() throws {
        for model in try models() {
            let whole = try XCTUnwrap(model.mesh.data).indices.count
            for step in 0..<12 {
                model.body.step(gravity: .zero, project: { p, _, _ in step % 4 == 1 ? F3(p.x, 1, 0) : step % 4 == 2 ? F3(1, 1, -0.0) : p })
                try check(model, "collapse \(step)")
            }
            let points = model.body.positions
            var next = 0
            model.body.step(gravity: .zero, project: { _, _, _ in
                next += 1
                return points[next % points.count] + F3(Float(next % 7), Float(next % 5), Float(next % 3))
            })
            try check(model, "spread")
            if model.node.id == "chain" { XCTAssertEqual(try XCTUnwrap(model.mesh.data).indices.count, whole) }
        }
    }
}

import LoomSIMD

struct ParticleRanks3D {
    private(set) var draws: [(node: Node3D, rank: Float)] = []

    var collisionReach: Float? {
        var reach: Float?
        for draw in draws {
            guard let spec = draw.node.particles, spec.collide else { continue }
            reach = max(reach ?? 0, max(spec.area.x, spec.area.z) / 2)
        }
        return reach
    }

    mutating func rank(_ scene: Scene3DModel, camera: F3, planes: [F4]) {
        draws.removeAll(keepingCapacity: true)
        let speed = simd_length(scene.sceneWindVelocity * scene.gust)
        for n in scene.particleNodes where n.shown {
            guard let spec = n.particles, spec.count > 0 else { continue }
            let rank: Float
            if spec.followCamera {
                rank = -1
            } else {
                let box = spec.bounds(centre: n.worldPosition + spec.at, windSpeed: speed)
                guard Scene3DModel.visible(planes, box.lo, box.hi, margin: 0) else { continue }
                rank = simd_length(simd_clamp(camera, box.lo, box.hi) - camera)
            }
            var k = draws.count
            if k >= ParticlesSpec3D.maxSystems {
                guard let last = draws.last, rank < last.rank else { continue }
                draws.removeLast()
                k -= 1
            }
            draws.append((n, rank))
            while k > 0 && draws[k - 1].rank > rank {
                draws.swapAt(k - 1, k)
                k -= 1
            }
        }
    }

    func forEachSystem(in scene: Scene3DModel, heights: ParticleHeights3D?, _ body: (ParticlesSpec3D, ParticlesGPU) -> Void) {
        var budget = scene.particleBudget
        for draw in draws {
            guard let spec = draw.node.particles else { continue }
            let count = min(spec.count, budget)
            guard count > 0 else { continue }
            budget -= count
            let centre = (spec.followCamera ? scene.particleCentre : draw.node.worldPosition) + spec.at
            body(spec, ParticlesGPU(spec, count: count, centre: centre, windVelocity: scene.sceneWindVelocity * scene.gust, heights: spec.collide ? heights : nil))
        }
    }
}

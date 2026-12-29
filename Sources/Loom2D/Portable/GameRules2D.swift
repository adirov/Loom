import Foundation
import LoomCore
import LoomGame
import LoomSIMD

protocol P2GameDrawing: AnyObject {
    func remove()
}

class LoomGameRules2D {
    struct Sprite {
        let element: Element
        var spec: Value = .null
        var sheet: LoomSpriteSheet
        var atlas: String
        var animator = LoomSpriteAnimator(clip: 0)
        var clip: String?
        var flip: Bool?
        var playing = true
        var drawing: P2GameDrawing?
    }

    var clock = LoomFixedClock(hz: 120), tickEvery = Int.max, fixedTicking = false
    var declaredLayers: [String] = [], layerNames: [String] = []
    var worldSize: CGSize?
    var controllers: [P2Controller] = []
    private var controllerIndices: [Int32: Int] = [:]
    private(set) var heldInput = LoomPlatformerInput()
    var heldKeys: Set<String> = [] {
        didSet { heldInput = P2Controller.input(held: heldKeys) }
    }
    var notes: [(String, [Value])] = []
    var camera: P2Camera?, rig = LoomCameraRig()
    var cameraShown = CGPoint(x: CGFloat.nan, y: CGFloat.nan), cameraZoomShown: CGFloat = 1, cameraSizeShown = CGSize.zero
    var sprites: [Sprite] = [], spriteIndex: [ObjectIdentifier: Int] = [:]
    var arts: [String: LoomPixelArt] = [:]

    var wantsClock: Bool {
        !controllers.isEmpty || fixedTicking || sprites.contains(where: Self.animates) || camera?.motion.moving == true
    }

    private static func animates(_ sprite: Sprite) -> Bool {
        guard sprite.playing, sprite.animator.speed > 0, !sprite.animator.finished, sprite.sheet.clips.indices.contains(sprite.animator.clip) else { return false }
        return sprite.sheet.clips[sprite.animator.clip].isAnimated
    }

    var atlasArea: Int { arts.values.reduce(0) { $0 + $1.width * $1.height } }
    func holdsAtlas(_ key: String) -> Bool { arts[key] != nil }

    func bits(_ v: Value?) -> UInt32? {
        LoomGameValues.layerBits(v, names: &layerNames, limit: 29)
    }

    func controllerIndex(_ body: Int32) -> Int? {
        controllerIndices[body]
    }

    func setController(_ controller: P2Controller) {
        if let index = controllerIndices[controller.body] {
            controllers[index] = controller
        } else {
            controllerIndices[controller.body] = controllers.count
            controllers.append(controller)
        }
    }

    func removeController(_ body: Int32) {
        guard let index = controllerIndices.removeValue(forKey: body) else { return }
        controllers.remove(at: index)
        for shifted in index..<controllers.count {
            controllerIndices[controllers[shifted].body] = shifted
        }
    }
}

#if !LOOM_ANDROID_DEMO
import CLoomHost
import Foundation
import Loom2D
import Loom3D
import LoomCore
import LoomUI

final class Scenes {
    private final class Shown {
        private struct Sprite {
            let file: UInt32?
            let width: Int
            let bgra: [UInt8]
            let sheet: SceneSprite3D
        }

        weak var element: Element?
        let driver: SceneDriver3D
        private var sprites: [String: Sprite] = [:]
        private var used: [String: Sprite] = [:]
        private var scratch: [UInt8] = []
        var turn = -1
        var image: UInt32?
        var rate = 0.0
        var steppedAt: Double?
        var cancelFrames: (() -> Void)?

        init(_ element: Element, _ driver: SceneDriver3D) {
            self.element = element
            self.driver = driver
            driver.glyphProvider = { text, width, height, style in
                switch style {
                case let .ascii(bold): return SceneGlyphs.mask(text, width, height, bold)
                case let .surface(weight): return SceneGlyphs.surfaceMask(text, width, height, weight)
                }
            }
        }

        func rest() {
            cancelFrames?()
            (cancelFrames, rate) = (nil, 0)
        }

        func draw(width: Int, height: Int, screen: Screen, size: CGSize, scale: Double) -> Bool {
            let images = screen.images
            var remaining = Scenes.spritePixelLimit
            let changed = driver.draw(width: width, height: height, element: { [self] id in
                element.flatMap { screen.painter.portableFills.textures.elements.sheet(id, for: $0, scale: scale, in: screen.painter) }
            }, sprite: { [self] name in
                let host = images.host?(name, size)
                if let next = host?.next { screen.painter.pace(next) }
                guard let id = host?.id ?? images.bitmap(name) else { return nil }
                let w = Int(loom_image_width(id)), h = Int(loom_image_height(id))
                guard SceneSprite3D.accepts(width: w, height: h), w * h <= remaining else { return nil }
                let count = w * h * 4
                let known = sprites[name]
                if host == nil, let known, known.file == id, known.width == w, known.bgra.count == count {
                    used[name] = known
                } else {
                    if scratch.count != count { scratch = [UInt8](repeating: 0, count: count) }
                    guard loom_image_copy(id, &scratch, count) else { return nil }
                    if host != nil, let known, known.file == nil, known.width == w, known.bgra == scratch {
                        used[name] = known
                    } else {
                        guard let sheet = SceneSprite3D(width: w, height: h, bgra: scratch) else { return nil }
                        used[name] = Sprite(file: host == nil ? id : nil, width: w, bgra: scratch, sheet: sheet)
                        scratch = []
                    }
                }
                remaining -= w * h
                return used[name]?.sheet
            })
            swap(&used, &sprites)
            used.removeAll(keepingCapacity: true)
            if sprites.isEmpty { scratch = [] }
            return changed
        }

        func release() {
            rest()
            if let image { loom_image_close(image) }
            (image, steppedAt) = (nil, nil)
            sprites.removeAll()
            scratch = []
            driver.release()
        }

        deinit { release() }
    }

    static let frameRates = [60.0, 30, 20, 10]
    static let longestSide = 2048.0
    private static let spritePixelLimit = 4_194_304
    private static let shareOfTime = 0.5
    private static let terrainPatience = 20.0

    unowned let screen: Screen
    let panels: ScenePanels?
    private var shown: [Shown] = []
    var pendingLayout = false
    private weak var pressed: Shown?
    private var isHeld = false
    private var pointer: CGPoint?
    let gameKeys: LoomGameKeys
    private let handlers: Set<String>
    private var capturing: Bool { GlassHost.capturing || screen.clock.usesRecordedTime }
    private let materials: [String: LoomShaderProgram]

    init(_ screen: Screen) {
        self.screen = screen
        panels = SceneDriver3D.holdsPanels(screen.document) ? ScenePanels(screen) : nil
        materials = SceneDriver3D.materials(in: screen.document)
        handlers = Set(screen.document.handlers.map(\.name))
        gameKeys = LoomGameKeys(screen.document, hearsKeyUp: false)
    }

    var isShown: Bool { shown.contains { $0.image != nil || screen.drawsRustPage && screen.fieldIsVisible($0.element) } }
    var first: SceneDriver3D? { shown.first?.driver }
    var isRunning: Bool { screen.drawsRustPage || screen.runtime.pageSession != nil ? screen.hostedPage?.observe([.string("sceneMotion")])?.firstFlag == true : shown.contains { $0.cancelFrames != nil } }

    func install(in libraries: LoomLibraries) -> LoomLibraries {
        LoomStandardLibrary.scopedPluginQueries["g3d.keys"] = { _, origin in (origin as? Screen)?.scenes?.gameKeys.list ?? .null }
        return SceneDriver3D.installingPhysics(in: libraries, for: screen.document, scenes: { [weak self] in
            guard let self else { return [] }
            if self.pendingLayout { self.sync() }
            return self.shown.map(\.driver)
        }, redraw: { loom_host_redraw() })
    }

    private var models: LoomModelAssetSource? {
        #if os(macOS)
        screen.models
        #else
        screen.hostingView?.models ?? screen.models
        #endif
    }

    private func driver() -> SceneDriver3D {
        let parameters = screen.document.handlers.first { $0.name == "animationEvent" }?.parameters ?? 1
        let driver = SceneDriver3D(trust: screen.runtime.trust, materials: materials, models: models, handlers: handlers,
                                   animationEventParameters: parameters) { [weak screen] name, args in
            _ = screen?.runtime.handle(name, args)
        }
        driver.modelsArrived = { loom_host_redraw() }
        return driver
    }

    func sync() {
        pendingLayout = false
        let found = SceneDriver3D.containers(in: screen.runtime.root, keeping: shown.first?.element)
        shown = found.map { element in
            shown.first { $0.element === element } ?? Shown(element, driver())
        }
        let drivesClock = screen.physicsSimulation?.drivesDocumentClock != true
        for (index, element) in found.enumerated() {
            shown[index].driver.sync(element, primary: index == 0 && drivesClock)
        }
        panels?.hold(shown.first?.driver, of: found.first)
    }

    func paint(_ element: Element, _ canvas: Canvas, _ bounds: CGRect, _ radii: Radii, turn: Int, visible: Area) {
        guard let scene = shown.first(where: { $0.element === element }), canvas.t.area(bounds).touches(visible) else { return }
        scene.turn = turn
        let magnitude = canvas.t.magnitude * canvas.scale, width = Double(bounds.width) * magnitude, height = Double(bounds.height) * magnitude
        guard width >= 1, height >= 1, width.isFinite, height.isFinite else { return }
        let fit = min(1, Self.longestSide / max(width, height))
        panels?.paint(in: scene.driver, backing: canvas.scale)
        if capturing { scene.driver.finishTerrain(within: Self.terrainPatience) }
        let screen = screen, time = screen.painter.time
        func show() {
            if scene.draw(width: max(1, Int((width * fit).rounded())), height: max(1, Int((height * fit).rounded())), screen: screen, size: bounds.size, scale: canvas.scale) {
                let image = scene.image ?? loom_image_create()
                scene.image = image
                let pixels = scene.driver.pixels
                _ = loom_image_show(image, UInt32(scene.driver.width), UInt32(scene.driver.height), pixels, pixels.count)
            }
            if let image = scene.image { _ = canvas.image(image, bounds, picture: bounds, radii, time: 0, tint: nil) }
        }
        guard !capturing, scene.driver.wantsClock, scene.driver.movesAlone else {
            scene.steppedAt = nil
            return show()
        }
        let refused = screen.painter.refused { elapsed in
            if let last = scene.steppedAt { scene.driver.advance(time + elapsed - last) }
            show()
            scene.steppedAt = scene.driver.wantsClock && !RenderWindows.current.isOccluded ? time + elapsed : nil
            return scene.steppedAt.map { _ in 1 / Self.frameRate(drawMs: scene.driver.drawMs) }
        }
        if refused != nil { scene.steppedAt = nil }
    }

    func finish(turn: Int? = nil, moving: Bool = false) {
        for scene in shown {
            guard turn == nil || scene.turn == turn else {
                scene.release()
                panels?.release(from: scene.driver)
                continue
            }
            if turn == nil { scene.driver.look() }
            let runs = turn == nil ? moving : scene.driver.wantsClock
            guard runs, scene.steppedAt == nil else { scene.rest(); continue }
            let rate = turn == nil || capturing ? Self.frameRates[0] : Self.frameRate(drawMs: scene.driver.drawMs)
            guard rate != scene.rate else { continue }
            scene.rest()
            scene.rate = rate
            scene.cancelFrames = screen.loomFrames(maxFps: rate) { [weak screen, weak scene] dt in
                if turn != nil { scene?.driver.advance(dt) }
                else if let screen, !screen.drawing { _ = screen.hostedPage?.advanceSlots(at: screen.clock.advanced) }
            }
        }
        updateHover()
    }

    static func frameRate(drawMs: Double) -> Double {
        let limit = shareOfTime * 1000 / max(drawMs, 0.001), slowest = frameRates[frameRates.count - 1]
        return frameRates.first { $0 <= limit } ?? slowest / (slowest / limit).rounded(.up)
    }

    private func target(at point: CGPoint) -> (scene: Shown, local: CGPoint)? {
        guard let (element, local) = screen.hit(point, { $0.kind == .scene3D || (Screen.interactive($0) || $0.style.physics != .null) && panels?.letsPointerThrough($0) != true }),
              let scene = shown.first(where: { $0.element === element }) else { return nil }
        return (scene, local)
    }

    func press(at point: CGPoint) -> Bool {
        isHeld = true
        pressed = nil
        guard let hit = target(at: point) else { return false }
        pressed = hit.scene
        if screen.drawsRustPage { return screen.hostedPage?.physicsPointer(0, point, scene: hit.scene.element) == true }
        guard hit.scene.driver.press(at: point, local: hit.local, canTap: handlers.contains("tap3d")) else { return false }
        loom_host_redraw()
        return true
    }

    func drag(to point: CGPoint) {
        pointer = point
        guard let scene = pressed else { return }
        if screen.drawsRustPage {
            if screen.hostedPage?.physicsPointer(1, point, scene: scene.element) == true { loom_host_redraw() }
            return
        }
        let local = scene.element.flatMap { screen.inside(point, of: $0) }
        if scene.driver.drag(to: point, local: local) { loom_host_redraw() }
    }

    func release(at point: CGPoint) { endPress(at: point) }

    func cancelPress() { if isHeld { endPress(at: nil) } }

    private func endPress(at point: CGPoint?) {
        isHeld = false
        if screen.drawsRustPage, let scene = pressed {
            pressed = nil
            _ = screen.hostedPage?.physicsPointer(point == nil ? 8 : 2, point ?? .zero, scene: scene.element)
        } else if let scene = pressed {
            pressed = nil
            let result = scene.driver.release(at: point) { origin in
                guard let hit = target(at: origin), hit.scene === scene else { return nil }
                return hit.local
            }
            if let tap = result.tap { _ = screen.runtime.handle("tap3d", tap) }
            if result.endedGrab { loom_host_redraw() }
        }
        if updateHover() { loom_host_redraw() }
    }

    func hover(_ point: CGPoint?) -> Bool {
        let entered = pointer == nil && point != nil && handlers.contains("hover3d")
        pointer = point
        return updateHover() || entered
    }

    @discardableResult
    private func updateHover() -> Bool {
        guard handlers.contains("hover3d"), !isHeld else { return false }
        let over = pointer.flatMap(target)
        var changed = false
        for scene in shown.filter({ $0 !== over?.scene }) + shown.filter({ $0 === over?.scene }) {
            if screen.drawsRustPage {
                let point = scene === over?.scene ? pointer : nil
                if screen.hostedPage?.physicsPointer(3, point ?? CGPoint(x: -1, y: -1), scene: scene.element) == true { changed = true }
                continue
            }
            guard let arguments = scene.driver.updateHover(blocked: false, local: { scene === over?.scene ? over?.local : nil }) else { continue }
            _ = screen.runtime.handle("hover3d", arguments)
            changed = true
        }
        return changed
    }
}
#endif

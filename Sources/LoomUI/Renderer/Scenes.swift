#if !LOOM_ANDROID_DEMO
import CLoomHost
import Foundation
import Loom2D
import Loom3D
import LoomCore
import LoomUI

final class Scenes {
    private final class Shown {
        weak var element: Element?
        let driver: SceneDriver3D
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

        deinit {
            cancelFrames?()
            driver.release()
        }
    }

    unowned let screen: Screen
    let panels: ScenePanels?
    private var shown: [Shown] = []
    var pendingLayout = false
    private weak var pressed: Shown?
    private var isHeld = false
    private var pointer: CGPoint?
    let gameKeys: LoomGameKeys
    private let handlers: Set<String>
    private let materials: [String: LoomShaderProgram]

    init(_ screen: Screen) {
        self.screen = screen
        panels = SceneDriver3D.holdsPanels(screen.document) ? ScenePanels() : nil
        materials = SceneDriver3D.materials(in: screen.document)
        handlers = Set(screen.document.handlers.map(\.name))
        gameKeys = LoomGameKeys(screen.document, hearsKeyUp: false)
    }

    var isShown: Bool { screen.drawsRustPage && shown.contains { screen.fieldIsVisible($0.element) } }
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

    func finish(moving: Bool) {
        for scene in shown {
            scene.driver.look()
            if moving {
                guard scene.cancelFrames == nil else { continue }
                scene.cancelFrames = screen.loomFrames(maxFps: 60) { [weak screen] _ in
                    if let screen, !screen.drawing { _ = screen.hostedPage?.advanceSlots(at: screen.clock.advanced) }
                }
            } else if let cancel = scene.cancelFrames {
                cancel()
                scene.cancelFrames = nil
            }
        }
        updateHover()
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

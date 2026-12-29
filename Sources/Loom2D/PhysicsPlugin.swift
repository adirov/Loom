import Foundation
import LoomCore
import LoomGame
import LoomSIMD
import LoomUI

extension Loom2D {
    private static var installed = false

    public static func install() {
        guard !installed else { return }
        installed = true
        LoomPlugins.register { view, document in
            LoomPhysicsPlugin.applies(to: document) ? LoomPhysicsPlugin(view: view) : nil
        }
        registerFunctions()
    }

    public static var forceLayerParticles = false
}

extension LoomView: LoomPhysicsHost {
    public var physicsSimulation: LoomPhysicsSimulation? { presentsPageScenes ? nil : plugin(LoomPhysicsPlugin.self) }

    public func physicsPoint(_ point: CGPoint, in container: Element) -> CGPoint? {
        (container.renderObject as? LoomPluginLayer)?.convert(point, from: contentLayer)
    }

    public var pixelsPerPoint: CGFloat { window?.backingScaleFactor ?? 2 }
    public var physicsTheme: LoomTheme { theme }
    public var isPhysicsFocused: Bool { LoomPhysicsPlugin.focused(self) }
    public var hasPhysicsWindow: Bool { window != nil }

    public func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters? { beginLetters(element) }

    public func handlePhysics(_ name: String, _ arguments: [Value]) { _ = handle(name, arguments) }
}

extension LoomRopeShape: P2RopeDrawing {}
extension LoomDeformableShape: P2DeformableDrawing {}

extension LoomPhysicsSimulation.JointRecord {
    var rope: LoomRopeShape? { drawing as? LoomRopeShape }
}

public final class LoomPhysicsPlugin: LoomPhysicsSimulation, LoomPage2D {
    package var usesPageScene: Bool { view?.presentsPageScenes == true }
    package let pagePhysicsEvents: [Value]
    weak var view: LoomView?
    private lazy var layered = LoomGame2D()
    override var game: LoomGame2D { layered }
    var particleRenderer: P2ParticleRenderer?
    var movesHostedViews = false
    var focusObservers: [NSObjectProtocol] = []
    @_spi(Benchmark) public var isFocused: (LoomView) -> Bool = LoomPhysicsPlugin.focused
    private var pausedAnimations = false
    let usesCamera: Bool

    init(view: LoomView) {
        self.view = view
        let doc = view.runtime.document
        pagePhysicsEvents = doc.handlers.map(\.name).filter { $0.hasPrefix("physics") || ["collide", "sensor", "arrive", "settle", "land", "jump"].contains($0) }.map(Value.string)
        usesCamera = !view.presentsPageScenes && doc.nodes.contains { n in
            n.props.contains { p in
                guard p.key == .physics else { return false }
                if case let .constant(.record(r)) = p.value { return r["camera"] != nil }
                return p.value != .constant(.null)
            }
        }
        super.init(host: view, document: doc, pointerTime: LoomTraceClock.uptime)
        pageCall = { [weak view] in view?.sceneCall($0, $1, $2) }
        uptimeNanoseconds = { DispatchTime.now().uptimeNanoseconds }
    }

    deinit {
        focusObservers.forEach { NotificationCenter.default.removeObserver($0) }
    }

    var secondaries: [LoomPhysicsPlugin] { followers.compactMap { $0 as? LoomPhysicsPlugin } }

    public var needs: LoomPluginNeeds { !usesPageScene && (usesBodies || usesCamera) ? [.transforms, .hitMapping] : [] }
    public var transformOrder: Int { 100 }
    public var ownsPose: Bool { true }

    public func detach(_ view: LoomView) { detach() }
    public func didRender(_ view: LoomView) { if !view.presentsPageScenes { sync() } }
    public func didScroll(_ view: LoomView, _ scroll: Element) { for w in worlds { w.scrolled(scroll) } }

    override func makeSecondary(_ host: LoomPhysicsHost) -> LoomPhysicsSimulation {
        guard let view else { return super.makeSecondary(host) }
        let made = LoomPhysicsPlugin(view: view)
        made.isFocused = isFocused
        made.uptimeNanoseconds = uptimeNanoseconds
        return made
    }

    override func detachExtras() {
        if config.pauseAnimations { view?.loomPauseAnimationsWhenHidden(in: nil) }
        for r in records { r.rope?.remove() }
        super.detachExtras()
    }

    override func containerLeft() {
        if config.pauseAnimations { view?.loomPauseAnimationsWhenHidden(in: nil) }
        if !game.sprites.isEmpty { startIfNeeded() }
    }

    override func containerFound(_ c: Element) {
        guard let view else { return }
        if pausedAnimations && !config.pauseAnimations { view.loomPauseAnimationsWhenHidden(in: nil) }
        pausedAnimations = config.pauseAnimations
        super.containerFound(c)
        if config.pauseAnimations { view.loomPauseAnimationsWhenHidden(in: c.renderObject as? LoomPluginLayer) }
        movesHostedViews = view.pluginHasHostedViews(in: c)
    }

    override func spriteDrawing() -> P2GameDrawing? { LoomSpriteLayer() }
    override func showSprite(_ i: Int) { attachSpriteLayer(i) }
    override func loadAtlas(_ key: String, _ pixels: LoomPixelArt?) {
        if game.atlases[key] == nil, let pixels { game.atlases[key] = Self.image(pixels) }
    }
    override func showCamera(_ view: P2CameraView?) -> Bool { moveContent(view) }

    override func finishElements() {
        guard !deformables.isEmpty else { return super.finishElements() }
        LoomLayerTransaction.begin(animated: false)
        super.finishElements()
        LoomLayerTransaction.commit()
    }

    override func finishSync() { if !portableLetterSets.isEmpty { syncPortableLetters() } }

    override func restingFrameChanged() {
        guard game.camera != nil else { return }
        LoomLayerTransaction.begin(animated: false)
        applyCamera(1)
        LoomLayerTransaction.commit()
    }

    override func isPlain(_ e: Element) -> Bool { !(view?.hasLocalTransform(e) ?? false) }

    override func bodyAdded(_ e: Element) {
        if let l = e.renderObject as? LoomPluginLayer, l.opacity == 0 { l.opacity = Float(e.style.opacity) }
    }

    override func bodyReleased(_ b: Body) {
        guard let l = b.element.renderObject as? LoomPluginLayer, b.shown else { return }
        LoomLayerTransaction.begin(animated: false)
        l.transform = view?.localTransform(b.element) ?? LoomPluginLayerPose.identity
        LoomLayerTransaction.commit()
    }

    override func bodyPlaced(_ e: Element) {
        LoomLayerTransaction.begin(animated: false)
        view?.refreshTransform(e)
        LoomLayerTransaction.commit()
    }

    override func hideBrokenBody(_ e: Element) { (e.renderObject as? LoomPluginLayer)?.opacity = 0 }

    override func pressPoint(_ p: CGPoint) -> CGPoint? {
        guard let view, let l = container?.renderObject as? LoomPluginLayer else { return nil }
        let q = l.convert(p, from: view.contentLayer)
        guard l.bounds.contains(q) else { return nil }
        return contentPoint(CGPoint(x: q.x - l.bounds.minX, y: q.y - l.bounds.minY))
    }

    override func pointerWillPress() {
        guard let view else { return }
        if handlers.contains("key") || handlers.contains("keyUp") || drivesKeys, view.window?.firstResponder !== view { view.window?.makeFirstResponder(view) }
    }

    override func ropeDrawing(_ record: JointRecord) -> P2RopeDrawing? {
        guard let host = container?.renderObject as? LoomPluginLayer else { return nil }
        let color = record.color.flatMap(ColorRef.init).flatMap { view?.theme.colorOrNil($0) }
        return LoomRopeShape(width: CGFloat(record.linkWidth), color: color ?? view?.theme.colorOrNil(.token("secondaryText")), in: host)
    }

    override func ropeReleased(_ rope: P2RopeDrawing) {
        LoomLayerTransaction.begin(animated: false)
        rope.remove()
        LoomLayerTransaction.commit()
    }

    override func isHostFocused() -> Bool { view.map(isFocused) ?? false }
    override func hasHostWindow() -> Bool { view?.window != nil }

    override func canEmitParticles() -> Bool { container?.renderObject is LoomPluginLayer }

    override func didEmitParticles(_ particles: P2Particles) {
        guard let host = container?.renderObject as? LoomPluginLayer else { return }
        if particleRenderer == nil {
            let r: P2ParticleRenderer = (Loom2D.forceLayerParticles ? nil : P2MetalParticleRenderer()) ?? P2LayerParticleRenderer()
            particleRenderer = r
            stats.metalParticles = r is P2MetalParticleRenderer
        }
        if let r = particleRenderer, r.layer.superlayer !== host {
            LoomLayerTransaction.begin(animated: false)
            r.layer.frame = host.bounds
            host.addSublayer(r.layer)
            LoomLayerTransaction.commit()
        }
    }

    override func didStepParticles(_ particles: P2Particles) {
        guard let r = particleRenderer, let host = r.layer.superlayer else { return }
        if r.layer.frame != host.bounds { r.layer.frame = host.bounds }
        r.draw(particles, size: host.bounds.size, scale: host.contentsScale > 0 ? host.contentsScale : 2)
        stats.drawableWaitMs = r.drawableWaitMs
    }

    override func didReleaseParticles(hadParticles: Bool) {
        guard let r = particleRenderer else { return }
        LoomLayerTransaction.begin(animated: false)
        r.layer.removeFromSuperlayer()
        LoomLayerTransaction.commit()
        particleRenderer = nil
    }

    override func showBodies(moved: Bool, settling: Bool, alpha: Float) -> Int {
        guard let view else { return 0 }
        LoomLayerTransaction.begin(animated: false)
        var awake = 0
        if moved || settling {
            let extras = view.composesExtras
            for i in 0..<bodies.count where bodies[i].dynamic {
                let b = bodies[i]
                let isAwake = world.isAwake(b.id)
                guard isAwake || !b.shown || settling else { continue }
                if isAwake { awake += 1 }
                guard let l = b.element.renderObject as? LoomPluginLayer else { continue }
                let t = transform(b, alpha: settling ? 1 : alpha)
                l.transform = b.plain && !extras ? t : view.composedTransform(b.element, from: self, t)
                bodies[i].shown = true
            }
            if !records.isEmpty { drawRopes(alpha: settling ? 1 : alpha) }
        }
        if !portableLetterSets.isEmpty { awake += stepPortableLetters(alpha: alpha) }
        if !deformables.isEmpty { showDeformables(alpha: deformableAlpha) }
        if usesGame || game.camera != nil { renderGame(alpha) }
        LoomLayerTransaction.commit()
        if movesHostedViews && (awake > 0 || settling) { view.pluginMovedLayers() }
        return awake + deformables.filter { !$0.body.sleeping }.count
    }

    public override func tick(_ dt: Double) {
        if let view, view.presentsPageScenes {
            view.advancePageScene(by: dt)
        } else {
            super.tick(dt)
        }
    }

    private func pagePose(_ element: Element, in view: LoomView) -> LoomPluginTransform? {
        var paths: [ObjectIdentifier: [Value]] = [:]
        guard let way = view.runtime.pagePath(to: element, &paths),
              var r = view.runtime.handle?.observe([.string("bodyPose"), .list(way)]),
              let x = r.double(), let y = r.double(), let cosine = r.double(), let sine = r.double() else { return nil }
        return Self.transform(x, y, cosine, sine)
    }

    public func transform(for element: Element) -> LoomPluginTransform? {
        if let view, view.presentsPageScenes { return pagePose(element, in: view) }
        if let t = transformHere(for: element) { return t }
        for case let w as LoomPhysicsPlugin in followers { if let t = w.transformHere(for: element) { return t } }
        return nil
    }

    public func hitTransform(for element: Element) -> LoomPluginTransform? {
        if let view, view.presentsPageScenes { return pagePose(element, in: view) }
        if let t = hitTransformHere(for: element) { return t }
        for case let w as LoomPhysicsPlugin in followers { if let t = w.hitTransformHere(for: element) { return t } }
        return nil
    }

    public func contentTransform(for element: Element) -> CGAffineTransform? {
        if let view, view.presentsPageScenes {
            var paths: [ObjectIdentifier: [Value]] = [:]
            guard let way = view.runtime.pagePath(to: element, &paths),
                  var r = view.runtime.handle?.observe([.string("bodyCamera"), .list(way)]),
                  let x = r.double(), let y = r.double(), let zoom = r.double(), zoom > 0 else { return nil }
            return CGAffineTransform(translationX: -x / zoom, y: -y / zoom).scaledBy(x: 1 / zoom, y: 1 / zoom)
        }
        if let t = contentTransformHere(for: element) { return t }
        for case let w as LoomPhysicsPlugin in followers { if let t = w.contentTransformHere(for: element) { return t } }
        return nil
    }

    func transformHere(for element: Element) -> LoomPluginTransform? {
        if let model = deformable(for: element) { return deformableTransform(model) }
        guard let i = index[ObjectIdentifier(element)] else { return nil }
        bodies[i].shown = true
        bodies[i].plain = !(view?.hasLocalTransform(element) ?? false)
        return transform(bodies[i], alpha: 1)
    }

    func hitTransformHere(for element: Element) -> LoomPluginTransform? {
        if let model = deformable(for: element) { return deformableTransform(model) }
        guard let i = index[ObjectIdentifier(element)], bodies[i].shown else { return nil }
        return transform(bodies[i], alpha: 1)
    }

    @inline(__always) func transform(_ b: Body, alpha: Float) -> LoomPluginTransform {
        let pose = pose(b, alpha: alpha)
        return Self.transform(pose.dx, pose.dy, pose.cos, pose.sin)
    }

    private static func transform(_ x: CGFloat, _ y: CGFloat, _ cosine: CGFloat, _ sine: CGFloat) -> LoomPluginTransform {
        var t = LoomPluginLayerPose.identity
        t.m11 = cosine
        t.m12 = sine
        t.m21 = -sine
        t.m22 = cosine
        t.m41 = x
        t.m42 = y
        return t
    }

    static func focused(_ view: LoomView) -> Bool {
        guard LoomApplicationFocus.isActive, let window = view.window else { return false }
        return window.isKeyWindow
    }

    override func observeHostFocus() {
        guard focusObservers.isEmpty else { return }
        let center = NotificationCenter.default
        let wake: (Notification) -> Void = { [weak self] _ in
            guard let self, self.live.paused == .focus, self.stopFrames == nil else { return }
            self.startIfNeeded()
        }
        let sleep: (Notification) -> Void = { [weak self] _ in
            guard let self, let view = self.view, view.window != nil, self.config.continuous, self.stopFrames != nil, !self.isFocused(view) else { return }
            self.pauseContinuous(.focus)
        }
        for name in LoomApplicationFocus.gained { focusObservers.append(center.addObserver(forName: name, object: nil, queue: .main, using: wake)) }
        for name in LoomApplicationFocus.lost { focusObservers.append(center.addObserver(forName: name, object: nil, queue: .main, using: sleep)) }
    }

    override func dropHostFocusObservers() {
        focusObservers.forEach { NotificationCenter.default.removeObserver($0) }
        focusObservers.removeAll()
    }

    public func mouseDown(_ view: LoomView, at p: CGPoint, event: LoomInputEvent) -> Bool { view.presentsPageScenes ? view.scenePointer(4, p) != nil : pointerDown(at: p) }
    public func mouseDragged(_ view: LoomView, at p: CGPoint) -> Bool { view.presentsPageScenes ? view.scenePointer(5, p) != nil : pointerDragged(to: p) }
    public func mouseUp(_ view: LoomView, at p: CGPoint) -> Bool { view.presentsPageScenes ? view.scenePointer(6, p) != nil : pointerUp(at: p) }

    func drawRopes(alpha: Float) {
        for r in records {
            guard let rope = r.rope, !r.links.isEmpty else { continue }
            guard r.links.contains(where: { world.isAwake($0) }) || !rope.isDrawn else { continue }
            rope.draw(linePoints(r, alpha: alpha))
        }
    }

    // MARK: keys

    static func keyName(_ event: LoomInputEvent) -> String {
        LoomPlugins.keyName(event)
    }

    public func keyDown(_ view: LoomView, event: LoomInputEvent) -> Bool {
        if view.presentsPageScenes {
            guard var stats = view.runtime.handle?.observe([.string("physicsStats")]), let worlds = stats.count(), worlds > 0 else { return false }
            return view.sceneKey("p2d.keys", event, down: true)
        }
        return pressKey(String(event.keyCode), name: LoomPhysicsPlugin.keyName(event), isRepeat: event.isARepeat) {
            view.handleTaking("key", $0, directInput: view.routesShortcutKeys)
        }
    }

    public func keyUp(_ view: LoomView, event: LoomInputEvent) -> Bool { view.presentsPageScenes ? view.sceneKey("p2d.keys", event, down: false) : releaseKey(String(event.keyCode)) }

    override func drawDeformable(_ model: P2Deformable) -> Bool {
        guard let host = container?.renderObject as? LoomPluginLayer, let element = model.element, let layer = element.renderObject as? LoomPluginLayer else { return false }
        let shape = model.drawing as? LoomDeformableShape ?? LoomDeformableShape()
        model.drawing = shape
        switch model.form {
        case let .body(outline):
            let dx = layer.bounds.midX - CGFloat(model.displayedCenter.x), dy = layer.bounds.midY - CGFloat(model.displayedCenter.y)
            let transform = deformableTransform(model)
            shape.drawBody(outline, clip: outline.map { CGPoint(x: $0.x + dx, y: $0.y + dy) },
                           transform: view?.composedTransform(element, from: self, transform) ?? transform, of: layer)
        case let .edges(edges, width): shape.drawEdges(edges, width: width, of: layer)
        case let .particles(centers, radius): shape.drawParticles(centers, radius: radius, of: layer)
        }
        shape.show(in: host, opacity: Float(element.style.opacity))
        return true
    }

    func deformableTransform(_ model: P2Deformable) -> LoomPluginTransform {
        var t = LoomPluginLayerPose.identity
        t.m41 = model.shift.x
        t.m42 = model.shift.y
        return t
    }
}

protocol P2ParticleRenderer: AnyObject {
    var layer: CALayer { get }
    var drawableWaitMs: Double { get }
    func draw(_ particles: P2Particles, size: CGSize, scale: CGFloat)
}

final class P2MetalParticleRenderer: P2ParticleRenderer {
    static let textureMemoryCap = 24 << 20
    static let framesInFlight = 3

    struct Shared {
        let device: MTLDevice
        let queue: MTLCommandQueue
        let pipeline: MTLRenderPipelineState
    }

    static var sharedState: Shared?
    static var failed = false

    static func shared() -> Shared? {
        if let s = sharedState { return s }
        if failed { return nil }
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue(),
              let library = try? device.makeLibrary(source: shaderSource, options: nil),
              let pipeline = library.pipeline("loom2dParticleVertex", "loom2dParticleFragment", blends: true, depth: false) else {
            failed = true
            return nil
        }
        let s = Shared(device: device, queue: queue, pipeline: pipeline)
        sharedState = s
        return s
    }

    static let shaderSource = """
    #include <metal_stdlib>
    using namespace metal;
    struct Instance { float2 pos; float2 ax; float2 ay; uint color; uint shape; };
    struct VOut { float4 position [[position]]; float2 uv; float4 color; uint shape [[flat]]; };
    vertex VOut loom2dParticleVertex(uint vid [[vertex_id]], uint iid [[instance_id]], const device Instance *instances [[buffer(0)]], constant float2 &viewport [[buffer(1)]]) {
        Instance i = instances[iid];
        float2 c = float2((vid & 1) ? 1.0 : -1.0, (vid & 2) ? 1.0 : -1.0);
        float2 p = i.pos + i.ax * c.x + i.ay * c.y;
        VOut o;
        o.position = float4(p.x / viewport.x * 2.0 - 1.0, 1.0 - p.y / viewport.y * 2.0, 0.0, 1.0);
        o.uv = c;
        o.color = unpack_unorm4x8_to_float(i.color);
        o.shape = i.shape;
        return o;
    }
    fragment float4 loom2dParticleFragment(VOut in [[stage_in]]) {
        float d = in.shape == 1 ? length(in.uv) : max(abs(in.uv.x), abs(in.uv.y));
        float w = max(fwidth(d), 0.001);
        float a = 1.0 - smoothstep(1.0 - w, 1.0, d);
        return in.color * a;
    }
    """

    let shared: Shared
    let metalLayer = CAMetalLayer()
    var layer: CALayer { metalLayer }
    var drawableWaitMs: Double = 0
    let inFlight = DispatchSemaphore(value: P2MetalParticleRenderer.framesInFlight)

    init?() {
        guard let s = P2MetalParticleRenderer.shared() else { return nil }
        shared = s
        metalLayer.device = s.device
        metalLayer.pixelFormat = .bgra8Unorm
        metalLayer.isOpaque = false
        metalLayer.framebufferOnly = true
        if #available(macOS 10.13.2, *) { metalLayer.maximumDrawableCount = P2MetalParticleRenderer.framesInFlight }
        metalLayer.allowsNextDrawableTimeout = true
        metalLayer.zPosition = 1000
    }

    func draw(_ particles: P2Particles, size: CGSize, scale: CGFloat) {
        drawableWaitMs = 0
        guard (1...16_384).contains(size.width), (1...16_384).contains(size.height) else { return }
        var s = scale.isFinite ? min(max(1, scale), 8) : 1
        let perScale = Double(size.width * size.height) * 4 * Double(P2MetalParticleRenderer.framesInFlight)
        if perScale * Double(s * s) > Double(P2MetalParticleRenderer.textureMemoryCap) {
            s = max(0.5, CGFloat((Double(P2MetalParticleRenderer.textureMemoryCap) / perScale).squareRoot()))
        }
        let drawable = CGSize(width: min(16_384, max(1, floor(size.width * s))),
                              height: min(16_384, max(1, floor(size.height * s))))
        if metalLayer.contentsScale != s { metalLayer.contentsScale = s }
        if metalLayer.drawableSize != drawable { metalLayer.drawableSize = drawable }
        guard inFlight.wait(timeout: .now()) == .success else { return }
        let waitStart = DispatchTime.now().uptimeNanoseconds
        let next = metalLayer.nextDrawable()
        drawableWaitMs = Double(DispatchTime.now().uptimeNanoseconds - waitStart) / 1e6
        guard let target = next, let commands = shared.queue.makeCommandBuffer() else {
            inFlight.signal()
            return
        }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        pass.colorAttachments[0].storeAction = .store
        let instances = particles.instances()
        let n = instances.count
        if n > 0, let buffer = shared.device.makeBuffer(bytes: instances, length: n * MemoryLayout.size(ofValue: instances[0]), options: .storageModeShared),
           let encoder = commands.makeRenderCommandEncoder(descriptor: pass) {
            var viewport = SIMD2<Float>(Float(size.width), Float(size.height))
            encoder.setRenderPipelineState(shared.pipeline)
            encoder.setVertexBuffer(buffer, offset: 0, index: 0)
            encoder.setVertexBytes(&viewport, length: MemoryLayout<SIMD2<Float>>.stride, index: 1)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: n)
            encoder.endEncoding()
        } else if let encoder = commands.makeRenderCommandEncoder(descriptor: pass) {
            encoder.endEncoding()
        }
        let semaphore = inFlight
        commands.addCompletedHandler { _ in semaphore.signal() }
        commands.present(target)
        commands.commit()
    }
}

final class P2LayerParticleRenderer: P2ParticleRenderer {
    static let maxLayers = 300
    let layer = CALayer()
    let drawableWaitMs: Double = 0
    private struct LayerSlot {
        let layer: CALayer
        var shownColor: UInt32?
    }

    private var pool: [LayerSlot] = []

    init() {
        layer.zPosition = 1000
    }

    func draw(_ particles: P2Particles, size: CGSize, scale: CGFloat) {
        let instances = particles.instances(limit: P2LayerParticleRenderer.maxLayers)
        let n = instances.count
        while pool.count < n {
            let l = CALayer()
            l.actions = ["position": NSNull(), "bounds": NSNull(), "transform": NSNull(), "backgroundColor": NSNull(), "opacity": NSNull(), "hidden": NSNull()]
            layer.addSublayer(l)
            pool.append(LayerSlot(layer: l))
        }
        for i in 0..<pool.count {
            let l = pool[i].layer
            guard i < n else {
                l.isHidden = true
                continue
            }
            let p = instances[i]
            let hw = CGFloat(hypot(p.axx, p.axy)), hh = CGFloat(hypot(p.ayx, p.ayy))
            l.isHidden = false
            l.bounds = CGRect(x: 0, y: 0, width: hw * 2, height: max(hh * 2, 0.5))
            l.position = CGPoint(x: CGFloat(p.px), y: CGFloat(p.py))
            l.transform = CATransform3DMakeRotation(CGFloat(atan2(p.axy, p.axx)), 0, 0, 1)
            l.cornerRadius = p.shape == 1 ? hw : 0
            if pool[i].shownColor != p.color {
                let a = CGFloat(p.color >> 24) / 255
                let scale: CGFloat = a > 0 ? 1 / (a * 255) : 0
                l.backgroundColor = CGColor.loomSRGB(red: CGFloat(p.color & 0xFF) * scale, green: CGFloat(p.color >> 8 & 0xFF) * scale, blue: CGFloat(p.color >> 16 & 0xFF) * scale, alpha: a)
                pool[i].shownColor = p.color
            }
        }
    }
}

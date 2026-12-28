import SpriteKit
import LoomCore

extension SKEmitterNode: SpriteEmitter {}

final class LoomSpriteView: SKView, SpriteHost {
    private var observer: NSObjectProtocol?
    var sprite = SpriteScene()
    private(set) var emitterNode: SKEmitterNode?
    private var fieldNode: SKFieldNode?

    override init(frame: NSRect) {
        super.init(frame: frame)
        allowsTransparency = true
        ignoresSiblingOrder = true
        isPaused = true
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        if let o = observer { NotificationCenter.default.removeObserver(o) }
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if let o = observer {
            NotificationCenter.default.removeObserver(o)
            observer = nil
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let w = window {
            observer = NotificationCenter.default.addObserver(forName: NSWindow.didChangeOcclusionStateNotification, object: w, queue: .main) { [weak self] _ in
                self?.refreshPause()
            }
        }
        refreshPause()
    }

    func refreshPause() {
        refreshPause(visible: window?.occlusionState.contains(.visible) == true)
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        scene?.size = newSize
        place()
        refreshPause()
    }

    func present(_ emitter: SKEmitterNode?, field: LoomSpriteFieldPlan?) {
        emitterNode = emitter
        fieldNode = nil
        guard let emitter else {
            presentScene(nil)
            return
        }
        let scene = SKScene(size: bounds.size)
        scene.backgroundColor = .clear
        scene.scaleMode = .resizeFill
        scene.anchorPoint = .zero
        emitter.targetNode = scene
        scene.addChild(emitter)
        if let field = field.map(Self.field) {
            fieldNode = field
            field.categoryBitMask = 1
            emitter.fieldBitMask = 1
            scene.addChild(field)
        }
        presentScene(scene)
        refreshPause()
    }

    func place(at point: CGPoint) {
        emitterNode?.position = point
        fieldNode?.position = point
    }

    fileprivate static func drawn(_ particles: SpriteParticles, theme: LoomTheme, scale: CGFloat) -> SKEmitterNode {
        let node = SKEmitterNode(), emission = particles.emission, spread = particles.spread, side = particles.textureSize, name = particles.texture
        let size = CGSize(width: side, height: side)
        let image = name.isEmpty ? dot(size: side, scale: scale) : (theme.images?(name) ?? ImageLayer.render(name, size: size, color: LoomTheme.rgb(0xFFFFFF), scale: scale, weight: nil))
        if let image {
            node.particleTexture = SKTexture(cgImage: image)
            node.particleSize = size
        }
        node.particleBirthRate = emission.birthRate
        (node.particleLifetime, node.particleLifetimeRange) = (emission.lifetime, emission.lifetimeRange)
        (node.particleSpeed, node.particleSpeedRange) = (emission.velocity, emission.velocityRange)
        (node.emissionAngle, node.emissionAngleRange) = (-emission.direction, emission.emissionRange)
        (node.particleRotationSpeed, node.particleRotationRange) = (emission.spin, emission.spinRange)
        (node.particleScale, node.particleScaleRange) = (emission.scale, emission.scaleRange)
        node.particleScaleSpeed = emission.scaleSpeed
        node.particleAlphaSpeed = emission.alphaSpeed
        node.particleAlphaRange = emission.alphaRange
        (node.xAcceleration, node.yAcceleration) = (emission.xAcceleration, -emission.yAcceleration)
        node.particlePositionRange = CGVector(dx: spread.width, dy: spread.height)
        node.numParticlesToEmit = particles.count
        node.particleColorBlendFactor = 1
        node.particleBlendMode = particles.isAdditive ? .add : .alpha
        let color = { (ref: ColorRef?) in NSColor(cgColor: theme.color(ref, default: "white")) ?? .white }
        node.particleColor = color(particles.tint)
        let ramp = particles.ramp
        if !ramp.isEmpty { node.particleColorSequence = sequence(ramp.map(color), particles.times(ramp.count)) }
        node.particleScaleSequence = particles.scales.map { sequence($0.values.map { NSNumber(value: $0) }, $0.times) }
        node.particleAlphaSequence = particles.alphas.map { sequence($0.values.map { NSNumber(value: $0) }, $0.times) }
        return node
    }

    private static func dot(size: CGFloat, scale: CGFloat) -> CGImage? {
        let pixels = max(1, (size * scale).rounded(.down))
        var drawing = LoomPictureDrawing(size: CGSize(width: pixels, height: pixels), space: LoomRasterSpace.sRGB)
        drawing.fillEllipse(drawing.bounds, LoomTheme.rgb(0xFFFFFF))
        return drawing.image()
    }

    private static func sequence(_ values: [Any], _ times: [Double]) -> SKKeyframeSequence {
        SKKeyframeSequence(keyframeValues: values, times: times.map { NSNumber(value: $0) })
    }

    private static func field(_ plan: LoomSpriteFieldPlan) -> SKFieldNode {
        let node: SKFieldNode
        switch plan.kind {
        case .vortex: node = SKFieldNode.vortexField()
        case .noise: node = SKFieldNode.noiseField(withSmoothness: 0.5, animationSpeed: 1)
        case .turbulence: node = SKFieldNode.turbulenceField(withSmoothness: 0.5, animationSpeed: 1)
        case .radialGravity: node = SKFieldNode.radialGravityField()
        case .drag: node = SKFieldNode.dragField()
        case .gravity: node = SKFieldNode.linearGravityField(withVector: vector_float3(0, -9.8, 0))
        }
        node.strength = plan.strength
        return node
    }
}

extension LoomView {
    func syncSprites() {
        guard !renderer.sprites.isEmpty || !spriteViews.isEmpty else { return }
        var views: [ObjectIdentifier: LoomSpriteView] = [:]
        swap(&views, &spriteViews)
        defer { swap(&views, &spriteViews) }
        func frame(_ element: Element) -> CGRect? {
            if let page = rustPage, page.isLive { return page.displayFrame(element).map(viewRect(fromProjection:)) }
            return element.appKitLayer?.superlayer == nil ? nil : rect(of: element)
        }
        LoomSpriteView.sync(renderer.sprites, in: &views, frame: frame, attach: addSubview) { view, e in
            let particles = SpriteParticles(e.style.particles, image: e.style.image, foreground: e.style.foreground)
            let theme = appliedTheme
            view.configure(particles, isDark: theme.isDark, limit: SpriteLimit(particles: LoomLimits.of(trust).particles),
                           color: { theme.color($0, default: "white").components ?? [] },
                           load: { SKEmitterNode(fileNamed: $0) },
                           draw: { LoomSpriteView.drawn($0, theme: theme, scale: themeScale) })
        }
    }
}

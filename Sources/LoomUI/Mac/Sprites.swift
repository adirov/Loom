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
        let sprites = hostedSprites
        guard !sprites.isEmpty || !spriteViews.isEmpty else { return }
        var views: [ObjectIdentifier: LoomSpriteView] = [:]
        swap(&views, &spriteViews)
        defer { swap(&views, &spriteViews) }
        func frame(_ element: Element) -> CGRect? {
            if let layer = element.appKitLayer, rustPage?.sprites[ObjectIdentifier(layer)] != nil {
                return layer.superlayer == nil ? nil : layer.convert(layer.bounds, to: self.layer)
            }
            if let page = rustPage, page.isLive { return page.displayFrame(element).map(viewRect(fromProjection:)) }
            return element.appKitLayer?.superlayer == nil ? nil : rect(of: element)
        }
        LoomSpriteView.sync(sprites, in: &views, frame: frame, attach: addSubview) { view, e in
            let particles = SpriteParticles(e.style.particles, image: e.style.image, foreground: e.style.foreground)
            view.configure(particles, limit: SpriteLimit(particles: LoomLimits.of(trust).particles)) { SKEmitterNode(fileNamed: $0) }
        }
    }
}

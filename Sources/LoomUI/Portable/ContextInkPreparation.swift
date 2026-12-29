import Foundation
import LoomCore

final class LoomInkPage {
    let document: Document
    private let session: LoomRustSession?
    private let hasParticles: Bool
    private var emitters = [ObjectIdentifier: Int]()

    func emission(_ element: Element) -> (handle: UInt64, instance: Int)? {
        guard let index = emitters[ObjectIdentifier(element)], let handle = session?.handle?.id else { return nil }
        return (handle, index)
    }

    private(set) var root = Element.hostedLeaf(kind: .spacer, style: Style(), font: FontSpec(), foreground: nil, size: .zero)
    init(_ document: Document, _ trust: LoomTrust, _ text: TextMeasurer) {
        self.document = document
        hasParticles = document.uses(.particles) || document.nodes.contains { $0.kind == .particles }
        session = LoomRustSession(document, trust, .standard, measurementEnvironment: DefaultEnvironment(), text: text, settings: LoomRustSession.initialSurface)
    }
    @discardableResult func place(_ state: [String: Value], _ size: CGSize, scale: CGFloat, resources: Int) -> Bool {
        let writes: [Value] = state.compactMap { name, value in document.slot(named: name).map { .list([.int($0), value]) } }
        let surface: [Value] = [.double(size.width), .double(size.height), .int(0), .int(1), .double(scale), .int(0), .null, .int(resources)]
        var index = 0, sources = [ObjectIdentifier: Int]()
        let visit: ((Element) -> Void)? = hasParticles ? { item in
            if item.kind == .particles || !item.style.particles.isNull { sources[ObjectIdentifier(item)] = index }
            index += 1
        } : nil
        guard var reply = session?.request([.string("placedTree"), .list(surface), .list(writes)]), let placed = reply.readTree(document, visit: visit) else { return false }
        emitters = sources
        root = placed
        return true
    }
}

public extension LoomContextInk {
    convenience init(document: Document) { self.init(document: document, trust: .app) }

    func prepare(state: [String: Value], size: CGSize, theme: LoomTheme) { prepare(state: state, size: size, theme: theme, fonts: [:]) }

    func prepare(state: [String: Value], size: CGSize, theme: LoomTheme, images: [String: LoomPixelImage], labels: [String: LoomCoreTextBackend.Label] = [:]) {
        guard !images.isEmpty else { return prepare(state: state, size: size, theme: theme, fonts: [:], labels: labels) }
        var resolved = theme
        resolved.contextImages = images
        resolved.images = { images[$0] ?? theme.images?($0) }
        prepare(state: state, size: size, theme: resolved, fonts: [:], labels: labels)
    }

    typealias Geometry = LoomInkGeometry
    var size: CGSize { page.root.frame.size }
    func geometry(of id: String) -> Geometry? { Geometry(of: id, in: page.root) }

    internal func resolve(theme: LoomTheme, fonts: [String: LoomFont]) -> LoomTheme {
        var resolved = theme
        if !fonts.isEmpty { resolved.nativeFonts.merge(fonts) { _, override in override } }
        return resolved
    }

    internal static func renderPixels(in bounds: CGRect, scale: CGFloat, over previous: LoomPixelImage?) -> (width: Int, height: Int)? {
        guard scale > 0, LoomRuntimeLimits.isSane(bounds),
              let pixels = LoomRuntimeLimits.bitmap(width: bounds.width, height: bounds.height, scale: scale) else { return nil }
        if let previous, previous.width != pixels.width || previous.height != pixels.height { return nil }
        return pixels
    }
}

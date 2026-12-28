import CLoomHost
import Foundation
import Loom3D
import LoomCore
@_spi(LoomDesktop) import LoomUI

final class ElementPictures {
    private enum Form: Hashable {
        case texture(isReduced: Bool)
        case sheet
    }

    private struct Key: Hashable {
        let element: ObjectIdentifier
        let form: Form
    }

    private final class Held {
        let link: ElementLink
        let form: Form
        var picture = PictureSheet()
        var texture: UInt32 = 0
        var sheet: SceneSprite3D?
        var turn = Int.min
        var changed = Int.min
        var isRefused = false

        init(_ link: ElementLink, _ form: Form) { (self.link, self.form) = (link, form) }

        func clear() {
            if texture > 0 { loom_texture_close(texture) }
            (texture, sheet, isRefused) = (0, nil, false)
        }

        func show(_ width: Int, _ height: Int, _ bgra: [UInt8]) {
            clear()
            switch form {
            case let .texture(isReduced):
                texture = loom_texture_load(UInt32(width), UInt32(height), bgra, bgra.count, [], 0, isReduced)
                isRefused = texture == 0
            case .sheet: sheet = SceneSprite3D(width: width, height: height, bgra: bgra)
            }
        }

        deinit { clear() }
    }

    private var pictures: [Key: Held] = [:]
    private(set) var drawn = 0
    var openCount: Int { pictures.count }

    func texture(_ id: String, isReduced: Bool, for consumer: Element, scale: Double, in painter: Painter) -> (texture: UInt32, moves: Bool, isRefused: Bool) {
        guard let made = picture(id, .texture(isReduced: isReduced), for: consumer, scale: scale, in: painter) else { return (0, false, false) }
        return (made.held.texture, made.moves, made.held.isRefused)
    }

    func sheet(_ id: String, for consumer: Element, scale: Double, in painter: Painter) -> SceneSprite3D? {
        picture(id, .sheet, for: consumer, scale: scale, in: painter)?.held.sheet
    }

    private func picture(_ id: String, _ form: Form, for consumer: Element, scale: Double, in painter: Painter) -> (held: Held, moves: Bool)? {
        painter.spoil()
        var root = consumer
        while let parent = root.parent { root = parent }
        guard let source = LoomElementTexture.source(id, for: consumer, in: root), !source.kind.isTransparent,
              let pixels = LoomElementTexture.pixels(source.layerFrame.size, scale: scale) else { return nil }
        let key = Key(element: ObjectIdentifier(source), form: form), known = pictures[key].flatMap { $0.link === source.link ? $0 : nil }
        let held = known ?? Held(source.link, form)
        pictures[key] = held
        guard held.turn != painter.turn else { return (held, false) }
        held.turn = painter.turn
        let size = CGSize(width: Double(pixels.width) / scale, height: Double(pixels.height) / scale)
        switch held.picture.draw(size, scale: scale, with: painter, { painter.picture(source, on: $0) }) {
        case .unchanged: return (held, false)
        case .failed:
            held.clear()
            return (held, false)
        case let .drawn(width, height, texels):
            drawn += 1
            held.show(width, height, PictureSheet.bgra(texels))
            let moves = known != nil && held.changed >= painter.turn - 1
            held.changed = painter.turn
            return (held, moves)
        }
    }

    func retry() {
        for held in pictures.values where held.isRefused { (held.picture, held.isRefused) = (PictureSheet(), false) }
    }

    func close(before turn: Int) -> Bool {
        let count = pictures.count
        pictures = pictures.filter { $0.value.turn >= turn }
        return pictures.count < count
    }
}

extension PictureSheet {
    static func bgra(_ texels: [SIMD4<UInt8>]) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: texels.count * 4)
        var at = 0
        for texel in texels {
            bytes[at] = texel.z
            bytes[at &+ 1] = texel.y
            bytes[at &+ 2] = texel.x
            bytes[at &+ 3] = texel.w
            at &+= 4
        }
        return bytes
    }
}

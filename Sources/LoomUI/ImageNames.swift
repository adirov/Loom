import Foundation
import LoomCore

extension LoomImageNames {
    final class Entry {
        weak var layer: ImageLayer?
        var theme: LoomTheme

        init(_ layer: ImageLayer, theme: LoomTheme) {
            self.layer = layer
            self.theme = theme
        }
    }

    static var layers: [String: [ObjectIdentifier: Entry]] = [:]

    static func drop(_ name: String) {
        layers[name] = nil
        ImageLayer.forget([name])
    }

    static func note(_ layer: ImageLayer, name: String, theme: LoomTheme) {
        if let entry = layers[name]?[ObjectIdentifier(layer)], entry.layer === layer {
            entry.theme = theme
            return
        }
        layers[name, default: [:]][ObjectIdentifier(layer)] = Entry(layer, theme: theme)
    }

    static func letGo(_ names: Set<String>) { ImageLayer.forget(names) }

    static func refresh(_ names: Set<String>) {
        LoomRustPage.refreshSceneImages(names)
        ImageLayer.forget(names)
        guard names.contains(where: { layers[$0] != nil }) else { return }
        LoomFrameCommit.deliver { reload(names) }
    }

    private static func reload(_ names: Set<String>) {
        for name in names {
            guard let list = layers[name] else { continue }
            for (id, entry) in list {
                guard let l = entry.layer, l.superlayer != nil, let e = l.owner, e.renderObject === l, case let requested = l.stateImage ?? e.style.image, (LoomSymbolStyle.fallback(e, name: requested) ?? requested) == name else {
                    layers[name]?[id] = nil
                    continue
                }
                l.reloadThemed(e, theme: entry.theme)
            }
            if layers[name]?.isEmpty == true { layers[name] = nil }
        }
        LoomMetalGlass.contentsChanged()
    }
}

extension ImageLayer {
    static func forget(_ names: Set<String>) {
        if names.count == 1, let name = names.first {
            cache.remove { $0.name == name }
            placeholders.remove { $0.name == name }
        } else {
            cache.remove { names.contains($0.name) }
            placeholders.remove { names.contains($0.name) }
        }
        for name in names { themedNames[name] = nil }
    }
}

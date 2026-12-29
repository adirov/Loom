import CLoomBridge
import Foundation
import LoomCore

private extension LoomControlRect {
    var inlineFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

final class LoomInlineEmoji {
    private struct Key: Equatable {
        var id: String
        var size: CGSize
        var scale: CGFloat?
        var tint: LoomColor?
    }

    private struct Slot {
        var layer: LoomPlatformLayer
        var key: Key?
        var request: LoomImageRequest?
        var media: LoomInlineMedia?
        var isKnown = false
        var playable = false
        var concealed = false
        var generation: UInt32 = 0
    }

    private(set) weak var parent: LoomPlatformLayer?
    private var slots: [Slot] = []
    var covers: [LoomDustLayer] = []
    private var bounds = LoomControlRect(.null)

    var isEmpty: Bool { slots.isEmpty }
    var hasMedia: Bool { slots.contains { $0.media != nil } }
    var hasConcealed: Bool { slots.contains { $0.concealed } }
    var layers: [(layer: LoomPlatformLayer, isKnown: Bool)] { slots.map { ($0.layer, $0.isKnown) } }

    static func isConcealed(_ rect: CGRect, by spoilers: [CGRect]) -> Bool {
        spoilers.contains { loom_inline_concealed(.init(rect), .init($0)) }
    }

    func update(_ items: [(rect: CGRect, id: String, spoiler: Bool)], at origin: CGPoint, in parent: LoomPlatformLayer, revealed: Bool, tint: LoomColor,
                images: LoomImageSource?, themed pictures: ((String) -> LoomPixelImage?)?, host: LoomHost?) -> Bool {
        self.parent = parent
        let scale = parent.contentsScale
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        while slots.count > items.count { remove(slots.removeLast()) }
        var needsPlaybackCheck = false
        bounds = .init(.null)
        for (i, item) in items.enumerated() {
            let placed = loom_inline_place(.init(item.rect), origin.x, origin.y, bounds, i == 0, item.spoiler, revealed)
            let frame = placed.frame.inlineFrame, concealed = placed.concealed
            bounds = placed.bounds
            defer {
                if slots[i].concealed != concealed {
                    slots[i].concealed = concealed
                    slots[i].layer.opacity = concealed ? 0 : 1
                    if concealed, slots[i].playable {
                        slots[i].playable = false
                        slots[i].media?.setPlayable(false)
                    } else if !concealed, slots[i].media != nil {
                        needsPlaybackCheck = true
                    }
                }
            }
            let old = i < slots.count ? slots[i] : nil
            func key(hosted: Bool) -> Key { Key(id: item.id, size: frame.size, scale: hosted ? nil : scale, tint: hosted ? tint : nil) }
            func position(_ layer: LoomPlatformLayer) {
                if layer.frame != frame { layer.frame = frame }
                if layer.contentsScale != scale { layer.contentsScale = scale }
            }
            if let old, old.key == key(hosted: old.media != nil) {
                position(old.layer)
                continue
            }
            let generation = (old?.generation ?? 0) &+ 1
            if let old {
                slots[i].generation = generation
                old.request?.cancel()
                if old.playable { old.media?.setPlayable(false) }
                old.media?.enter(nil)
            }
            let media = images?.inlineMedia(item.id, size: frame.size, tint: tint)
            let layer = media?.inlineLayer
            let target = layer ?? (old?.media == nil ? old?.layer : nil) ?? LoomPlatformLayer()
            if layer == nil { target.contentsGravity = .resize }
            position(target)
            let next = Slot(layer: target, key: key(hosted: layer != nil), media: layer == nil ? nil : media, isKnown: layer != nil,
                            concealed: target === old?.layer && old?.concealed == true, generation: generation)
            if let old {
                if target !== old.layer { parent.replaceSublayer(old.layer, with: target) }
                slots[i] = next
            } else {
                parent.addSublayer(target)
                slots.append(next)
            }
            if let media = next.media {
                media.enter(host)
                needsPlaybackCheck = true
                continue
            }
            if item.id.contains(":"), let themed = pictures?(item.id) {
                target.contents = themed
                slots[i].isKnown = true
                continue
            }
            let name = "emoji:" + item.id
            slots[i].isKnown = images?.handles(name) == true
            guard let images, slots[i].isKnown else {
                target.contents = nil
                continue
            }
            if old?.key?.id != item.id { target.contents = nil }
            var loading = true
            let request = images.loadImage(name, size: frame.size, scale: scale) { [weak self, weak target] image, _ in
                let show: () -> Void = { self?.show(image, on: target, at: i, generation: generation) }
                guard Thread.isMainThread else { return DispatchQueue.main.async(execute: show) }
                guard !loading, LoomFrameCommit.queuesHostWork || LoomFrameCommit.waitsForFrame() else { return show() }
                LoomFrameCommit.perform(show)
            }
            loading = false
            slots[i].request = request
        }
        return needsPlaybackCheck
    }

    private func show(_ image: LoomPixelImage?, on target: LoomPlatformLayer?, at index: Int, generation: UInt32) {
        guard let target, slots.indices.contains(index), slots[index].layer === target, slots[index].generation == generation else { return }
        LoomLayerTransaction.still { target.contents = image }
    }

    func updatePlayback(visible: CGRect?, place: (CGRect) -> CGRect) {
        let viewport = LoomControlRect(visible ?? .null)
        let shared = visible.map { _ in loom_inline_visibility(.init(place(bounds.inlineFrame)), viewport) } ?? LoomInlineVisibility()
        for i in slots.indices {
            if !shared.partial, shared.all == slots[i].playable { continue }
            guard let media = slots[i].media, !slots[i].concealed else { continue }
            let playable = shared.all || (shared.partial && loom_inline_intersects(.init(place(slots[i].layer.frame)), viewport))
            guard playable != slots[i].playable else { continue }
            slots[i].playable = playable
            media.setPlayable(playable)
        }
    }

    func reveal(_ show: (LoomPlatformLayer) -> Void) -> Bool {
        var needsPlaybackCheck = false
        for i in slots.indices where slots[i].concealed {
            slots[i].concealed = false
            slots[i].layer.opacity = 1
            show(slots[i].layer)
            if slots[i].media != nil { needsPlaybackCheck = true }
        }
        return needsPlaybackCheck
    }

    func rehost(in host: LoomHost?) { slots.forEach { $0.media?.enter(host) } }

    private func remove(_ slot: Slot) {
        slot.request?.cancel()
        if let media = slot.media {
            if slot.playable { media.setPlayable(false) }
            media.enter(nil)
        }
        LoomFrameCommit.retire(slot.layer)
        slot.layer.removeFromSuperlayer()
    }

    deinit { removeAll() }

    func removeAll() {
        for slot in slots { remove(slot) }
        for cover in covers { cover.removeFromSuperlayer() }
        slots = []
        covers = []
    }
}

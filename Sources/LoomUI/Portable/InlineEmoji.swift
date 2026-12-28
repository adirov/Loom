import Foundation
import LoomCore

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
    private var bounds = CGRect.null

    var isEmpty: Bool { slots.isEmpty }
    var hasMedia: Bool { slots.contains { $0.media != nil } }
    var hasConcealed: Bool { slots.contains { $0.concealed } }
    var layers: [(layer: LoomPlatformLayer, isKnown: Bool)] { slots.map { ($0.layer, $0.isKnown) } }

    static func isConcealed(_ rect: CGRect, by spoilers: [CGRect]) -> Bool {
        let center = CGRect(x: rect.midX, y: rect.midY, width: 1, height: 1)
        return spoilers.contains { $0.intersects(center) }
    }

    func update(_ items: [(rect: CGRect, id: String, spoiler: Bool)], at origin: CGPoint, in parent: LoomPlatformLayer, revealed: Bool, tint: LoomColor,
                images: LoomImageSource?, themed pictures: ((String) -> LoomPixelImage?)?, host: LoomHost?) -> Bool {
        self.parent = parent
        let scale = parent.contentsScale
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        while slots.count > items.count { remove(slots.removeLast()) }
        var needsPlaybackCheck = false
        bounds = .null
        for (i, item) in items.enumerated() {
            let frame = item.rect.offsetBy(dx: origin.x, dy: origin.y)
            bounds = bounds.union(frame)
            let isNew = i == slots.count
            let firstMedia = isNew ? images?.inlineMedia(item.id, size: frame.size, tint: tint) : nil
            let firstLayer = firstMedia?.inlineLayer
            if isNew {
                let l = firstLayer ?? LoomPlatformLayer()
                if firstMedia == nil { l.contentsGravity = .resize }
                parent.addSublayer(l)
                slots.append(Slot(layer: l))
            }
            defer {
                let concealed = item.spoiler && !revealed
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
            let l = slots[i].layer
            if l.frame != frame { l.frame = frame }
            if l.contentsScale != scale { l.contentsScale = scale }
            let hosted = slots[i].media != nil
            var key = Key(id: item.id, size: frame.size, scale: hosted ? nil : scale, tint: hosted ? tint : nil)
            guard slots[i].key != key else { continue }
            slots[i].generation &+= 1
            slots[i].request?.cancel()
            slots[i].request = nil
            if let old = slots[i].media {
                if slots[i].playable { old.setPlayable(false) }
                old.enter(nil)
                slots[i].playable = false
            }
            if let media = isNew ? firstMedia : images?.inlineMedia(item.id, size: frame.size, tint: tint),
               let m = isNew ? firstLayer : media.inlineLayer {
                if !isNew {
                    m.contentsScale = scale
                    m.frame = frame
                    parent.replaceSublayer(l, with: m)
                }
                media.enter(host)
                key.scale = nil
                key.tint = tint
                slots[i] = Slot(layer: m, key: key, media: media, isKnown: true)
                needsPlaybackCheck = true
                continue
            }
            var target = l
            if slots[i].media != nil {
                target = LoomPlatformLayer()
                target.contentsGravity = .resize
                target.frame = frame
                target.contentsScale = scale
                parent.replaceSublayer(l, with: target)
                slots[i].media = nil
                slots[i].layer = target
                slots[i].concealed = false
                key.scale = scale
                key.tint = nil
            }
            if item.id.contains(":"), let themed = pictures?(item.id) {
                target.contents = themed
                slots[i].key = key
                slots[i].isKnown = true
                continue
            }
            let name = "emoji:" + item.id
            slots[i].isKnown = images?.handles(name) == true
            if let images, slots[i].isKnown {
                if slots[i].key?.id != item.id { target.contents = nil }
                let generation = slots[i].generation
                var loading = true
                let request = images.loadImage(name, size: frame.size, scale: scale) { [weak self, weak target] image, _ in
                    let show: () -> Void = { self?.show(image, on: target, at: i, generation: generation) }
                    guard Thread.isMainThread else { return DispatchQueue.main.async(execute: show) }
                    guard !loading, LoomFrameCommit.queuesHostWork || LoomFrameCommit.waitsForFrame() else { return show() }
                    LoomFrameCommit.perform(show)
                }
                loading = false
                slots[i].request = request
            } else {
                target.contents = nil
            }
            slots[i].key = key
        }
        return needsPlaybackCheck
    }

    private func show(_ image: LoomPixelImage?, on target: LoomPlatformLayer?, at index: Int, generation: UInt32) {
        guard let target, slots.indices.contains(index), slots[index].layer === target, slots[index].generation == generation else { return }
        LoomLayerTransaction.still { target.contents = image }
    }

    func updatePlayback(visible: CGRect?, place: (CGRect) -> CGRect) {
        let shared = sharedVisibility(visible, place)
        for i in slots.indices {
            if let shared, shared == slots[i].playable { continue }
            guard let media = slots[i].media, !slots[i].concealed else { continue }
            let playable = shared ?? visible.map { place(slots[i].layer.frame).intersects($0) } ?? false
            guard playable != slots[i].playable else { continue }
            slots[i].playable = playable
            media.setPlayable(playable)
        }
    }

    private func sharedVisibility(_ visible: CGRect?, _ place: (CGRect) -> CGRect) -> Bool? {
        guard let visible else { return false }
        let rect = place(bounds).insetBy(dx: -0.01, dy: -0.01)
        if visible.contains(rect) { return true }
        return rect.intersects(visible) ? nil : false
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

import Foundation
import LoomCore

final class RegisteredHostTextIdentity: HostTextIdentity {
    #if !LOOM_PORTABLE
    var raster: (key: TextRasterizer.Key, image: CGImage)?
    #endif
}

final class HostTextBoxCache: HostTextCache {
    private struct WeakBox {
        weak var box: TextBox?
    }

    private static let limit = 256
    private let lock = NSLock()
    private var boxes: [HostTextIdentity: WeakBox] = [:]
    private var registeredBoxes: [String: TextBox] = [:]
    private var recent: [TextBox] = []
    private var insertsSincePrune = 0

    var keyCount: Int { lock.withLock { boxes.count + registeredBoxes.count } }

    func box(for identity: HostTextIdentity, make: () -> TextBox) -> TextBox {
        if let existing = lock.withLock({ boxLocked(for: identity) }) { return existing }
        let made = make()
        var replaced: TextBox?
        var pruned: [HostTextIdentity: WeakBox] = [:]
        lock.lock()
        defer {
            lock.unlock()
            withExtendedLifetime((replaced, pruned)) {}
        }
        if let raced = boxLocked(for: identity) { return raced }
        if identity is RegisteredHostTextIdentity {
            replaced = registeredBoxes.updateValue(made, forKey: identity.id)
            return made
        }
        boxes[identity] = WeakBox(box: made)
        insertsSincePrune += 1
        if insertsSincePrune == Self.limit {
            pruned = boxes
            boxes = boxes.filter { $0.value.box != nil }
            insertsSincePrune = 0
        }
        return made
    }

    private func boxLocked(for identity: HostTextIdentity) -> TextBox? {
        if identity is RegisteredHostTextIdentity {
            guard let box = registeredBoxes[identity.id], box.key.host == identity else { return nil }
            return box
        }
        return boxes[identity]?.box
    }

    fileprivate func retain(_ box: TextBox) {
        var dropped: TextBox?
        lock.lock()
        defer {
            lock.unlock()
            withExtendedLifetime(dropped) {}
        }
        guard recent.last !== box else { return }
        if let index = recent.firstIndex(where: { $0 === box }) {
            recent.remove(at: index)
        } else if recent.count == Self.limit {
            dropped = recent.removeFirst()
        }
        recent.append(box)
    }

    func remove(_ id: String, through generation: UInt64) {
        var dropped: [TextBox] = []
        lock.lock()
        defer {
            lock.unlock()
            withExtendedLifetime(dropped) {}
        }
        if let box = registeredBoxes[id], (box.key.host?.generation ?? 0) <= generation {
            registeredBoxes.removeValue(forKey: id)
            dropped.append(box)
        }
        recent.removeAll { box in
            guard let host = box.key.host, host.id == id, host.generation <= generation else { return false }
            dropped.append(box)
            return true
        }
    }
}

extension LoomHostText {
    func cachedBox(_ id: String, cache: HostTextBoxCache, resolve: (LoomHostTextLayout, UInt64) -> TextBox?) -> TextBox? {
        guard let entry = entry(id, attaching: cache), let box = resolve(entry.layout, entry.generation) else { return nil }
        if !keepsTextForRegistration { cache.retain(box) }
        if !isCurrent(id, entry.generation) { cache.remove(id, through: entry.generation) }
        return box
    }

    func boxKeyCount(in cache: HostTextBoxCache) -> Int {
        cache.keyCount
    }
}

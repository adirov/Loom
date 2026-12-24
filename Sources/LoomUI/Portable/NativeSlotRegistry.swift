import Foundation
import LoomCore

public final class LoomNativeSlotRegistry {
    private final class Slot {
        let element: Element
        var control: LoomNativeControl?
        var host: LoomHost?
        var frame = CGRect.zero
        private var playing: Bool? = false

        init(_ element: Element) { self.element = element }

        func adopt(_ control: LoomNativeControl) {
            self.control = control
            playing = nil
        }

        func takePlayback(from previous: Slot) {
            if previous.control === control {
                playing = previous.playing
                previous.playing = false
            } else {
                previous.setPlaying(false)
            }
        }

        func setPlaying(_ value: Bool) {
            guard playing != value else { return }
            playing = value
            (control as? LoomNativePlaybackControl)?.setPlayable(value)
        }
    }

    private weak var parent: LoomHost?
    private let factory: LoomNativeControlFactory
    private let attach: (LoomHost, LoomHost) -> Void
    private let onChange: (Element, Value) -> Void
    var onPlaybackEvent: ((Element, Value) -> Void)?
    private var slots: [ObjectIdentifier: Slot] = [:]
    private var owners: [ObjectIdentifier: Slot] = [:]
    private var adopted: [String: LoomNativeControl] = [:]

    public init(host: LoomHost, factory: @escaping LoomNativeControlFactory,
                attach: @escaping (_ parent: LoomHost, _ child: LoomHost) -> Void,
                onChange: @escaping (Element, Value) -> Void) {
        parent = host
        self.factory = factory
        self.attach = attach
        self.onChange = onChange
    }

    deinit {
        for slot in slots.values { detach(slot) }
    }

    @discardableResult
    public func mount(_ element: Element, frame: CGRect, theme: LoomTheme, animated: Bool = false) -> LoomNativeControl? {
        guard let parent else { return nil }
        let id = ObjectIdentifier(element)
        let existing = slots[id]
        let slot = existing ?? Slot(element)
        slot.frame = frame
        if existing == nil {
            slots[id] = slot
            if let control = adopted.removeValue(forKey: element.style.id) {
                slot.adopt(control)
            } else {
                slot.control = factory(element) { [weak self, weak slot] value in
                    guard let self, let slot, self.slots[id] === slot else { return }
                    self.onChange(slot.element, value)
                }
            }
            if slot.control == nil, slots[id] === slot { slots.removeValue(forKey: id) }
        }
        guard let control = slot.control, synchronizeHost(of: slot, id: id, in: parent) else { return nil }
        control.update(element, theme: theme, animated: existing != nil && animated)
        guard synchronizeHost(of: slot, id: id, in: parent), let host = slot.host else { return nil }
        let requested = slot.frame
        let placement = control.frame(for: requested)
        guard slots[id] === slot, slot.host === host, control.mountHost === host else { return nil }
        guard slot.frame == requested else { return control }
        if let framed = control as? LoomHostFramedControl {
            framed.slotChanged(placement)
        } else if host.frame != placement {
            host.frame = placement
        }
        return slots[id] === slot && slot.host === host && control.mountHost === host ? control : nil
    }

    private func synchronizeHost(of slot: Slot, id: ObjectIdentifier, in parent: LoomHost) -> Bool {
        guard slots[id] === slot, let control = slot.control else { return false }
        if slot.host !== control.mountHost {
            detach(slot)
            guard slots[id] === slot else { return false }
            if slot.host == nil {
                let host = control.mountHost
                let key = ObjectIdentifier(host)
                slot.host = host
                if let previous = owners.updateValue(slot, forKey: key) {
                    previous.host = nil
                    slot.takePlayback(from: previous)
                    guard slot.host === host else { return false }
                }
                if let onPlaybackEvent, let player = control as? LoomMediaPlaybackControl {
                    player.onPlaybackEvent = { [weak slot] event in
                        guard let slot, let host = slot.host, slot.control?.mountHost === host else { return }
                        onPlaybackEvent(slot.element, event)
                    }
                    guard slot.host === host else { return false }
                }
                attach(parent, host)
                if owners[key] == nil { host.removeFromSuperview() }
            }
        }
        return slots[id] === slot && slot.host === control.mountHost
    }

    func syncPlayback(_ playable: (Element, LoomHost, LoomNativePlaybackControl) -> Bool) {
        for slot in owners.values {
            guard let player = slot.control as? LoomNativePlaybackControl,
                  let host = slot.host, player.mountHost === host else { continue }
            slot.setPlaying(playable(slot.element, host, player))
        }
    }

    public func host(of element: Element) -> LoomHost? { slots[ObjectIdentifier(element)]?.host }
    public func control(of element: Element) -> LoomNativeControl? { slots[ObjectIdentifier(element)]?.control }

    func focusTarget(of element: Element) -> LoomFocusTarget? {
        guard let slot = slots[ObjectIdentifier(element)], let host = slot.host,
              let input = slot.control as? LoomFocusProvider, input.mountHost === host else { return nil }
        return input.focusTarget
    }

    public func adopt(_ control: LoomNativeControl, forElementId id: String, _ element: Element?) {
        adopted[id] = control
        guard let element, let slot = slots[ObjectIdentifier(element)] else { return }
        guard slot.control !== control else { return adopted[id] = nil }
        unmount(element)
    }

    public func unmount(_ element: Element) {
        if let slot = slots.removeValue(forKey: ObjectIdentifier(element)) { detach(slot) }
    }

    public func release(_ element: Element) -> LoomHost? {
        guard let slot = slots.removeValue(forKey: ObjectIdentifier(element)), let host = slot.host else { return nil }
        slot.host = nil
        owners.removeValue(forKey: ObjectIdentifier(host))
        return host
    }

    func hitPolicy(for host: LoomHost) -> LoomNativeHitPolicy {
        owners[ObjectIdentifier(host)]?.control?.hitPolicy ?? .view
    }

    private func detach(_ slot: Slot) {
        guard let host = slot.host else { return }
        slot.host = nil
        owners.removeValue(forKey: ObjectIdentifier(host))
        host.removeFromSuperview()
        if slot.host == nil { slot.setPlaying(false) }
    }
}

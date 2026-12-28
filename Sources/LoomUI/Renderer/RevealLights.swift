import CLoomHost
import LoomCore
import LoomGeometry
#if LOOM_PORTABLE
import LoomNavigation
import LoomUI
#endif

struct RevealLights {
    struct Light {
        let ink: Ink
        let start: Double
        let opacity: (Double) -> Double?
        let place: () -> (host: Element, frame: CGRect)?
    }

    private var lights: [Light] = []
    private var placed: [(light: Light, host: Element, frame: CGRect)] = []

    var isEmpty: Bool { lights.isEmpty }
    var hosts: some Sequence<Element> { placed.lazy.map(\.host) }

    mutating func add(_ light: Light) { lights.append(light) }

    mutating func place(at time: Double) {
        guard !lights.isEmpty || !placed.isEmpty else { return }
        lights.removeAll { $0.opacity(time) == nil }
        placed.removeAll(keepingCapacity: true)
        for light in lights {
            if let (host, frame) = light.place() { placed.append((light, host, frame)) }
        }
    }

    func lie(in e: Element) -> Bool { !placed.isEmpty && placed.contains { $0.host === e } }

    func paint(in e: Element, on canvas: Canvas, at time: Double, again: (Double) -> Void) {
        for (light, host, frame) in placed where host === e {
            guard let opacity = light.opacity(time) else { continue }
            if opacity > 0 { canvas.fill(frame, light.ink.faded(opacity)) }
            again(max(1.0 / 60, light.start - time))
        }
    }
}

#if LOOM_PORTABLE
extension Screen {
    public func lightUp(_ light: LoomRevealLight) {
        guard let ink = Ink(light.color) else { return }
        let ahead = clock.now - LoomHostMotion.now()
        painter.lights.add(RevealLights.Light(ink: ink, start: light.start + ahead, opacity: { light.opacity(at: $0 - ahead) }, place: light.place))
        loom_host_redraw()
    }
}
#endif

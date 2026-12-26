import CLoomHost
import Foundation
import LoomCore

extension DocumentWindowInput {
    init?(button: UInt32, modifiers: UInt32) {
        let control = LoomSystem.current == .mac && modifiers & 2 != 0
        switch button {
        case 0: self = .primary(control: control)
        case 1: self = .context
        default: return nil
        }
    }

    static func wheel(dx: Double, dy: Double, precise: Bool, momentum: Bool) -> Self {
        let unit = precise ? 1 : Screen.wheelLineHeight
        return .scroll(dx: dx / unit, dy: dy / unit, phase: precise && !momentum ? .changed : .none, precise: precise, momentum: momentum)
    }
}

extension Screen {
    private var hearsWindowInput: Bool { runtime.hasHandler(Self.windowInputHandler) || nested.values.contains(where: \.hearsWindowInput) }

    func announce(_ input: DocumentWindowInput, at p: CGPoint) {
        guard parent == nil, painter.menu == nil, hearsWindowInput else { return }
        switch input {
        case let .scroll(dx, dy, .changed, precise, momentum):
            let phase = windowScroll == nil ? DocumentWindowInput.Phase.began : .changed
            holdWindowScroll(at: p)
            report(.scroll(dx: dx, dy: dy, phase: phase, precise: precise, momentum: momentum), at: p)
        case .scroll:
            report(input, at: p)
        case .primary, .context:
            endWindowScroll(.ended)
            report(input, at: p)
        }
    }

    private func holdWindowScroll(at p: CGPoint) {
        if let cancel = windowScroll { cancel() } else { loom_host_redraw() }
        gestures.scrollPoint = p
        windowScroll = Self.endsScrollAtRest ? clock.schedule(scrollRouter.gestureTimeout) { [weak self] in self?.endWindowScroll(.ended) } : {}
    }

    func endWindowScroll(_ phase: DocumentWindowInput.Phase) {
        guard let cancel = windowScroll else { return }
        windowScroll = nil
        cancel()
        report(.scroll(dx: 0, dy: 0, phase: phase, precise: true, momentum: false), at: gestures.scrollPoint)
    }

    private func report(_ input: DocumentWindowInput, at p: CGPoint) {
        report(input, at: p, over: CGRect(origin: .zero, size: size).contains(p))
    }

    private func report(_ input: DocumentWindowInput, at p: CGPoint, over: Bool) {
        if runtime.hasHandler(Self.windowInputHandler) { reportWindowInput(input, over: over) }
        let under = over ? child(p) : nil
        for child in nested.values where fieldIsVisible(child.hostElement) {
            child.report(input, at: child.local(p), over: child === under)
        }
    }
}

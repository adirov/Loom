import Foundation
import LoomCore

enum LoomDocumentEventBindingPolicy {
    enum MonitorTransition: Equatable {
        case install
        case keep
        case remove
    }

    enum GestureKind: Equatable {
        case magnify
        case rotate
    }

    static func shouldObserveFocusedField(hasWindow: Bool, hasFocusedFieldSlot: Bool) -> Bool {
        hasWindow && hasFocusedFieldSlot
    }

    static func needsWindowInputMonitor(hasWindow: Bool, isAppTrust: Bool, hasHandler: Bool) -> Bool {
        hasWindow && isAppTrust && hasHandler
    }

    static func monitorTransition(needed: Bool, installed: Bool) -> MonitorTransition {
        if needed { return installed ? .keep : .install }
        return installed ? .remove : .keep
    }

    static func windowInput(eventKind: LoomEventKind, dx: Double = 0, dy: Double = 0,
                            phase: LoomEventPhase = [], precise: Bool = false,
                            momentum: Bool = false, control: Bool = false) -> DocumentWindowInput {
        switch eventKind {
        case .scroll:
            let phase: DocumentWindowInput.Phase = phase.contains(.began) ? .began : phase.contains(.ended) ? .ended
                : phase.contains(.cancelled) ? .cancelled : phase.isEmpty ? .none : .changed
            return .scroll(dx: dx, dy: dy, phase: phase, precise: precise, momentum: momentum)
        case .primaryDown:
            return .primary(control: control)
        default:
            return .context
        }
    }

    static func gestureKind(for eventKind: LoomEventKind) -> GestureKind {
        eventKind == .magnify ? .magnify : .rotate
    }

    static func gestureAmount(for kind: GestureKind, magnification: CGFloat, rotation: Float) -> CGFloat {
        kind == .magnify ? magnification : CGFloat(rotation)
    }
}

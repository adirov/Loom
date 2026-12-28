import Foundation
import LoomCore

final class InputEventStub: LoomInputEvent {
    var eventKind: LoomEventKind = .scroll
    var eventWindow: LoomHostWindow?
    var eventPhase: LoomEventPhase = []
    var eventMomentum: LoomEventPhase = []
    var eventModifiers: LoomModifierFlags = []
    var rawScrollDelta: (x: Double, y: Double, count: Int) = (0, 0, 0)
    var timestamp: TimeInterval = 0
    var locationInWindow: CGPoint = .zero
    var eventNumber = 0
    var clickCount = 0
    var deltaX: CGFloat = 0
    var deltaY: CGFloat = 0
    var scrollingDeltaX: CGFloat = 0
    var scrollingDeltaY: CGFloat = 0
    var hasPreciseScrollingDeltas = true
    var isDirectionInvertedFromDevice = false
    var magnification: CGFloat = 0
    var rotation: Float = 0
    var keyCode: UInt16 = 0
    var isARepeat = false
    var characters: String?
    var charactersIgnoringModifiers: String?

    init(dx: CGFloat = 0, dy: CGFloat = 0, phase: LoomEventPhase = [], momentum: LoomEventPhase = [], modifiers: LoomModifierFlags = [], precise: Bool = true, at time: TimeInterval = 0, in window: LoomHostWindow? = nil, over point: CGPoint = .zero) {
        scrollingDeltaX = dx
        scrollingDeltaY = dy
        eventPhase = phase
        eventMomentum = momentum
        timestamp = time
        (eventModifiers, hasPreciseScrollingDeltas, eventWindow, locationInWindow) = (modifiers, precise, window, point)
    }

    init(_ kind: LoomEventKind, in window: LoomHostWindow? = nil, at point: CGPoint = .zero, dy: CGFloat = 0, key: UInt16 = 0, characters: String? = nil, clicks: Int = 1, modifiers: LoomModifierFlags = [], phase: LoomEventPhase = [], magnification: CGFloat = 0) {
        (eventKind, eventWindow, locationInWindow, keyCode, self.characters, charactersIgnoringModifiers, eventModifiers, eventPhase, self.magnification) = (kind, window, point, key, characters, characters, modifiers, phase, magnification)
        (timestamp, eventNumber, clickCount, scrollingDeltaY, isDirectionInvertedFromDevice) = (LoomHostClock.now, 1, clicks, dy, true)
    }
}

typealias HostEvent = InputEventStub

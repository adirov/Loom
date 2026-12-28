import Foundation

public enum LoomFingerReach {
    case scrolls
    case pressesAtOnce
    case dragsAtOnce
    case dragsAfterHold

    public init(isInScroll: Bool, isInteractive: @escaping (Element) -> Bool, hit: ((Element) -> Bool) -> Element?) {
        let control = hit(isInteractive)
        if let control, control.kind == .chartPreview || RowDrag.leavesPress(to: control.kind) {
            let slides = [.slider, .stepSlider, .colorPicker, .chartPreview].contains(control.kind) && !control.style.disabled
            self = slides ? .dragsAtOnce : .scrolls
            return
        }
        if let (loop, row) = RowDrag.row(isInteractive: isInteractive, hit: hit), let index = loop.reorderIndex(of: row), loop.movableRange(around: index) != nil {
            self = .dragsAfterHold
            return
        }
        let dragged = hit { $0.style.onDrag != nil && !$0.style.disabled }
        guard let dragged, !(dragged.style.yieldsToControls && dragged.isBelowControl(isInteractive: isInteractive, hit: hit)) else {
            self = .scrolls
            return
        }
        let holds = dragged.style.onLongPress != nil
        let waits = isInScroll || hit { $0.scrollsContent || !holds && $0.style.onMenu != nil && !$0.style.disabled } != nil
        self = waits ? .dragsAfterHold : holds ? .pressesAtOnce : .dragsAtOnce
    }
}

public enum LoomHostPointerButtons {
    public private(set) static var pressed = 0

    public static func followMouse(kind: UInt32, button: UInt32) {
        switch kind {
        case 1:
            switch button {
            case 0: pressed |= 1
            case 1: pressed |= 2
            case 2: pressed |= 4
            default: break
            }
        case 2:
            switch button {
            case 0: pressed &= ~1
            case 1: pressed &= ~2
            case 2: pressed &= ~4
            default: break
            }
        case 0 where button == 0, 4:
            pressed = 0
        default:
            break
        }
    }
}

public struct LoomFingerDrag {
    public enum Event: UInt32 {
        case down
        case held
        case moved
        case up
        case cancelled
    }

    public enum Step: Equatable {
        case press(CGPoint, lifts: Bool)
        case move(CGPoint)
        case release(CGPoint)
        case menu(CGPoint)
        case cancel
    }

    static let slop: CGFloat = 8

    private var claim: (point: CGPoint, slop: CGFloat, isPressed: Bool)?

    public init() {}

    public var isClaimed: Bool { claim != nil }

    public mutating func follow(_ event: Event, at point: CGPoint, reach: (CGPoint) -> LoomFingerReach) -> [Step] {
        if event == .down || event == .held {
            if event == .held, claim != nil { return [] }
            let reach = reach(point), isPressed = event == .down
            let claims = isPressed ? reach == .pressesAtOnce || reach == .dragsAtOnce : reach == .dragsAfterHold
            claim = claims ? (point, reach == .dragsAtOnce ? 0 : Self.slop, isPressed) : nil
            return claims && isPressed ? [.press(point, lifts: false)] : []
        }
        guard let (last, slop, isPressed) = claim else { return [] }
        let leaves = hypot(point.x - last.x, point.y - last.y) > slop
        if event != .moved { claim = nil }
        switch event {
        case .cancelled: return isPressed ? [.cancel] : []
        case .up where !isPressed: return [.menu(last)]
        case .up: return leaves ? [.move(point), .release(point)] : [.release(last)]
        default:
            guard leaves else { return [] }
            claim = (point, 0, true)
            return isPressed ? [.move(point)] : [.press(last, lifts: true), .move(point)]
        }
    }
}

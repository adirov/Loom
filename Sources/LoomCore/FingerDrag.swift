import Foundation

public enum LoomFingerReach {
    case scrolls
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
        let waits = hit { element in
            guard !element.style.disabled else { return false }
            if element.scrollsContent { return true }
            return element.style.onMenu != nil && element.style.onLongPress == nil
        }
        self = !isInScroll && waits == nil ? .dragsAtOnce : .dragsAfterHold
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

    private enum Phase {
        case free
        case holds(CGPoint)
        case drags(CGPoint)
    }

    static let slop: CGFloat = 8

    private var phase = Phase.free

    public init() {}

    public var isClaimed: Bool {
        if case .free = phase { return false }
        return true
    }

    public mutating func follow(_ event: Event, at point: CGPoint, reach: (CGPoint) -> LoomFingerReach) -> [Step] {
        let last = phase
        switch (event, last) {
        case (.down, _):
            phase = reach(point) == .dragsAtOnce ? .drags(point) : .free
            return isClaimed ? [.press(point, lifts: false)] : []
        case (.held, .drags), (.held, .holds):
            return []
        case (.held, .free):
            phase = reach(point) == .dragsAfterHold ? .holds(point) : .free
            return []
        case let (.moved, .holds(start)):
            guard hypot(point.x - start.x, point.y - start.y) > Self.slop else { return [] }
            phase = .drags(point)
            return [.press(start, lifts: true), .move(point)]
        case (.moved, .drags):
            phase = .drags(point)
            return [.move(point)]
        case let (.up, .holds(start)):
            phase = .free
            return [.menu(start)]
        case let (.up, .drags(last)):
            phase = .free
            return last == point ? [.release(point)] : [.move(point), .release(point)]
        case (.cancelled, .drags):
            phase = .free
            return [.cancel]
        case (.cancelled, _), (.moved, .free), (.up, .free):
            phase = .free
            return []
        }
    }
}

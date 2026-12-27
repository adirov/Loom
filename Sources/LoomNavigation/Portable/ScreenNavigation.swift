import LoomCore

struct ScreenNavigation<Screen: AnyObject> {
    struct Turn {
        fileprivate let number: Int
        let screen: Screen, previous: Screen
    }

    var stack: ScreenStack<Screen>
    private(set) var displayed: Screen
    var isLocked = false
    private var number = 0

    init(root: Screen) {
        stack = ScreenStack(root: root)
        displayed = root
    }

    var previous: Screen? { stack.screens.dropLast().last }

    mutating func begin(_ screen: Screen) -> Turn {
        number &+= 1
        isLocked = true
        return Turn(number: number, screen: screen, previous: displayed)
    }

    mutating func show(_ turn: Turn) { displayed = turn.screen }

    func hasLeft(_ turn: Turn) -> Bool { displayed !== turn.previous }

    func isCurrent(_ turn: Turn) -> Bool { number == turn.number && displayed === turn.screen }

    mutating func unlock(after turn: Turn) {
        if number == turn.number { isLocked = false }
    }
}

struct ScreenFocus {
    private var memories: [ObjectIdentifier: LoomFocusReturn] = [:]

    var count: Int { memories.count }

    mutating func remember(_ focus: LoomFocusReturn, for screen: AnyObject, page: LoomHost) {
        guard focus.isField(of: page) else { return }
        memories[ObjectIdentifier(screen)] = focus
    }

    mutating func forget(_ screen: AnyObject) { memories.removeValue(forKey: ObjectIdentifier(screen)) }

    mutating func take(for screen: AnyObject, page: LoomHost, in window: LoomHostWindow) -> LoomFocusTarget? {
        memories.removeValue(forKey: ObjectIdentifier(screen))?.target(in: window) { $0.isInside(page) }
    }
}

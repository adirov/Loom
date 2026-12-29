import Foundation

public struct LoomDropContents: Equatable {
    public let kinds: UInt8
    public let files: [String]
    public let text: String
    public let board: String

    public init(kinds: UInt8, files: [String] = [], text: String = "", board: String = "") {
        self.kinds = kinds
        self.files = files
        self.text = text
        self.board = board
    }

    public init(files: [String], hasImage: Bool, text: String?, board: String) {
        var kinds: UInt8 = 0
        if !files.isEmpty { kinds |= DropKinds.files }
        if hasImage { kinds |= DropKinds.image }
        if text != nil { kinds |= DropKinds.text }
        self.init(kinds: kinds, files: files, text: text ?? "", board: board)
    }

    public func hoverArguments(revealed: Bool) -> [Value] {
        [DropKinds.list(kinds), .list(revealed ? files.map { .string($0) } : []), .string(revealed ? text : "")]
    }

    public var dropArguments: [Value] { hoverArguments(revealed: true) + [.string(board)] }
}

public struct LoomDropTargets {
    private struct Target {
        weak var element: Element?
    }

    private var targets: [Target] = []

    public var isEmpty: Bool { targets.isEmpty }
    public var elements: [Element] { targets.compactMap(\.element) }

    public static func accepts(_ element: Element, kinds: UInt8) -> Bool {
        (element.style.onDrop != nil || element.style.onDropHover != nil) && !element.style.disabled && element.style.dropKinds & kinds != 0
    }

    public static func chain(from element: Element?, kinds: UInt8) -> [Element] {
        var chain: [Element] = []
        var next = element
        while let element = next {
            if accepts(element, kinds: kinds) { chain.append(element) }
            next = element.parent
        }
        return chain.reversed()
    }

    public mutating func move(to chain: [Element]) -> (left: [Element], entered: [Element]) {
        let old = elements
        targets = chain.map { Target(element: $0) }
        return (old.filter { element in !chain.contains { $0 === element } }.reversed(),
                chain.filter { element in !old.contains { $0 === element } })
    }
}

public final class LoomDropSession {
    public var contents: LoomDropContents
    private var targets = LoomDropTargets()

    public init(_ contents: LoomDropContents) {
        self.contents = contents
    }

    public var isTaken: Bool { !targets.isEmpty }
    public var elements: [Element] { targets.elements }

    public func accepts(_ element: Element) -> Bool {
        LoomDropTargets.accepts(element, kinds: contents.kinds)
    }

    public func lands(on element: Element) -> Bool {
        element.style.onDrop != nil && accepts(element)
    }

    @discardableResult
    public func move(over element: Element?, in runtime: LoomRustSession) -> Bool {
        let (left, entered) = targets.move(to: LoomDropTargets.chain(from: element, kinds: contents.kinds))
        guard !left.isEmpty || !entered.isEmpty else { return false }
        let content = contents.hoverArguments(revealed: runtime.trust >= .app)
        func report(_ element: Element, _ hovering: Bool) {
            guard let action = element.style.onDropHover else { return }
            runtime.perform(action: action, on: element, arguments: [.bool(hovering)] + content)
        }
        for element in left { report(element, false) }
        for element in entered { report(element, true) }
        return true
    }

    public func hover(in runtime: @autoclosure () -> LoomRustSession, over element: () -> Element?, relayout: () -> Void) -> Bool {
        guard contents.kinds != 0 else { return false }
        if move(over: element(), in: runtime()) {
            relayout()
            if move(over: element(), in: runtime()) { relayout() }
        }
        return isTaken
    }

    public func drop(on element: Element?, in runtime: LoomRustSession) -> Bool {
        guard let element, lands(on: element), let action = element.style.onDrop else { return false }
        runtime.perform(action: action, on: element, arguments: contents.dropArguments)
        return true
    }
}

public struct LoomDropShieldPlan {
    public private(set) var kinds: UInt8 = 0
    private var union = CGRect.null

    public init() {}

    public static func covers(_ element: Element, isShown: Bool) -> Bool {
        let style = element.style
        return isShown && (style.onDrop != nil || style.onDropHover != nil) && !style.disabled && !style.hidden
    }

    public mutating func cover(_ frame: CGRect, kinds: UInt8) {
        union = union.union(frame)
        self.kinds |= kinds
    }

    public func area(in bounds: CGRect) -> CGRect? {
        let area = union.intersection(bounds)
        return area.isNull || area.isEmpty ? nil : area
    }
}

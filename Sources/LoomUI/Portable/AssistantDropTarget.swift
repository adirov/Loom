import Foundation
import LoomCore

public struct AssistantDropTarget {
    public let id: String
    public let zone: AssistantContextZone
    public let chipLabel: String
    public let title: String
    public let symbol: String
    public let highlightRectInWindow: CGRect
    public let cornerRadius: CGFloat
    public weak var host: LoomHost?
    public weak var hostWindow: LoomHostWindow?
    public let conversationKey: String?
    public let contextSummary: () -> String?
    public let metadata: [String: String]

    public var chipTitle: String {
        AssistantContextPolicy.chipTitle(chipLabel)
    }

    public var highlightRectInScreen: CGRect? {
        guard let hostWindow, !highlightRectInWindow.isEmpty else { return nil }
        return CGRect(origin: hostWindow.convertPoint(toScreen: highlightRectInWindow.origin), size: highlightRectInWindow.size)
    }

    public init(
        id: String,
        zone: AssistantContextZone,
        chipLabel: String,
        title: String,
        symbol: String? = nil,
        highlightRectInWindow: CGRect,
        cornerRadius: CGFloat = 10,
        view: LoomHost?,
        window: LoomHostWindow? = nil,
        conversationKey: String? = nil,
        metadata: [String: String] = [:],
        contextSummary: @escaping () -> String?
    ) {
        self.id = id
        self.zone = zone
        self.chipLabel = chipLabel
        self.title = title
        self.symbol = AssistantContextPolicy.defaultSymbol(symbol, for: zone)
        self.highlightRectInWindow = highlightRectInWindow
        self.cornerRadius = cornerRadius
        self.host = view
        self.hostWindow = window ?? (view as? LoomFocusHost)?.frameWindow
        self.conversationKey = conversationKey
        self.metadata = metadata
        self.contextSummary = contextSummary
    }
}

public protocol AssistantContextProviding: AnyObject {
    func assistantContextTarget(atWindowPoint point: CGPoint) -> AssistantDropTarget?
    func assistantDefaultContextTarget() -> AssistantDropTarget?
}

public extension AssistantContextProviding {
    func assistantDefaultContextTarget() -> AssistantDropTarget? {
        nil
    }
}

protocol AssistantContextView: LoomHost {
    var alphaValue: CGFloat { get }
    var contextParent: AssistantContextView? { get }
    var contextChildren: [AssistantContextView] { get }
    var attachedContext: AssistantContextProviding? { get }
    var controllerContext: AssistantContextProviding? { get }
    var hidesContextText: Bool { get }
    var contextText: String? { get }
    func contextView(atWindowPoint point: CGPoint) -> AssistantContextView?
    func contextPoint(fromWindow point: CGPoint) -> CGPoint
    func contextBounds(in root: AssistantContextView) -> CGRect
}

protocol AssistantContextWindow: AnyObject {
    var contextRoot: AssistantContextView? { get }
    var contextOwners: [AnyObject?] { get }
}

extension AssistantContextPolicy {
    static func target(in window: AssistantContextWindow, at point: CGPoint) -> AssistantDropTarget? {
        let root = window.contextRoot
        if let root, let target = targetUnder(root, at: point) ?? targetInside(root, at: point) { return target }
        for case let owner as AssistantContextProviding in [window] + window.contextOwners + [root] {
            if let target = owner.assistantContextTarget(atWindowPoint: point) { return target }
        }
        return nil
    }

    private static func targetUnder(_ root: AssistantContextView, at point: CGPoint) -> AssistantDropTarget? {
        var current = root.contextView(atWindowPoint: point)
        while let view = current {
            if let target = target(of: view, at: point) ?? view.controllerContext?.assistantContextTarget(atWindowPoint: point) { return target }
            current = view.contextParent
        }
        return nil
    }

    private static func targetInside(_ view: AssistantContextView, at point: CGPoint) -> AssistantDropTarget? {
        guard isShown(view), view.bounds.contains(view.contextPoint(fromWindow: point)) else { return nil }
        for child in view.contextChildren.reversed() {
            if let target = targetInside(child, at: point) { return target }
        }
        return target(of: view, at: point)
    }

    private static func target(of view: AssistantContextView, at point: CGPoint) -> AssistantDropTarget? {
        (view as? AssistantContextProviding)?.assistantContextTarget(atWindowPoint: point)
            ?? view.attachedContext?.assistantContextTarget(atWindowPoint: point)
    }

    private static func isShown(_ view: AssistantContextView) -> Bool {
        !view.isHidden && isVisibleAlpha(view.alphaValue)
    }

    static func visibleTexts(in root: AssistantContextView, skipping: [AssistantContextView], limit: Int) -> [String] {
        var result: [String] = []
        var seen = Set<String>()
        func walk(_ view: AssistantContextView) {
            guard result.count < limit, isShown(view), !skipping.contains(where: { $0 === view }),
                  view.contextBounds(in: root).intersects(root.bounds), !view.hidesContextText else { return }
            appendVisibleText(view.contextText, into: &result, seen: &seen, limit: limit)
            view.contextChildren.forEach(walk)
        }
        walk(root)
        return result
    }

    static func sharedText(of runtime: LoomRustSession, trust: LoomTrust) -> String? {
        guard trust == .app, let state = runtime.document.meta["agentVisibleTextState"]?.asString else { return nil }
        return runtime.value(of: state)?.asString
    }
}

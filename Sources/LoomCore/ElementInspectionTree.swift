import Foundation
import LoomGeometry

public struct ElementInspectionQuery {
    public static let everything = ElementInspectionQuery(limit: 5001, details: true, tokens: 64000, analysis: true)

    let limit: Int
    let details: Bool
    let element: String?
    let question: String?
    let tokens: Int
    let analysis: Bool

    public init(limit: Int, details: Bool = false, element: String? = nil, question: String? = nil, tokens: Int = 8000, analysis: Bool = false) {
        (self.limit, self.details, self.element) = (limit, details, element)
        (self.question, self.tokens, self.analysis) = (question, tokens, analysis)
    }

    var budget: Int { analysis ? 8 << 20 : min(64000, max(256, tokens)) * 3 }
}

enum ElementInspectionLimits {
    static func coordinate(_ value: CGFloat) -> Int {
        value.isFinite ? Int(max(-1_000_000, min(1_000_000, value))) : 0
    }

    static func isSecure(_ element: Element) -> Bool {
        element.style.secure || !element.style.secretField.isEmpty || !element.style.secretText.isEmpty
    }

    static func markTruncated(_ rows: inout [[String: Any]], limit: Int) {
        guard rows.count == limit, limit > 1 else { return }
        rows.removeLast()
        rows[limit - 2]["more"] = true
    }
}

private struct ElementInspectionWalk {
    let inspector: LoomElementInspector
    let query: ElementInspectionQuery
    let redactor: LoomRedactor
    var rows: [[String: Any]] = []
    var remaining: Int
    var root: (prefix: String, depth: Int)?

    var isFull: Bool { rows.count >= query.limit || remaining <= 0 }

    mutating func visit(_ e: Element, depth: Int, path: String) -> Bool {
        if !query.details && e.style.hidden { return true }
        guard add(e, depth: depth, path: path, ancestors: sequence(first: e, next: \.parent).dropFirst()) else { return false }
        let level = e.kind.isTransparent ? depth : depth + 1
        for (index, child) in e.children.enumerated() where e.hostsChosenAlternative(child) {
            let childPath = query.details || query.element != nil ? path + ".\(index)" : ""
            if !visit(child, depth: level, path: childPath) { return false }
        }
        return true
    }

    mutating func add(_ e: Element, depth: Int, path: String, ancestors: some Sequence<Element>) -> Bool {
        guard !isFull else { return false }
        if let root, !path.hasPrefix(root.prefix) { return false }
        if root == nil, let filter = query.element {
            guard filter == e.style.id || filter == path else { return true }
            root = (path + ".", depth)
        }
        if e.kind.isTransparent { return true }
        let frame = inspector.drawnFrameInRoot(e)
        var item = summary(e, depth: depth - (root?.depth ?? 0), frame: frame)
        if query.details {
            inspector.inspect(e, ancestors: ancestors, frame: frame, path: path, question: query.question, redactor: redactor, item: &item)
            if let text = item["text"] as? String { item["text"] = String(text.prefix(256)) }
            guard let data = try? JSONSerialization.data(withJSONObject: item) else { return false }
            remaining -= data.count + 1
            if remaining < 0 {
                if !rows.isEmpty { rows[rows.count - 1]["more"] = true }
                return false
            }
        }
        rows.append(item)
        return query.question == nil && !isFull
    }

    private func summary(_ e: Element, depth: Int, frame: CGRect) -> [String: Any] {
        let place = [frame.minX, frame.minY, frame.width, frame.height].map(ElementInspectionLimits.coordinate)
        var item: [String: Any] = ["kind": "\(e.kind)", "depth": depth, "frame": place]
        if ElementInspectionLimits.isSecure(e) {
            item["secure"] = true
            if !e.style.text.isEmpty { item["text"] = LoomRustSession.redacted }
        } else {
            if !e.style.text.isEmpty { item["text"] = redactor.text(e.style.text) }
            if e.style.binding != nil || e.kind == .toggle { item["value"] = e.style.value }
        }
        if !e.style.id.isEmpty { item["id"] = e.style.id }
        if inspector.isInteractive(e) { item["tappable"] = true }
        return item
    }
}

extension LoomElementInspector {
    public func inspectionTree(_ query: ElementInspectionQuery) -> [[String: Any]] {
        var walk = ElementInspectionWalk(inspector: self, query: query, redactor: runtime.redactor(),
                                         remaining: query.budget)
        _ = walk.visit(runtime.root, depth: 0, path: "@0")
        return walk.rows
    }

    public func inspectionOfEverything() -> [[String: Any]] {
        var rows = inspectionTree(.everything)
        ElementInspectionLimits.markTruncated(&rows, limit: ElementInspectionQuery.everything.limit)
        return rows
    }
}

extension ElementInspectionHost {
    package func projectedTree(_ query: ElementInspectionQuery, visit: (Bool, (Element, Int, String) -> Bool) -> Void) -> [[String: Any]] {
        var walk = ElementInspectionWalk(inspector: elementInspector, query: query, redactor: runtime.redactor(), remaining: query.budget)
        var branch: [(prefix: String, element: Element)] = []
        visit(query.details) { element, depth, path in
            if query.details {
                while let last = branch.last, !path.hasPrefix(last.prefix) { branch.removeLast() }
                branch.append((path + ".", element))
            }
            return walk.add(element, depth: depth, path: path, ancestors: branch.dropLast().reversed().lazy.map(\.element))
        }
        if query.analysis && query.limit == ElementInspectionQuery.everything.limit {
            ElementInspectionLimits.markTruncated(&walk.rows, limit: query.limit)
        }
        return walk.rows
    }

    public func inspectionTree(_ query: ElementInspectionQuery) -> [[String: Any]] {
        elementInspector.inspectionTree(query)
    }

    public func inspectionOfEverything() -> [[String: Any]] {
        elementInspector.inspectionOfEverything()
    }
}

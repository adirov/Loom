import CLoomHost
import Foundation
import LoomCore

#if LOOM_PORTABLE
import LoomNavigation
@_spi(LoomDesktop) import LoomUI

public final class DocumentPart {
    public let node: Access.Node
    public fileprivate(set) var links: [DocumentPart] = []
    private var isRead = false

    init(_ node: Access.Node) { self.node = node }

    fileprivate static func parts(of nodes: [Access.Node]) -> [DocumentPart] {
        nodes.reduce(into: []) { parts, node in
            if node.role == .link, node.part > 0, let text = parts.last, text.node.element === node.element { text.links.append(DocumentPart(node)) } else { parts.append(DocumentPart(node)) }
        }
    }

    fileprivate func read() -> [Access.Node] {
        guard !isRead else { return [] }
        isRead = true
        return [node] + links.flatMap { $0.read() }
    }
}

struct HostedOwners {
    private struct Entry { weak var owner: AnyObject?; let id: UInt64 }

    private static var last: UInt64 = 1 << 62
    private var entries: [ObjectIdentifier: Entry] = [:]
    let viewID = HostedOwners.nextID()

    private static func nextID() -> UInt64 { last += 1; return last }

    mutating func name(_ nodes: inout [Access.Node], of screen: Screen) {
        var named: [ObjectIdentifier: Entry] = [:]
        for index in nodes.indices where nodes[index].screen === screen && nodes[index].hostedID == nil {
            guard let owner = nodes[index].owner, owner !== screen else { continue }
            let key = ObjectIdentifier(owner), known = entries[key].flatMap { $0.owner === owner ? $0 : nil }
            let entry = known ?? Entry(owner: owner, id: Self.nextID())
            (named[key], nodes[index].hostedID) = (entry, entry.id)
        }
        entries = named
    }
}

extension Screen {
    private static let roleAliases: [String: LoomAccessibilityRole] = ["busyIndicator": .progressIndicator, "incrementor": .slider]

    var hidesHostedViews: Bool { isAccessibilityHidden && !accessHost().isOutside && (hostingView?.hostAccessibilityChildren != nil || hostingView?.hostAccessibilityIsElement != nil || spokenEditor != nil) }

    var isReadSecretly: Bool { sequence(first: self, next: \.parent).contains(where: \.isSecret) }

    func performHosted(_ node: Access.Node, _ action: Access.Action, value: Double, text: String) {
        #if LOOM_PORTABLE && !os(Android)
        if let page = node.owner as? RustHostedPage {
            let reveal = node.enabled && (action == .press || action == .menu) ? node.proxy : nil
            guard node.role == .scrollBar || reveal != nil else { return node.act?(action, value, text) ?? () }
            guard !isReadSecretly, page === hostedPage, page.settle() else { return }
            if let reveal {
                guard page.handle == reveal.page, let model = node.proxyModel, let view = hostingView, view.trust == .app,
                      let policy = view.accessibilityRowProxyPolicy?(), policy.includes, policy.model === model, policy.id == reveal.name,
                      let row = view.element(id: reveal.name), page.handles([row]).first.map({ UInt64(truncatingIfNeeded: $0.id) }) == node.hostedInstance, hostShows(row) else { return }
            }
        }
        #endif
        guard let root = sequence(first: self, next: \.parent).reversed().first,
              let now = root.accessNodes().first(where: { $0.owner === node.owner && $0.id == node.id && $0.screen === self && $0.proxy?.name == node.proxy?.name && $0.proxyModel === node.proxyModel && (node.role != .scrollBar || $0.role == .scrollBar && $0.part == node.part && $0.hostedInstance == node.hostedInstance) }), now.enabled || action == .reveal, action != .named || now.names == node.names else { return }
        if !performEditor(node, now, action, text: text) { now.act?(action, value, text) }
        loom_host_redraw()
    }

    func hostNode(in area: CGRect) -> Access.Node? {
        guard parent?.isReadSecretly != true, hostingView?.superview?.isInSecureTextField != true else { return nil }
        let editor = spokenEditor
        guard let view = hostingView, editor != nil || view.hostAccessibilityIsElement?() ?? (viewSpeech?().role != nil && !isAccessibilityHidden) else { return nil }
        var read = view.accessibility
        read.label = view.accessibilityLabel()
        let node = node(read, owner: self, frame: area, hitTest: accessHitTest(), hostedID: hostedOwners.viewID)
        return editor.map { editorNode(node, of: view, $0) } ?? node
    }

    func hostMark(in area: CGRect) -> Access.Node? {
        guard let view = hostingView, view.hostAccessibilityIsElement != nil || view.hostAccessibilityChildren != nil || view.hostedAccessibilityList != nil || view.accessibility.isSecure || view.documentTextInput != nil else { return nil }
        return Access.Node(element: runtime.root, screen: self, role: .group, frame: area, marksHost: true)
    }

    static func placeHosts(_ nodes: [Access.Node], readsSensitive: Bool) -> [Access.Node] {
        let marked = Set(nodes.lazy.filter(\.marksHost).compactMap { $0.host.map(ObjectIdentifier.init) })
        guard !marked.isEmpty else { return nodes }
        let inside = Dictionary(grouping: nodes) { node in
            node.hosts.lazy.dropFirst(node.marksHost ? 1 : 0).map(ObjectIdentifier.init).first(where: marked.contains)
        }
        func placed(_ node: Access.Node) -> [Access.Node] {
            guard node.marksHost, let screen = node.screen, let view = screen.hostingView else { return [node] }
            return screen.hostedNodes(of: view, (inside[ObjectIdentifier(view)] ?? []).flatMap(placed), in: node.frame, readsSensitive: readsSensitive)
        }
        return (inside[nil] ?? []).flatMap(placed)
    }

    private func hostedNodes(of view: LoomView, _ inside: [Access.Node], in area: CGRect, readsSensitive: Bool) -> [Access.Node] {
        let own = hostNode(in: area).map { [$0] } ?? []
        guard !view.accessibility.isSecure, view.documentTextInput == nil else { return own }
        let parts = DocumentPart.parts(of: inside)
        guard let children = view.hostedAccessibilityChildren(of: parts) else { return own + inside }
        lazy var held: [ObjectIdentifier: [DocumentPart]] = parts.reduce(into: [:]) { held, part in
            for host in part.node.hosts.prefix(while: { $0 !== view }) { held[ObjectIdentifier(host), default: []].append(part) }
        }
        let isSecret = isReadSecretly, hitTest = accessHitTest()
        var seen: [ObjectIdentifier: AnyObject] = [:]
        func nodes(of item: Any, depth: Int) -> [Access.Node] {
            if let part = item as? DocumentPart { return part.read() }
            if let hosted = item as? LoomHostView { return (held[ObjectIdentifier(hosted)] ?? []).flatMap { $0.read() } }
            let owner = item as AnyObject
            guard depth < Access.Node.deepestHost, !isSecret, seen.updateValue(owner, forKey: ObjectIdentifier(owner)) == nil,
                  let read = (item as? LoomSpokenPart)?.read() ?? LoomView.readHostAccessibility(item), !read.isWithheld(readsSensitive: readsSensitive) else { return [] }
            let frame = (read.screenFrame.flatMap { frame in view.window.map { CGRect(origin: $0.convertPoint(fromScreen: frame.origin), size: frame.size) } } ?? area).intersection(area)
            let row = read.isElement ? [node(read, owner: owner, frame: frame.isNull || frame.isEmpty ? .zero : frame, hitTest: hitTest)] : []
            return read.isSecure ? row : row + read.children.flatMap { nodes(of: $0, depth: depth + 1) }
        }
        var found = children.flatMap { nodes(of: $0, depth: 0) }
        hostedOwners.name(&found, of: self)
        return own + found
    }

    private func node(_ read: LoomHostAccessibility, owner: AnyObject, frame: CGRect, hitTest: ((CGPoint) -> Bool)?, hostedID: UInt64? = nil) -> Access.Node {
        let isSecret = read.isSecure || isReadSecretly
        let role = isSecret ? .secret : (read.role.flatMap { Self.roleAliases[$0] ?? LoomAccessibilityRole(named: $0) } ?? viewSpeech?().role).map(Access.Role.init) ?? .group
        var node = Access.Node(element: runtime.root, screen: self, role: role, frame: !frame.isEmpty && hitTest?(CGPoint(x: frame.midX, y: frame.midY)) == false ? .zero : frame,
                               label: read.label ?? "", help: read.help ?? "", enabled: read.isEnabled, focused: read.isFocused, selected: read.isSelected ? true : nil, actions: .init(hostedNames: read.isEnabled ? read.actions.map(\.name) : []), owner: owner, hostedID: hostedID)
        if role.holdsState { node.on = (read.value as? Bool) ?? (read.value as? Int).map { $0 != 0 } ?? false } else if !isSecret, let value = read.value { node.value = value as? String ?? (value as? NSAttributedString)?.string ?? "\(value)" }
        if role == .text, !node.value.isEmpty {
            (node.label, node.value) = (node.label.isEmpty || node.label == node.value ? node.value : node.label + ", " + node.value, "")
        }
        if read.reveal != nil { node.allowed.insert(.reveal) }
        if read.isEnabled {
            if read.press != nil { node.allowed.insert(.press) }
            if read.showMenu != nil { node.allowed.insert(.menu) }
            if read.adjust != nil { node.allowed.insert(.adjust) }
        }
        node.act = { action, value, _ in
            switch action {
            case .press: _ = read.press?()
            case .menu: _ = read.showMenu?()
            case .increment, .decrement: _ = read.adjust?(action == .increment)
            case .reveal: _ = read.reveal?()
            case .named: Int(exactly: value).flatMap { read.actions.indices.contains($0) ? read.actions[$0] : nil }.map { _ = $0.run() }
            case .focus, .edit, .select: break
            }
        }
        return node
    }
}

private extension Access.Node {
    var host: LoomHostView? { screen.flatMap { sequence(first: $0, next: \.parent).lazy.compactMap(\.hostingView).first } }
    var hosts: [LoomHostView] {
        guard let host else { return [] }
        return Array(sequence(first: host) { view in (view as? LoomView)?.hostAccessibilityParent == nil ? view.viewAround : view.accessibilityParent() as? LoomHostView }.prefix(Self.deepestView))
    }
    static let deepestView = 1024, deepestHost = 64
}
#else
struct HostedOwners {}

extension Screen {
    func performHosted(_ node: Access.Node, _ action: Access.Action, value: Double, text: String) {}
    var hidesHostedViews: Bool { false }
    func hostNode(in area: CGRect) -> Access.Node? {
        guard let speech = viewSpeech?(), let role = speech.role else { return nil }
        return Access.Node(element: runtime.root, screen: self, role: Access.Role(role), frame: area, label: speech.label ?? "", owner: self)
    }
    func hostMark(in area: CGRect) -> Access.Node? { nil }
    static func placeHosts(_ nodes: [Access.Node], readsSensitive: Bool) -> [Access.Node] { nodes }
}
#endif

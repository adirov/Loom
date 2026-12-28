import AppKit
import CLoomBridge
import LoomBridge
import LoomCore

final class LoomSegmentAccessibilityItem: NSAccessibilityElement {
    let id: String
    weak var view: LoomView?, element: Element?

    init(id: String) { self.id = id; super.init() }
    private var items: [LoomSegmentAccessibility.Item] { element.map { LoomSegmentAccessibility(of: $0).items } ?? [] }

    var rust: (item: LoomSpokenItem, slot: Int)?
    private var tab: LoomSpokenSegment? { rust.map { view?.rustPage?.ownsSpoken($0.item) == true ? loom_access_segment($0.item, $0.slot, Array(id.utf8), id.utf8.count) : .init() } }
    var index: Int? { rust?.slot ?? items.firstIndex(where: { $0.id == id }) }
    override func isAccessibilityElement() -> Bool {
        if let tab { return tab.present }
        guard let view, let element else { return false }
        return index != nil && view.isMountedAccessibilityRowProxy(element)
    }
    override func accessibilityRole() -> NSAccessibility.Role? { .radioButton }
    override func accessibilityLabel() -> String? { rust == nil ? items.first(where: { $0.id == id })?.title : id }
    override func isAccessibilityEnabled() -> Bool { tab?.press ?? (element?.style.disabled == false && isAccessibilityElement()) }
    override func isAccessibilitySelected() -> Bool {
        if let tab { return tab.selected }
        guard let layer = element?.renderObject as? SegmentsLayer, let index else { return false }
        return layer.isAccessibilitySelected(id: id, index: index)
    }
    override func accessibilityValue() -> Any? { NSNumber(value: isAccessibilitySelected()) }
    override func accessibilityFrame() -> NSRect {
        if let rust, let r = tab?.frame, r.width > 0 && r.height > 0, let view, let window = view.window, let base = view.rustPage?.spokenRect(rust.item, clipped: false) {
            return window.convertToScreen(view.convert(CGRect(x: base.minX + r.x, y: base.minY + r.y, width: r.width, height: r.height), to: nil))
        }
        guard let view, let element, let layer = element.renderObject as? SegmentsLayer, let index, layer.slotFrames.indices.contains(index) else { return .zero }
        return view.screenFrame(element, clipped: false, includesOffscreen: true, relativeRect: layer.slotFrames[index])
    }
    override func accessibilityPerformPress() -> Bool {
        guard let view, let element, let index else { return false }
        if let tab { guard tab.press else { return false }; view.pickSegment(element, index, changed: !tab.selected); return true }
        guard isAccessibilityEnabled(), !view.isBusy(element), let layer = element.renderObject as? SegmentsLayer else { return false }
        view.pickSegment(element, index, changed: index != layer.selectedIndex); return true
    }
    override func accessibilityPerformShowMenu() -> Bool {
        guard isAccessibilityEnabled(), let view, let element, let index else { return false }
        if let rust, let tab {
            guard tab.menu, let target = element.menuOwner, let base = view.rustPage?.spokenRect(rust.item, clipped: false) else { return false }
            let r = tab.frame, local = CGPoint(x: r.x + r.width / 2, y: r.y + r.height / 2)
            return view.openMenu(target, at: CGPoint(x: base.minX + local.x, y: base.minY + local.y), local: target === element ? local : nil, segment: target === element ? index : -1)
        }
        return view.openSegmentMenu(element, index: index)
    }
}

final class LoomRustSpokenItem: NSAccessibilityElement {
    weak var view: LoomView?
    var identity: UInt64 = 0, frame = CGRect.zero
    override func accessibilityFrame() -> NSRect {
        guard let view, let window = view.window else { return .zero }
        return window.convertToScreen(view.convert(view.viewRect(fromProjection: frame.intersection(view.bounds)), to: nil))
    }
    override func accessibilityPerformPress() -> Bool {
        guard let view, isAccessibilityEnabled(), accessibilityRole() == .button,
              let hit = view.rustPage?.tap(at: CGPoint(x: frame.midX, y: frame.midY)), hit.identity == identity else { return false }
        view.activate(hit.element); return true
    }
    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        if selector == #selector(accessibilityPerformPress) { return accessibilityRole() == .button }
        return super.isAccessibilitySelectorAllowed(selector)
    }
}

final class LoomAccessibilityElement: NSAccessibilityElement {
    weak var view: LoomView?, element: Element?
    var prefix = "", rustInfo: LoomAccessibilityInfo?, rustItem: LoomSpokenItem?
    var link: (text: String, target: String, range: NSRange)?
    var textAction: (index: Int, id: String, label: String)? {
        didSet { if let textAction { link = (textAction.label, "", NSRange(location: NSNotFound, length: 0)) } }
    }
    var hostLink: HostTextIdentity?, groupChildren: [Any]?, focusedChild: LoomAccessibilityElement?
    var scrollArea = false, tabChildren: [ObjectIdentifier: LoomAccessibilityElement] = [:]
    private var rowProxyPolicyID: String?
    private weak var rowProxyModel: AnyObject?
    var hasRowProxyModel: Bool { rowProxyPolicyID != nil }
    private(set) var isVirtualRowProxy = false

    func adopted(by view: LoomView, _ element: Element, parent: AnyObject) -> LoomAccessibilityElement {
        (self.view, self.element) = (view, element)
        if (accessibilityParent() as AnyObject?) !== parent { setAccessibilityParent(parent) }
        return self
    }

    func bindRowProxyModel(_ model: AnyObject, id: String, virtual: Bool) { (rowProxyPolicyID, rowProxyModel, isVirtualRowProxy) = (id, model, virtual) }

    func matchesRowProxyModel(_ model: AnyObject, id: String) -> Bool { rowProxyPolicyID == id && rowProxyModel === model }

    private var isCurrentRowProxyModel: Bool {
        guard let id = rowProxyPolicyID else { return true }
        guard let view, view.trust == .app, let policy = view.accessibilityRowProxyPolicy?(), let model = policy.model else { return false }
        return policy.id == id && matchesRowProxyModel(model, id: id)
    }

    private func isCurrentLink(_ element: Element) -> Bool { hostLink.map { (element.textLayout as? TextBox)?.key.host == $0 } ?? true }

    private var info: LoomAccessibilityInfo? {
        guard isCurrentRowProxyModel, let view = view, let element = element, isCurrentLink(element) else { return nil }
        if rustInfo != nil {
            view.refreshAccessibilityGroupsIfNeeded()
            return view.accessibilityElements[ObjectIdentifier(element)] === self ? rustInfo : nil
        }
        if let label = textAction?.label ?? link?.text { return LoomAccessibilityInfo(role: .link, label: label, enabled: !element.style.disabled) }
        var info = view.accessibilityInfo(for: element, prefix: prefix)
        if let row = accessibilityParent() as? LoomAccessibilityElement, row.focusedChild === self {
            info.label = LoomSpokenView.inheritedLabel(info.label, isButton: info.role == .button, from: row.info?.label ?? "")
        }
        return info
    }

    override func accessibilityRole() -> NSAccessibility.Role? { scrollArea ? .scrollArea : info?.role.native ?? .unknown }
    override func accessibilityLabel() -> String? {
        if scrollArea { return element?.style.accessibilityLabel.isEmpty == false ? element?.style.accessibilityLabel : nil }
        let label = info?.label
        if element?.style.accessibilityRole == "staticTextValue", label?.isEmpty == true { return nil }
        return label
    }
    override func accessibilityValue() -> Any? {
        if scrollArea, let element { return NSNumber(value: element.scrolledFraction) }
        let value = info?.value
        guard let view, let element else { return value?.native }
        return view.valueWhileBusy(value, of: element, loading: LoomView.busyLoadingText)?.native
    }
    override func accessibilityHelp() -> String? { info?.help }
    override func isAccessibilityEnabled() -> Bool { info?.enabled ?? false }
    override func isAccessibilitySelected() -> Bool {
        if let rustItem { let value = loom_access_rights(rustItem, 0).selected; return value < 0 ? super.isAccessibilitySelected() : value != 0 }
        return isCurrentRowProxyModel && (element?.style.accessibilitySelected ?? super.isAccessibilitySelected())
    }

    private var mountedRowProxy: Bool? {
        guard isCurrentRowProxyModel else { return false }
        guard link == nil, let view, let element, view.wantsAccessibilityRowProxy(element) else { return nil }
        return view.isMountedAccessibilityRowProxy(element)
    }

    private var isDetachedVisibleRowProxy: Bool {
        guard hasRowProxyModel, !isVirtualRowProxy, mountedRowProxy == true, let view, let element else { return false }
        return view.isOffscreenAccessibilityRowProxy(element)
    }

    override func accessibilityFrame() -> NSRect {
        let rowProxy = mountedRowProxy
        guard rowProxy != false, let view = view, let element = element, isCurrentLink(element) else { return .zero }
        if let rustItem { return view.rustPage?.spokenBounds(rustItem, clipped: view.trust != .app || !element.style.accessibilityUnclippedFrame) ?? .zero }
        let parent = accessibilityParent() as? LoomAccessibilityElement
        if isDetachedVisibleRowProxy || parent?.isDetachedVisibleRowProxy == true { return CGRect(origin: .zero, size: view.rect(of: element).size) }
        return view.screenFrame(element, clipped: rowProxy != true && !element.style.accessibilityUnclippedFrame,
                                includesOffscreen: rowProxy == true, relativeRect: linkRect(in: view, element: element))
    }

    func hitTestFrame() -> NSRect {
        guard mountedRowProxy != false, let view = view, let element = element, isCurrentLink(element) else { return .zero }
        if let rustItem { return view.rustPage?.spokenBounds(rustItem, clipped: true) ?? .zero }
        return view.screenFrame(element, clipped: true, relativeRect: linkRect(in: view, element: element))
    }

    private func linkRect(in view: LoomView, element: Element) -> CGRect? {
        if let textAction { return view.textActionRect(element, index: textAction.index) }
        guard view.usesAccessibilityLinkFrames, let box = element.textLayout as? TextBox,
              let range = link?.range ?? (view.singleLink(element) != nil ? box.links.first?.range : nil) else { return nil }
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: element.frame.size),
                                      inset: element.style.padding, align: element.style.textAlign)
        let linkBounds = box.rects(for: [range]).reduce(CGRect.null) { $0.union($1) }
        return linkBounds.offsetBy(dx: origin.x, dy: origin.y)
    }

    override func accessibilityChildren() -> [Any]? {
        if scrollArea { return groupChildren }
        if rustInfo != nil {
            guard let view, let element else { return nil }
            view.refreshAccessibilityGroupsIfNeeded()
            return view.accessibilityElements[ObjectIdentifier(element)] === self ? groupChildren : []
        }
        guard !isVirtualRowProxy, mountedRowProxy != false, link == nil, let view = view, let element = element else { return nil }
        if LoomAccessibilityRole(named: element.style.accessibilityRole) == .tabGroup { return view.tabGroupChildren(of: element, parent: self) }
        if LoomAccessibilityRole.exposesChildren(named: element.style.accessibilityRole) {
            if isDetachedVisibleRowProxy { return groupChildren }
            view.refreshAccessibilityGroupsIfNeeded()
            return view.accessibilityElements[ObjectIdentifier(element)] === self ? groupChildren : []
        }
        return view.focusedChild(of: self).map { [$0] } ?? view.linkChildren(of: element, parent: self)
    }

    override func setAccessibilityFocused(_ focused: Bool) {
        let rowProxy = rustItem == nil ? mountedRowProxy : nil
        guard rowProxy != false else { return }
        super.setAccessibilityFocused(focused)
        guard focused, !isDetachedVisibleRowProxy, let view = view, let element = element else { return }
        let rights = rustItem.map { loom_access_rights($0, 0) }
        if rights?.focus ?? (element.kind == .textField || element.kind.isFieldInput), view.materialize(element) != nil || view.textField(for: element)?.isEnabled == true { return view.focus(element) }
        if rights?.reveal == false { return }
        if rowProxy != true { view.reveal(element) }
        else if view.isOffscreenAccessibilityRowProxy(element) { view.reveal(element, allScrollAncestors: true) }
    }

    private var isActionlessGroupRowProxy: Bool {
        guard hasRowProxyModel, mountedRowProxy == true, let view, let element, element.style.accessibilityRole == "groupWithChildren" else { return false }
        return !view.isInteractive(element) && view.accessibilityPressAction(for: element) == nil
            && element.menuOwner == nil && view.singleLink(element) == nil
    }

    override func accessibilityPerformPress() -> Bool {
        guard let view, let element, rustItem != nil || (mountedRowProxy != false && !view.isBusy(element) && isCurrentLink(element)) else { return false }
        if isActionlessGroupRowProxy {
            if isVirtualRowProxy { _ = view.prepareAccessibilityRowAction(element) }
            return false
        }
        let route: UInt8? = rustItem.map { loom_access_rights($0, 0).press } ?? (loomRustControls ? loom_access_press(element.style.disabled, textAction != nil, link != nil,
            view.accessibilityPressAction(for: element) != nil, view.singleLink(element) != nil, element.kind == .textField || element.kind.isFieldInput, element.kind == .toggle) : nil)
        if route.map({ $0 == 0 }) ?? (element.style.disabled && (link != nil || view.singleLink(element) != nil)) { return false }
        if let textAction { return view.performAccessibilityTextAction("tap", element: element, index: textAction.index, id: textAction.id) }
        if let link { view.openLink(element, link.target); return true }
        if route.map({ $0 == 3 }) ?? (view.accessibilityPressAction(for: element) != nil) {
            guard !element.style.disabled, view.prepareAccessibilityRowAction(element), !element.style.disabled,
                  let action = view.accessibilityPressAction(for: element) else { return false }
            view.activate(element, action: action); return true
        }
        if route.map({ $0 == 4 }) ?? (view.singleLink(element) != nil) {
            guard view.prepareAccessibilityRowAction(element), let target = view.singleLink(element) else { return false }
            view.openLink(element, target); return true
        }
        if route.map({ $0 == 5 }) ?? (element.kind == .textField || element.kind.isFieldInput), view.materialize(element) != nil || view.textField(for: element) != nil {
            view.focus(element); return true
        }
        if rustItem == nil { guard view.isInteractive(element), view.prepareAccessibilityRowAction(element), view.isInteractive(element) else { return false } }
        if route.map({ $0 == 6 }) ?? (element.kind == .toggle) { view.activate(element, flipping: element) }
        else { view.activate(element) }
        return true
    }

    override func accessibilityPerformIncrement() -> Bool { adjust(up: true) }
    override func accessibilityPerformDecrement() -> Bool { adjust(up: false) }

    private func adjust(up: Bool, step: Bool = false) -> Bool {
        guard let view, let element, rustItem != nil || !view.isBusy(element) else { return false }
        if let rustItem {
            let rights = loom_access_rights(rustItem, (up ? 1 : -1) * (step ? 2 : 1))
            switch rights.adjust {
            case 1: guard let action = element.style.onAccessibilityAdjust else { return false }; view.runtime.perform(action: action, on: element, arguments: [.bool(up)])
            case 2: guard rights.changes else { return false }; view.nativeChanged(element, .int(Int(rights.value)))
            case 3: if rights.changes { view.setSlider(element, rights.value) }
            default: return false
            }
            view.updateNow()
        } else {
            let adjusted = link == nil && mountedRowProxy != false && view.adjust(element, up: up)
            guard adjusted || view.step(element, up: up) else { return false }
        }
        NSAccessibility.post(element: self, notification: .valueChanged)
        return true
    }

    override func accessibilityPerformShowMenu() -> Bool {
        guard mountedRowProxy != false, let view = view, let element = element else { return false }
        if let rustItem, !loom_access_rights(rustItem, 0).menu { return false }
        if let textAction { return view.performAccessibilityTextAction("menu", element: element, index: textAction.index, id: textAction.id) }
        if isActionlessGroupRowProxy { return isVirtualRowProxy ? view.prepareAccessibilityRowAction(element) : !isDetachedVisibleRowProxy }
        return view.openMenuForAccessibility(element, frame: rustItem.flatMap { view.rustPage?.spokenRect($0, clipped: false) })
    }

    private static let scrollToVisibleAction = NSAccessibility.Action(rawValue: "AXScrollToVisible")
    private static let pageUpAction = NSAccessibility.Action(rawValue: "AXScrollUpByPage")
    private static let pageDownAction = NSAccessibility.Action(rawValue: "AXScrollDownByPage")
    private static let pageLeftAction = NSAccessibility.Action(rawValue: "AXScrollLeftByPage")
    private static let pageRightAction = NSAccessibility.Action(rawValue: "AXScrollRightByPage")

    private var exposesRowProxyActions: Bool {
        guard mountedRowProxy != false, link == nil, let view = view, let element = element else { return false }
        return hasRowProxyModel ? isVirtualRowProxy : view.isOffscreenAccessibilityRowProxy(element)
    }

    override func responds(to selector: Selector!) -> Bool {
        if selector == #selector(accessibilityActionNames) || selector == #selector(accessibilityPerformAction(_:)) { return scrollArea || exposesRowProxyActions }
        return super.responds(to: selector)
    }

    override func accessibilityActionNames() -> [NSAccessibility.Action] {
        if scrollArea { return element?.kind == .hscroll ? [Self.pageLeftAction, Self.pageRightAction] : [Self.pageUpAction, Self.pageDownAction] }
        guard exposesRowProxyActions else { return [] }
        var actions: [NSAccessibility.Action] = []
        if isAccessibilitySelectorAllowed(#selector(accessibilityPerformPress)) { actions.append(.press) }
        if isAccessibilitySelectorAllowed(#selector(accessibilityPerformShowMenu)) { actions.append(.showMenu) }
        actions.append(Self.scrollToVisibleAction)
        return actions
    }

    override func accessibilityPerformAction(_ action: NSAccessibility.Action) {
        if scrollArea, let view, let element {
            let pages: [NSAccessibility.Action: LoomScrollPage] = [Self.pageLeftAction: .left, Self.pageRightAction: .right, Self.pageUpAction: .up, Self.pageDownAction: .down]
            if let offset = pages[action].flatMap({ element.scrollOffset(turning: $0) }) { view.scrollAxis(element, to: offset, animated: true) }
            return
        }
        guard exposesRowProxyActions, let view = view, let element = element else { return }
        switch action {
        case Self.scrollToVisibleAction: view.reveal(element, allScrollAncestors: true)
        case .press: _ = accessibilityPerformPress()
        case .showMenu: _ = accessibilityPerformShowMenu()
        default: break
        }
    }

    private func spokenActions(_ item: LoomSpokenItem, _ view: LoomView, _ e: Element) -> [LoomAccessibilityAction] {
        guard let data = try? loom_access_commands(item).bytes() else { return [] }
        var reader = LoomRustReader(data), result: [LoomAccessibilityAction] = []
        guard let controlsAt = reader.count() else { return [] }
        while !reader.isAtEnd {
            guard let kind = reader.byte(), let name = reader.text(), let index = reader.count(), let key = reader.text(), reader.integer(8) != nil else { return [] }
            var target: Element? = e
            if kind == 3 { while let row = target, row.style.onReveal == nil { target = row.parent } }
            let action = kind == 3 ? target?.style.onReveal : e.style.onAccessibilityAction
            let title = kind == 5 || kind == 6 ? view.localizedAction("VoiceOver.Common." + name, name) : name
            result.append(LoomAccessibilityAction(name: title) { [weak self, weak view, weak e, weak target] in
                guard let view, let e, let target, self?.element === e, view.rustPage?.isLive == true, !view.isBusy(e), view.isAttached(target),
                      self?.rustItem?.page == item.page, self?.rustItem?.identity == item.identity,
                      (try? loom_access_commands(item).bytes()) == data else { return false }
                if kind == 5 || kind == 6 { return self?.adjust(up: kind == 5, step: true) ?? false }
                if kind == 7 || kind == 8 { view.pickSegment(e, index, changed: kind == 7); return true }
                if kind == 9 {
                    guard let data = try? loom_access_chart(item, UInt32(index)).bytes() else { return false }
                    var answer = LoomRustReader(data), ids: [String] = []
                    if answer.byte() == 0 { guard let low = answer.double(), let high = answer.double(), low <= high else { return false }; view.runtime.writeChartRange(e, low...high) }
                    else { while !answer.isAtEnd { guard let id = answer.text() else { return false }; ids.append(id) }; view.runtime.writeChartVisible(e, ids) }
                    view.updateNow(); return true
                }
                if kind <= 2 { return e.reorderableRow.map { view.accessibilityMove($0.row, by: kind == 1 ? -1 : 1) } ?? false }
                guard let action, !target.style.disabled, !target.style.hidden,
                      kind == 3 ? (Int(target.node) == index && target.style.onReveal == action) : target.style.onAccessibilityAction == action else { return false }
                view.runtime.perform(action: action, on: target, arguments: [kind == 3 ? .string(key) : .int(index)])
                return true
            })
        }
        return controlsAt <= result.count ? result : []
    }

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        guard mountedRowProxy != false, link == nil, let view = view, let element = element else { return nil }
        let actions = rustItem.map { spokenActions($0, view, element) } ?? view.customActions(for: element)
        return actions.isEmpty ? nil : actions.map(\.appKitAction)
    }

    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        guard mountedRowProxy != false, let view = view, let element = element else { return false }
        switch selector {
        case #selector(accessibilityActionNames), #selector(accessibilityPerformAction(_:)): return scrollArea || exposesRowProxyActions
        case #selector(accessibilityPerformShowMenu): return rustItem.map { loom_access_rights($0, 0).menu } ?? (isActionlessGroupRowProxy || (link == nil && element.menuOwner != nil))
        case #selector(accessibilityPerformIncrement), #selector(accessibilityPerformDecrement):
            return rustItem.map { loom_access_rights($0, 0).adjust != 0 } ?? (link == nil && view.takesAccessibilityAdjust(element))
        case #selector(accessibilityPerformPress):
            guard isCurrentLink(element) else { return false }
            return rustItem.map { loom_access_rights($0, 0).press != 0 } ?? (isActionlessGroupRowProxy || (link == nil ? view.takesAccessibilityPress(element) : !element.style.disabled))
        default: return super.isAccessibilitySelectorAllowed(selector)
        }
    }
}

extension LoomAccessibilityRole {
    private static let nativeRoles: [NSAccessibility.Role] = [
        .button, .checkBox, .radioButton, .checkBox, .staticText, .link, .image, .slider,
        .levelIndicator, .progressIndicator, .group, .row, .menuItem, .tabGroup, .textField, .radioGroup
    ]
    var native: NSAccessibility.Role { Self.nativeRoles[Int(rawValue)] }
}

extension LoomAccessibilityValue {
    var native: Any {
        switch self {
        case let .text(text): return text
        case let .number(number): return NSNumber(value: number)
        case let .state(isOn): return NSNumber(value: isOn ? 1 : 0)
        }
    }
}

extension LoomView {
    var readsSensitive: Bool { NSWorkspace.shared.isVoiceOverEnabled }

    func linkChildren(of e: Element, parent: LoomAccessibilityElement) -> [Any]? {
        let actions = textActionAccessibilityChildren(of: e, parent: parent)
        guard let text = accessibilityTextLinks(e), !text.links.isEmpty, e.singleLink(in: text) == nil else { return actions.isEmpty ? nil : actions }
        let host = (e.textLayout as? TextBox)?.key.host
        return actions + text.links.map { link in
            let ax = LoomAccessibilityElement().adopted(by: self, e, parent: parent)
            (ax.link, ax.hostLink) = ((text.string.substring(with: link.range), link.target, link.range), host)
            return ax
        }
    }

    func focusedChild(of row: LoomAccessibilityElement) -> LoomAccessibilityElement? {
        guard let focused, let e = row.element, !row.isVirtualRowProxy, !row.scrollArea, row.groupChildren == nil, row.link == nil,
              accessibilityRole(for: e) != .tabGroup, !FocusPlan.takesText(focused), nativeView(for: focused) == nil,
              LoomFocusTraversal.speaks(focused, inside: e, readsSensitive: readsSensitive) else { row.focusedChild = nil; return nil }
        if let held = row.focusedChild, held.element === focused { return held }
        let ax = LoomAccessibilityElement().adopted(by: self, focused, parent: row)
        row.focusedChild = ax; return ax
    }

    func screenFrame(_ e: Element, clipped: Bool, includesOffscreen: Bool = false, relativeRect: CGRect? = nil) -> NSRect {
        guard let window = window else { return .zero }
        let elementFrame = rect(of: e); guard !elementFrame.isEmpty else { return .zero }
        let frame = relativeRect?.offsetBy(dx: elementFrame.minX, dy: elementFrame.minY) ?? elementFrame
        guard !frame.isEmpty else { return .zero }
        let visible = visibleFrame(frame, of: e, inScrolls: relativeRect != nil || wantsAccessibilityRowProxy(e))
        let local = LoomAccessibilityRole.clippedFrame(frame, visible: visible, clipped: clipped, includesOffscreen: includesOffscreen, trusted: trust == .app)
        guard !local.isEmpty else { return .zero }
        return window.convertToScreen(convert(local, to: nil))
    }

    public override func accessibilityChildren() -> [Any]? { hostAccessibilityChildren?(defaultAccessibilityChildren) ?? defaultAccessibilityChildren() }
    private func defaultAccessibilityChildren() -> [Any]? {
        if usesAppKitAccessibility || documentTextInput != nil { return super.accessibilityChildren() }
        if let list = activeHostedAccessibilityList { return list.rows() + NSAccessibility.unignoredChildren(from: list.supplementaryViews()) }
        return accessibilityChildren(registeringNative: nil)
    }
    public override func accessibilityRole() -> NSAccessibility.Role? { documentTextInput != nil ? .textArea : (activeHostedAccessibilityList == nil ? super.accessibilityRole() : .list) }
    public override func accessibilityRows() -> [Any]? { activeHostedAccessibilityList.map { $0.rows().compactMap { $0 as? NSAccessibilityRow } } ?? super.accessibilityRows() }
    public override func accessibilityVisibleRows() -> [Any]? { activeHostedAccessibilityList == nil ? super.accessibilityVisibleRows() : accessibilityRows() }
    public override func accessibilitySelectedRows() -> [Any]? { activeHostedAccessibilityList == nil ? super.accessibilitySelectedRows() : [] }
    public override func accessibilityParent() -> Any? { hostAccessibilityParent?(defaultAccessibilityParent) ?? defaultAccessibilityParent() }
    private func defaultAccessibilityParent() -> Any? {
        if documentTextInput != nil { return window != nil ? superview.flatMap { NSAccessibility.unignoredAncestor(of: $0) } : nil }
        return hostedListHidesAccessibilityParent ? nil : super.accessibilityParent()
    }
    private var currentAccessibilityGroupContext: LoomAccessibilityGroupContext { .init(voiceOver: readsSensitive, segmentParent: segmentAccessibilityParent.map(ObjectIdentifier.init)) }
    func refreshAccessibilityGroupsIfNeeded() {
        if accessibilityRowProxyPolicy != nil || accessibilityGroupContext != currentAccessibilityGroupContext { _ = accessibilityChildren(registeringNative: nil) }
    }

    private func ownParts(of e: Element, parent: LoomAccessibilityElement?, registeringNative registerNative: ((NSView, Element) -> Void)?) -> [Any] {
        switch e.renderObject {
        case let segments as SegmentsLayer: return segments.accessibilityItems(view: self, element: e, parent: (parent as AnyObject?) ?? segmentAccessibilityParent ?? self)
        case let picker as TimePickerLayer: picker.view = self; return [picker.accessibilityGroup]
        case let entry as KeyEntryLayer: entry.view = self; return [entry.accessibilityEntry]
        case let field as CodeFieldLayer: field.view = self; return [field.accessibilityGroup]
        default: break
        }
        switch natives[ObjectIdentifier(e)] {
        case let tokens as LoomTokenFieldControl: registerNative?(tokens.field.input, e); return tokens.field.accessibilityChildren(parent: tokens.field.input.superview ?? self)
        case let search as LoomSearchFieldControl: registerNative?(search.view, e); return search.search.accessibilityChildren(parent: search.view.superview ?? self)
        default: return []
        }
    }

    private func rustAccessibilityChildren(at point: CGPoint?) -> [Any]? {
        guard natives.isEmpty, accessibilityRowProxyPolicy == nil, let tree = rustPage?.spokenRows(at: point) else { return nil }
        var live: [ObjectIdentifier: LoomAccessibilityElement] = [:], roots: [Any] = [], nodes: [LoomAccessibilityElement] = [], cachedTabs: [ObjectIdentifier: [LoomSegmentAccessibilityItem]] = [:]
        var hitTab: LoomSegmentAccessibilityItem?
        func makeTabs(_ tabs: [(String, Bool)], of element: Element, item: LoomSpokenItem, owner: LoomAccessibilityElement) -> [LoomSegmentAccessibilityItem] {
            var pool = owner.element.flatMap { cachedTabs[ObjectIdentifier($0)] } ?? []
            return tabs.enumerated().map { index, pair in
                let tab = pool.firstIndex(where: { $0.id == pair.0 }).map { pool.remove(at: $0) } ?? LoomSegmentAccessibilityItem(id: pair.0)
                (tab.view, tab.element, tab.rust) = (self, element, (item, index)); tab.setAccessibilityParent(owner)
                if pair.1 { hitTab = tab }
                return tab
            }
        }
        for (element, parent, info, item, tabs) in tree.rows {
            let id = ObjectIdentifier(element), ax = accessibilityElements[id].flatMap { $0.element === element && $0.rustInfo != nil ? $0 : nil } ?? LoomAccessibilityElement()
            if let old = ax.groupChildren?.compactMap({ $0 as? LoomSegmentAccessibilityItem }), !old.isEmpty { cachedTabs[id] = old }
            (ax.rustInfo, ax.rustItem, ax.groupChildren) = (info, item, info.role == .tabGroup ? [] : nil)
            if element.kind == .segments, nodes.indices.contains(parent), nodes[parent].rustInfo?.role == .tabGroup {
                let group = nodes[parent]
                group.groupChildren = (group.groupChildren ?? []) + makeTabs(tabs, of: element, item: item, owner: group)
                nodes.append(ax); continue
            }
            if !tabs.isEmpty { ax.groupChildren = makeTabs(tabs, of: element, item: item, owner: ax) }
            if nodes.indices.contains(parent) {
                let group = nodes[parent]
                live[id] = ax.adopted(by: self, element, parent: group)
                group.groupChildren = (group.groupChildren ?? []) + [ax]
            } else {
                live[id] = ax.adopted(by: self, element, parent: self); roots.append(ax)
            }
            nodes.append(ax)
        }
        (accessibilityElements, accessibilityGroupContext) = (live, currentAccessibilityGroupContext)
        if let hitTab { return [hitTab] }
        if point != nil { return nodes.indices.contains(tree.hit) ? [nodes[tree.hit]] : [] }
        return roots
    }

    private func accessibilityChildren(registeringNative registerNative: ((NSView, Element) -> Void)?) -> [Any] {
        guard window != nil else { return [] }
        if let list = rustPage?.spokenList() { return list }
        if let rows = rustAccessibilityChildren(at: nil) { return rows }
        let groupContext = currentAccessibilityGroupContext; var live: [ObjectIdentifier: LoomAccessibilityElement] = [:]
        wakeSwiftLayout()
        let proxyPolicy = trust == .app ? accessibilityRowProxyPolicy?() : nil
        func collect(_ elements: [Element], parent: LoomAccessibilityElement?) -> [Any] {
            var out: [Any] = [], controls: [Int] = []
            func visit(_ e: Element) {
                var proxy: (id: String, includes: Bool, model: AnyObject?)?
                let part = accessibilityPart(of: e) {
                    proxy = proxyPolicy.flatMap { $0.id == e.style.id && wantsAccessibilityRowProxy(e) ? $0 : nil }
                    return proxy.map { $0.includes && $0.model != nil } ?? true
                }
                switch part {
                case .nothing: break
                case .ownParts: out.append(contentsOf: ownParts(of: e, parent: parent, registeringNative: registerNative))
                case .native: guard let native = nativeView(for: e) else { return }; registerNative?(native, e); out.append(native)
                case .scrollArea:
                    let id = ObjectIdentifier(e), cached = accessibilityElements[id]
                    let ax = cached.flatMap { $0.element === e && $0.scrollArea ? $0 : nil } ?? LoomAccessibilityElement()
                    ax.scrollArea = true; live[id] = ax.adopted(by: self, e, parent: parent ?? self)
                    ax.groupChildren = collect(e.children, parent: ax); out.append(ax)
                case let .item(role, holdsChildren):
                    let id = ObjectIdentifier(e), cached = accessibilityElements[id], ax: LoomAccessibilityElement
                    if let proxy, let model = proxy.model {
                        let virtual = isOffscreenAccessibilityRowProxy(e), previous = virtual ? heldVirtualAccessibilityRowProxy : heldVisibleAccessibilityRowProxy
                        if let previous, previous.isVirtualRowProxy == virtual, previous.matchesRowProxyModel(model, id: proxy.id) { ax = previous }
                        else {
                            ax = LoomAccessibilityElement(); ax.bindRowProxyModel(model, id: proxy.id, virtual: virtual)
                            if virtual { heldVirtualAccessibilityRowProxy = ax } else { heldVisibleAccessibilityRowProxy = ax }
                        }
                    } else if let cached, cached.element === e, !cached.hasRowProxyModel, !cached.scrollArea, cached.rustInfo == nil { ax = cached }
                    else { ax = LoomAccessibilityElement() }
                    live[id] = ax.adopted(by: self, e, parent: parent ?? self); ax.prefix = ""
                    ax.groupChildren = holdsChildren && !ax.isVirtualRowProxy ? collect(e.children, parent: ax) : nil
                    if role != .staticText && role != .link && role != .group { controls.append(out.count) }
                    out.append(ax)
                case .pages: for page in e.layoutChildren where page.rendered { visit(page) }
                case .children: for c in e.children where e.hostsChosenAlternative(c) { visit(c) }
                }
            }
            elements.forEach(visit)
            func element(_ index: Int) -> Element? { (out[index] as? LoomAccessibilityElement)?.element }
            let headings = LoomSpokenHeadings.find(for: controls, isText: { element($0)?.kind == .text }, label: { index in element(index).map { label(for: $0) } ?? "" }, text: { index in
                element(index).flatMap { accessibilityRole(for: $0) == .staticText ? text(of: $0) : nil }
            })
            for (index, heading) in headings { (out[index] as? LoomAccessibilityElement)?.prefix = heading }
            return out
        }
        let out = collect([runtime.root], parent: nil)
        (accessibilityElements, accessibilityGroupContext) = (live, groupContext)
        return out
    }

    public override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        hostAccessibilityHitTest?(point, { defaultAccessibilityHitTest(point) }) ?? defaultAccessibilityHitTest(point)
    }

    private func defaultAccessibilityHitTest(_ point: NSPoint) -> Any? {
        if usesAppKitAccessibility || documentTextInput != nil { return super.accessibilityHitTest(point) }
        guard let window else { return self }
        let localPoint = convert(window.convertPoint(fromScreen: point), from: nil)
        let spoken = activeHostedAccessibilityList == nil ? rustPage?.spokenList() : nil
        if activeHostedAccessibilityList == nil, spoken == nil, let hit = rustAccessibilityChildren(at: localPoint) { return hit.first ?? accessibilityHitFallback?(point) ?? self }
        if let list = activeHostedAccessibilityList {
            for view in list.supplementaryViews().reversed() where !view.isHiddenOrHasHiddenAncestor && view.accessibilityFrame().contains(point) {
                if let target = view.accessibilityHitTest(point) as? NSAccessibilityProtocol, target.isAccessibilityElement() { return target }
            }
        }
        var nativeElements: [ObjectIdentifier: Element] = [:]
        let children = spoken ?? accessibilityChildren { native, element in nativeElements[ObjectIdentifier(native)] = element }
        func inlineLink(in ax: LoomAccessibilityElement) -> LoomAccessibilityElement {
            guard usesAccessibilityLinkFrames, ax.link == nil, ax.element?.kind == .text else { return ax }
            return (ax.accessibilityChildren() as? [LoomAccessibilityElement])?.first { $0.link != nil && $0.hitTestFrame().contains(point) } ?? ax
        }
        func hit(_ children: [Any]) -> Any? {
            for child in children.reversed() {
                if let item = child as? LoomRustSpokenItem, item.accessibilityFrame().contains(point) { return item }
                if let segment = child as? LoomSegmentAccessibilityItem, let element = segment.element, accessibilityViewportContains(localPoint, element: element) {
                    let frame = rect(of: element), nearest = (element.renderObject as? SegmentsLayer).flatMap { LoomSegmentsGeometry.nearestSlot(to: localPoint.x - frame.minX, frames: $0.slotFrames) }
                    if nearest == segment.index && segment.accessibilityFrame().contains(point) { return segment }
                } else if let picker = child as? LoomTimePickerAccessibility {
                    if picker.accessibilityFrame().contains(point), let element = picker.picker?.owner, accessibilityViewportContains(localPoint, element: element) { return picker }
                } else if let entry = child as? LoomKeyEntryAccessibility {
                    if entry.accessibilityFrame().contains(point), let element = entry.entry?.owner, accessibilityViewportContains(localPoint, element: element) { return entry }
                } else if let token = child as? LoomTokenAccessibility { if token.accessibilityFrame().contains(point) { return token }
                } else if let search = child as? LoomSearchAccessibility {
                    if search.accessibilityFrame().contains(point) {
                        return (search.accessibilityChildren() ?? []).compactMap { $0 as? LoomSearchClearElement }.first { $0.accessibilityFrame().contains(point) } ?? search
                    }
                } else if let clear = child as? LoomSearchClearElement { if clear.accessibilityFrame().contains(point) { return clear }
                } else if let group = child as? LoomCodeFieldAccessibility {
                    if group.accessibilityFrame().contains(point), let field = group.field, let element = field.owner, accessibilityViewportContains(localPoint, element: element) {
                        return field.accessibilityCells.first { $0.accessibilityFrame().contains(point) } ?? group
                    }
                } else if let native = child as? NSView {
                    guard native.accessibilityFrame().contains(point), let element = nativeElements[ObjectIdentifier(native)], accessibilityViewportContains(localPoint, element: element) else { continue }
                    return native.accessibilityHitTest(point) ?? native
                } else if let ax = child as? LoomAccessibilityElement, let element = ax.element, ax.hitTestFrame().contains(point), accessibilityViewportContains(localPoint, element: element) {
                    if let group = ax.groupChildren, let child = hit(group) { return child }
                    if ax.groupChildren == nil, accessibilityRole(for: element) == .tabGroup, element.hasSegmentsDescendant,
                       let child = hit(tabGroupChildren(of: element, parent: ax).filter { $0 is LoomSegmentAccessibilityItem }) { return child }
                    if let container = element.layoutParent, ordersHitsByDepth(container) {
                        for sibling in hitChildren(container).reversed() {
                            guard let siblingAX = accessibilityElements[ObjectIdentifier(sibling)], siblingAX.hitTestFrame().contains(point), accessibilityViewportContains(localPoint, element: sibling) else { continue }
                            return inlineLink(in: siblingAX)
                        }
                    }
                    return inlineLink(in: ax)
                }
            }
            return nil
        }
        return hit(children) ?? accessibilityHitFallback?(point) ?? self
    }

    fileprivate var usesAccessibilityLinkFrames: Bool { trust == .app && runtime.document.meta["accessibilityLinkFrames"]?.isTruthy == true }

    private func accessibilityViewportContains(_ point: NSPoint, element: Element) -> Bool {
        var ancestor = element.layoutParent
        while let parent = ancestor { if parent.kind.isScroll && !rect(of: parent).contains(point) { return false }; ancestor = parent.layoutParent }
        return true
    }

    public override func accessibilityPerformPress() -> Bool { hostAccessibilityActions[#selector(accessibilityPerformPress)]?() ?? super.accessibilityPerformPress() }
    public override func accessibilityPerformShowMenu() -> Bool { hostAccessibilityActions[#selector(accessibilityPerformShowMenu)]?() ?? super.accessibilityPerformShowMenu() }
    public override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool { hostAccessibilityActions[selector] != nil || super.isAccessibilitySelectorAllowed(selector) }

    public override var accessibilityFocusedUIElement: Any? {
        if documentTextInput != nil, window?.firstResponder === self { return self }
        guard let f = focused else { return super.accessibilityFocusedUIElement }
        if let native = nativeView(for: f) { return native }
        if !usesAppKitAccessibility, activeHostedAccessibilityList == nil { refreshAccessibilityGroupsIfNeeded() }
        var p: Element? = f
        while let x = p { if let ax = accessibilityElements[ObjectIdentifier(x)], ax.element === x { return focusedChild(of: ax) ?? ax }; p = x.parent }
        return super.accessibilityFocusedUIElement
    }

    public override func isAccessibilityElement() -> Bool { hostAccessibilityIsElement?() ?? (documentTextInput != nil || activeHostedAccessibilityList != nil) }
}

extension LoomView {
    func announceBusyDone() {
        if window?.attachedSheet != nil { return }
        if let key = NSApp.keyWindow, key !== window { return }
        announceBusy(LoomView.busyDoneText)
    }
    func announceBusy(_ text: String) {
        if let busyAnnouncer { busyAnnouncer(text); return }
        guard NSWorkspace.shared.isVoiceOverEnabled else { return }
        NSAccessibility.post(element: window ?? NSApp as Any, notification: .announcementRequested, userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }
}

import Foundation
import LoomCore

extension LoomView {
    @_spi(LoomTools) public func tap(_ element: Element, at local: CGPoint? = nil) {
        activate(element, at: local)
    }

    @_spi(LoomTools) public func findTappable(_ query: String) -> Element? {
        AutomationInspectionPolicy.findTappable(in: runtime.root, query: query, isInteractive: isInteractive)
    }

    @_spi(LoomTools) public func inspectionRows() -> [[String: Any]] { inspection(nil) }

    private func inspection(_ query: ElementInspectionQuery?) -> [[String: Any]] {
        let host = LoomViewInspection(self)
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, let page = rustPage, page.isLive { return host.projectedTree(query ?? .everything, visit: { page.inspect($0, $1) }) }
        #endif
        return query.map(host.inspectionTree) ?? host.inspectionOfEverything()
    }

    @_spi(LoomTools) public func layoutFindings(safeArea: CGRect? = nil) -> [[String: Any]] {
        LoomElementIndex(inspectionRows()).validate(safeArea: safeArea ?? bounds, dark: theme.isDark)
    }

    @_spi(LoomTools) public func agentTree(limit: Int, details: Bool = false, element: String? = nil, question: String? = nil, tokens: Int = 8000, analysis: Bool = false) -> [[String: Any]] {
        inspection(ElementInspectionQuery(limit: limit, details: details, element: element, question: question, tokens: tokens, analysis: analysis))
    }

    private func reach(_ element: Element) -> LoomElementReach {
        LoomElementReach(element, in: bounds) { $0.frame.isEmpty ? self.rect(of: $0) : self.drawnFrameInRoot($0) }
    }

    private static let reachAdvice = LoomElementReach.Advice(outside: "scroll to it with scroll(…) or set width and height in the mock file",
                                                             clipped: "scroll to it with scroll(…, id:)")

    @_spi(LoomTools) public func automationVisible(_ element: Element) -> Bool { reach(element).isVisible }

    @_spi(LoomTools) public func automationHiddenReason(_ element: Element) -> String? {
        reach(element).hiddenReason(Self.reachAdvice)
    }

    @_spi(LoomTools) public func automationTapProblem(_ element: Element) -> String? {
        reach(element).tapProblem(Self.reachAdvice, responds: isInteractive)
    }

    @_spi(LoomTools) public func automationTap(_ element: Element, at local: CGPoint? = nil) -> Bool {
        guard automationVisible(element) else { return false }
        if element.style.disabled && element.kind == .button { return true }
        guard isInteractive(element) else { return element.style.disabled }
        tap(element, at: local)
        return true
    }

    @_spi(LoomTools) public func automationType(_ input: String, into element: Element) -> Bool {
        if !element.style.secretField.isEmpty { return automationTypeSecret(input, into: element) }
        guard AutomationActionPolicy.canType(visible: automationVisible(element), disabled: element.style.disabled,
                                             isTextField: element.kind == .textField || element.kind == .searchField,
                                             hasBindingOrChange: element.style.binding != nil || element.style.onChange != nil) else { return false }
        return runtime.write(.string(element.style.text + input), to: element)
    }

    func activate(_ e: Element, directInput: Bool = false, action: Int32? = nil, at local: CGPoint? = nil, turning side: Bool? = nil) {
        guard LoomPointerPress.canActivate(e, isBusy: runtime.hasBusy && e.isInBusySubtree) else { return }
        activeElement = e
        guard runtime.writeToggle(e, to: side ?? (e.style.value == 0), allowsChange: action == nil, directInput: directInput) else { return }
        if let a = action ?? e.style.onTap { runtime.perform(action: a, on: e, arguments: action == nil ? tapPointArguments(e, local) : [], directInput: directInput) }
    }
}

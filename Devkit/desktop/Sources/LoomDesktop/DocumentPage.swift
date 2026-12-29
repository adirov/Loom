#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI

final class DocumentPage: OpenedDocument {
    final class Host: LoomScreenHost {
        fileprivate(set) var shown: DocumentPage?
        private var isRemoved = false
        private var isDisplayed = false

        override var enableBack: Bool { shown?.goesBack == true }
        override var containerCornerRadius: CGFloat { 0 }
        override var backdorColor: LoomColor { shown.map { .ink($0.screen.background) } ?? .clear }
        override var defaultBarTitle: String { shown.map { $0.screen.localized($0.screen.document.title) } ?? "" }
        override var navigationBarActions: [Value]? { shown.map { $0.bar.values(for: $0.screen) } }
        override var supportSwipes: Bool { shown?.goesBack == true && (shown?.sections?.selected ?? 0) == 0 }
        override func defaultInitializer() -> LoomPlatformView {
            let view = shown?.room ?? LoomHostView(frame: _frameRect)
            view.frame = _frameRect
            return view
        }
        override func performNavigationBarAction(_ id: String) { shown?.perform(id) }
        override func escapeKeyAction() -> KeyHandlerResult { contentTakesEscape() || shown?.screen.endsOwnStep() == true || shown?.search?.takesEscape() == true || navigationController?.isLocked == true || close() ? .invoked : .rejected }
        private func contentTakesEscape() -> Bool {
            guard let shown, let documents = Desktop.window(of: shown.screen).documents, documents.layers.first !== shown || shown.search?.isShown == true else { return false }
            return documents.contentTakesEscape()
        }
        override func invokeNavigationBack() -> Bool {
            _ = close()
            return false
        }
        private func close() -> Bool { shown.map { Desktop.window(of: $0.screen).documents?.close($0) == true } == true }
        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            isDisplayed = true
        }
        override func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            isDisplayed = false
            if isRemoved { shown = nil }
        }
        override func didRemovedFromStack() {
            shown.map { Desktop.window(of: $0.screen).documents?.removed($0) }
            isRemoved = true
            if !isDisplayed { shown = nil }
        }
        override var navigationBackTitle: String? { shown.map { $0.screen.environment.strings["VoiceOver.Common.Back"] ?? "Back" } }
    }

    let host = Host()
    let goesBack: Bool
    private(set) var bar = DocumentBar()
    private var search: DocumentSearch?
    private(set) var sections: DocumentSections?
    init(_ screen: Screen, goesBack: Bool) {
        self.goesBack = goesBack
        super.init(screen)
        host.shown = self
        host.didSetReady = true
        host.barHeight = goesBack || DocumentBar.isDeclared(by: screen) ? DocumentBar.height : 0
        bar.update(from: screen)
        sections = DocumentSections(self)
    }

    override var hasKeys: Bool { screen.meta("acceptsFocus")?.isTruthy ?? true }
    override var focusesOnOpen: Bool { super.focusesOnOpen && !searches }
    private var searches: Bool { screen.meta("search")?.asString.flatMap { screen.runtime.value(of: $0) }?.isTruthy == true }
    override var keyView: LoomView { search?.isShown == true ? search?.view ?? shownView : shownView }
    override var screens: [Screen] { [screen] + (sections?.screens ?? []) }
    var shownView: LoomView { sections?.section?.document ?? document }
    var isPlaced: Bool { dressed != nil }
    var barView: LoomView? { host.navigationBarSurface }

    static func installBar() {
        guard NavigationBarStyle.loadBundled == nil, let document = try? LoomCompiler.compile(DocumentBar.source) else { return }
        NavigationBarStyle.loadBundled = { document }
        NavigationBarStyle.makeContext = { LoomUIContext(theme: .light, localize: { $0 }) }
    }

    override func replace(with next: Screen) {
        sections?.leave()
        sections?.remove()
        super.replace(with: next)
        sections = DocumentSections(self)
        host.barTitle = host.defaultBarTitle
        host.navigationBarContentDidChange()
    }

    private func perform(_ id: String) {
        if id.hasPrefix(DocumentBar.section) { return Int(id.dropFirst(DocumentBar.section.count)).map { sections?.select($0) } ?? () }
        guard let action = bar.actions.first(where: { $0.button.id == id }), action.runs, let barView, let button = barView.navigationActionFrame(id) else { return }
        screen.openMenus(under: barView.convert(button, to: nil)) { screen.send(action.event, action.arguments) }
    }

    override func takesReturn() -> Bool {
        guard let done = bar.done(of: screen) else { return super.takesReturn() }
        if done.runs { screen.send(done.event) }
        return true
    }

    override func arrange(in size: CGSize, scale: Double, time: Double) {
        guard room.superview != nil else { return }
        let size = room.bounds.size, content = place(document, in: size, scale: scale, time: time)
        let isNew = dressed == nil, list = sections?.arrange(in: size, scale: scale, time: time) ?? content
        if screen.themeIdentity != dressed { dress() }
        guard host.barHeight > 0 else { return }
        bar.update(from: screen)
        host.navigationBarContentDidChange()
        barView?.runtime.set("edge", list.map { $0.scrollOffset.y > 0 } == true ? .list([Self.hex(screen.background), Self.hex(screen.background.opaque(0))]) : .null)
        barView?.runtime.set("sides", bar.sides(of: screen, titles: shownTitles, back: goesBack, in: size.width))
        showTitles()
        followSearch(animated: !isNew)
    }

    private var dressed: Int?

    func place(_ document: LoomView, in size: CGSize, scale: Double, time: Double) -> Element? {
        let list = host.barHeight > 0 ? document.screen?.fitList(in: size, inset: DocumentBar.inset, scale: scale, time: time).list : nil
        let top = list == nil ? min(host.barHeight, size.height) : 0
        document.frame = CGRect(x: 0, y: top, width: size.width, height: size.height - top)
        return list
    }

    private var shownTitles: [String]? { sections?.spec == nil ? nil : sections?.titles }

    private func showTitles() {
        guard let sections, let barView else { return }
        document.isAccessibilityHidden = sections.spec != nil
        barView.runtime.set("titles", shownTitles.map { .list($0.map(Value.string)) } ?? .null)
        barView.runtime.set("label", .string(sections.spec?.label.map(screen.localized) ?? ""))
        guard barView.runtime.value(of: "section")?.asInt != sections.selected else { return }
        barView.runtime.set("section", .int(sections.selected))
        barView.runtime.set("place", .int(sections.selected))
    }

    private func dress() {
        dressed = screen.themeIdentity
        host.page?.backdrop.background = host.backdorColor
        barView?.screen?.takeTheme(of: screen)
        search?.view.screen?.takeTheme(of: screen)
        for section in sections?.screens ?? [] { section.takeTheme(of: screen) }
    }

    private func followSearch(animated: Bool) {
        let shown = searches
        if search == nil, shown { search = DocumentSearch(self) }
        search?.show(shown, animated: animated)
        search?.place(in: room.bounds.width)
    }

    @discardableResult
    func endSearch() -> Bool {
        guard search?.isShown == true, let slot = screen.meta("search")?.asString else { return false }
        screen.runtime.set(slot, .bool(false))
        search?.clear()
        return true
    }

    override func stop() {
        super.stop()
        sections?.leave()
        for section in sections?.screens ?? [] { section.reportSteps() }
        search?.view.screen?.unfocus()
    }

    override func release(except next: Screen) {
        super.release(except: next)
        for section in sections?.screens ?? [] { section.release(except: next) }
        search?.view.screen?.release(except: next)
    }

    override func leave(animated: Bool) { room.userInteractionEnabled = false }

    func end() { host.shown = nil }
}
#endif

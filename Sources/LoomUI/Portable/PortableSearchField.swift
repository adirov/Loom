#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomLayoutPlans
import LoomNavigation

open class LoomSearchFieldBase {
    public static let defaultEditorOnly = true

    private final class Editor: LoomNativeControl {
        let view: LoomView
        var mountHost: LoomHost { view }
        init(_ view: LoomView) { self.view = view }
        func update(_ element: Element, theme: LoomTheme, animated: Bool) { view.theme = theme }
    }

    public var onScroll: ((LoomInputEvent) -> Void)?
    public var clearAccessibilityLabel: String?
    public var isEnabled = true
    public var window: LoomViewWindow? { presentation?.window }
    public var textInput: LoomFocusTarget? { editor.view.firstTextInputResponder() }
    let editorOnly = true
    let frame: CGRect
    var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }
    var text = ""

    private weak var presentation: LoomView?
    private lazy var editor = makeEditor()
    private(set) lazy var clearElement = LoomSpokenPart { [weak self] in
        var read = LoomHostAccessibility()
        guard let field = self?.field, let view = field.loomPresentation else { return read }
        (read.role, read.label, read.isEnabled) = ("button", field.clearAccessibilityLabel, field.isEnabled)
        read.screenFrame = field.loomClearFrame.flatMap { frame in view.window.map { CGRect(origin: $0.convertPoint(toScreen: view.convert(frame.origin, to: nil)), size: frame.size) } }
        read.press = { [weak field] in field?.requestCancel(); return field != nil }
        return read
    }
    private var focusObservation: NSObjectProtocol?
    private var field: LoomSearchField? { self as? LoomSearchField }
    var baseBareInsets: LoomSearchFieldLayout.BareInsets? { nil }
    var searchEditorControl: LoomNativeControl? { editor }
    var searchEditorView: LoomPlatformView? { editor.view }
    var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    init(frame: CGRect, editorOnly: Bool) { self.frame = frame }

    deinit { focusObservation.map(NotificationCenter.default.removeObserver) }

    func configureField() {}
    func configureSearchPresentation(_ presentation: LoomView) {
        self.presentation = presentation
        presentation.hostAccessibilityChildren = { [weak field] in field?.spokenChildren($0) ?? $0() }
    }
    func didUpdateLoomChrome() {}
    func didTransitionState(focused: Bool, animated: Bool) {}
    func resizeHost(to size: CGSize, animated: Bool) {}
    func loadingDidChange() { field?.publishLoomChrome(animated: false) }
    func layoutDidChange(animated: Bool) { field?.publishLoomChrome(animated: animated) }
    func focusSearchInput() { textInput.map { _ = window?.makeFirstResponder($0) } }
    open func requestCancel() {}

    func searchWindowDidChange(_ change: LoomWindowChange) {
        guard case let .attachment(window) = change else { return }
        focusObservation.map(NotificationCenter.default.removeObserver)
        focusObservation = nil
        guard let window else { return }
        focusObservation = NotificationCenter.default.observe(LoomViewWindow.didChangeFocusNotification, of: window) { [weak self, weak window] in
            guard let self else { return }
            self.field?.performResponderChange((window?.focusTarget as? LoomViewInput)?.view === editor.view)
        }
    }

    func applyLoomEditorStyle(_ style: LoomSearchField.Style) { syncEditorStyle(style) }
    func applyNativeStyle(_ style: LoomSearchField.Style, placeholderImage: LoomPixelImage?) {}

    func enterFocusState() {
        if field?.becoming != true { focusSearchInput() }
    }

    func leaveFocusState() {
        if field?.isResponder == true { window?.makeFirstResponder(nil) }
        text = ""
        applyEditorString("")
    }

    func applyEditorString(_ string: String) {
        editor.view.runtime.set("query", .string(string))
        editor.view.updateNow()
    }

    static func drawPlaceholder(_ line: LoomShapedLine, string: String, font: LoomFont, color: LoomColor, raster: LoomSearchPlaceholderRasterPlan, scale: CGFloat) -> LoomPixelImage? {
        let label = LoomCoreTextBackend.Label(string, font: font, color: color)
        let firstBaseline = label.layout(width: .greatestFiniteMagnitude)?.origins.first?.y ?? 0
        return LoomRaster.text(size: raster.size, scale: scale) {
            label.draw(at: CGPoint(x: raster.textOrigin.x, y: raster.textOrigin.y - firstBaseline))
        }
    }

    private func makeEditor() -> Editor {
        let context = LoomUIContext(theme: .light, localize: { [weak self] in self?.presentation?.context.localize($0) ?? $0 }, nativeControls: [.textField])
        let view = LoomView(document: LoomPlans.search, context: context, trust: .app, rendersInitially: false)
        view.backgroundToken = "clear"
        view.textFieldInset = 3
        view.alignsTextFieldsByWritingDirection = true
        view.onUpdate = { [weak self] _ in self?.textChanged() }
        view.onHostFieldCommand = { [weak self] in self?.takes($0) ?? false }
        if let style = field?.style { syncEditorStyle(style, in: view.runtime) }
        return Editor(view)
    }

    private func syncEditorStyle(_ style: LoomSearchField.Style, in runtime: LoomRustSession? = nil) {
        let input = runtime ?? editor.view.runtime
        input.set("placeholder", .string(style.placeholder))
        input.set("color", .string(LoomSearchField.searchHex(style.textColor)))
        input.set("size", .double(Double(style.font.pointSize)))
    }

    private func takes(_ command: LoomFieldCommand) -> Bool {
        guard let field else { return false }
        if field.onEditCommand?(command) == true { return true }
        guard command == .cancel else { return false }
        field.setString("")
        field.focus()
        return true
    }

    private func textChanged() {
        let raw = editor.view.runtime.value(of: "query")?.asString ?? ""
        if text.isEmpty, !raw.isEmpty, field?.validateReplacement(raw, in: NSRange(location: 0, length: 0), isEmpty: true) == false {
            applyEditorString("")
            return
        }
        let next = LoomSearchFieldText.query(LoomSingleLine.joined(raw) ?? raw)
        guard next != text, let field else { return }
        text = next
        field.onText?(next)
        field.reportSnapshot()
        field.publishLoomChrome(animated: false)
    }
}
#endif

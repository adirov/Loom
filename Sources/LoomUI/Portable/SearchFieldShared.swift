import Foundation
import LoomCore

public class LoomSearchField: LoomSearchFieldBase {
    public typealias State = LoomSearchFieldState
    public typealias Snapshot = LoomSearchFieldSnapshot

    public struct Style {
        public var background: LoomColor
        public var searchImage: LoomPixelImage
        public var clearImage: LoomPixelImage
        public var placeholder: String
        public var textColor: LoomColor
        public var placeholderColor: LoomColor
        public var font: LoomFont
        public var cornerRadius: CGFloat
        public var imageScale: CGFloat

        public init(background: LoomColor, searchImage: LoomPixelImage, clearImage: LoomPixelImage, placeholder: String, textColor: LoomColor, placeholderColor: LoomColor, font: LoomFont = .systemFont(ofSize: 13), cornerRadius: CGFloat = 15, imageScale: CGFloat = 2) {
            (self.background, self.searchImage, self.clearImage, self.placeholder) = (background, searchImage, clearImage, placeholder)
            (self.textColor, self.placeholderColor, self.font, self.cornerRadius, self.imageScale) = (textColor, placeholderColor, font, cornerRadius, imageScale)
        }
    }

    public private(set) var state: State = .none
    public private(set) var isResponder = false
    public private(set) var snapshot = Snapshot(state: .none, query: "", responder: false)
    public var onState: ((State, String?, Bool) -> Void)?
    public var onText: ((String) -> Void)?
    public var onResponder: ((Bool) -> Void)?
    public var onSnapshot: ((Snapshot) -> Void)?
    public var onEditCommand: ((LoomFieldCommand) -> Bool)?
    public var onCancel: (() -> Void)?
    public var onWindowDeparture: (() -> Void)?
    public var hasTokens = false
    public var isLoading = false { didSet { if isLoading != oldValue { loadingDidChange() } } }
    public var isLeftOriented = false { didSet { if isLeftOriented != oldValue { layoutDidChange(animated: false) } } }
    public var isClearHidden = false { didSet { if isClearHidden != oldValue { loadingDidChange() } } }
    public var tokensWidth: CGFloat = 0 { didSet { if tokensWidth != oldValue { layoutDidChange(animated: false) } } }
    public var style: Style { didSet { applyStyle() } }
    public var query: String { text }
    public var isEmpty: Bool { query.isEmpty && !hasTokens }

    weak var loomPresentation: LoomView?
    var loomImages: LoomSearchImages?
    var chrome = LoomSearchChromeState()
    var loomStateChanging = false
    var loomEditorPolicy: LoomRuntime?
    var placeholderSize = CGSize.zero
    var lock = false
    var becoming = false

    public init(frame: CGRect, style: Style, editorOnly: Bool = LoomSearchFieldBase.defaultEditorOnly) {
        self.style = style
        super.init(frame: frame, editorOnly: editorOnly)
        configureField()
    }

    public func installEditorPolicy(_ document: Document) {
        guard editorOnly else { return }
        loomEditorPolicy = LoomRuntime(document: document, trust: .app, openSession: { LoomRustSession($0) })
    }

    public func makeLoomPresentation(document: Document) -> LoomView {
        precondition(editorOnly)
        if let loomPresentation { return loomPresentation }
        let assets = LoomSearchImages()
        let presentation = LoomView(document: document, context: LoomUIContext(theme: .light, localize: localizedString),
                                    initialState: ["width": .double(Double(frame.width)), "height": .double(Double(frame.height))],
                                    frame: frame, images: assets, trust: .app, rendersInitially: false)
        loomPresentation = presentation
        loomImages = assets
        presentation.backgroundToken = "clear"
        presentation.acceptsFocus = false
        presentation.onHostPrimaryPointer = { [weak presentation] event, point in
            guard let presentation else { return false }
            if event.eventKind == .primaryDown { _ = presentation.handle("searchPointerDown", [.double(point.x), .double(point.y)]) }
            else if event.eventKind == .primaryUp { _ = presentation.handle("searchPointerUp", [.double(point.x), .double(point.y)]) }
            return true
        }
        presentation.onHostScrollWheel = { [weak self] event in
            guard let onScroll = self?.onScroll else { return false }
            onScroll(event)
            return true
        }
        configureSearchPresentation(presentation)
        presentation.media = { [weak self] element, _ in element.style.image == "search.editor" ? self?.searchEditorControl : nil }
        presentation.onWindowWillChange = { [weak self] in self?.handleWindowDeparture(to: $0) }
        presentation.onWindowChange = { [weak self] change in
            guard let self else { return }
            searchWindowDidChange(change)
            applyStyle()
        }
        presentation.hostHitTest = { [weak self, weak presentation] point, fallback in
            let hit = fallback()
            guard let self, let presentation, let hit, !model.showsText, let editorView = searchEditorView,
                  hit === editorView || hit.isDescendant(of: editorView) else { return hit }
            return presentation.bounds.contains(presentation.convert(point, from: presentation.superview)) ? presentation : nil
        }
        presentation.onEmit = { [weak self] event, _ in
            if event == "searchClear" { self?.requestCancel() } else if event == "searchFocus" { self?.answerEditor(.pointer) }
        }
        applyStyle()
        presentation.updateNow()
        return presentation
    }

    public func change(state: State, animated: Bool) {
        guard state != self.state, !lock, isEnabled || state == .none else { return }
        self.state = state
        loomStateChanging = true
        lock = true
        if state == .focus {
            enterFocusState()
            lock = false
            if !isEnabled, isEmpty {
                loomStateChanging = false
                change(state: .none, animated: false)
                return
            }
            didTransitionState(focused: true, animated: animated)
        } else {
            leaveFocusState()
            lock = false
            didTransitionState(focused: false, animated: animated)
        }
        let text = LoomSearchFieldText.query(query)
        loadingDidChange()
        onState?(state, state == .none ? nil : text, animated)
        reportSnapshot()
        loomStateChanging = false
        layoutDidChange(animated: animated)
    }

    public func setString(_ string: String) {
        let single = LoomSearchFieldText.singleLine(string)
        applyEditorString(LoomSingleLine.joined(single) ?? single)
    }

    public func setSize(_ size: CGSize, animated: Bool) {
        if editorOnly {
            guard let loomPresentation, loomPresentation.frame.size != size else { return }
            _ = loomPresentation.handle("searchResize", [.bool(animated)])
            loomPresentation.setFrameSize(size)
            return
        }
        resizeHost(to: size, animated: animated)
    }

    public func focus(animated: Bool = true) { if isEnabled { state == .focus ? cancelSearch() : change(state: .focus, animated: animated) } }
    public func cancel(_ animated: Bool) { change(state: .none, animated: animated) }
    public func cancelSearch() { answerEditor(.cancel) }
    public override func requestCancel() { if let onCancel { onCancel() } else { cancelSearch() } }

    var model: LoomSearchFieldModel {
        LoomSearchFieldModel(state: state, hasText: !query.isEmpty, hasTokens: hasTokens, isLoading: isLoading, isClearHidden: isClearHidden, isBare: baseBareInsets != nil)
    }

    var layout: LoomSearchFieldLayout { searchLayout(in: bounds.size) }

    func searchLayout(in size: CGSize) -> LoomSearchFieldLayout {
        LoomSearchFieldLayout(size: size, placeholderSize: placeholderSize,
                              searchImageSize: LoomSearchFieldGeometry.imageSize(width: style.searchImage.width, height: style.searchImage.height, scale: style.imageScale),
                              clearSize: LoomSearchFieldGeometry.imageSize(width: style.clearImage.width, height: style.clearImage.height, scale: style.imageScale),
                              tokensWidth: tokensWidth, alignsLeft: isLeftOriented || model.showsText, bareInsets: baseBareInsets)
    }

    var loomClearFrame: CGRect? {
        guard model.showsText, let frame = loomPresentation?.pageRect(id: "search-clear", skipHidden: true), !frame.isEmpty else { return nil }
        return frame
    }

    func spokenChildren(_ defaults: () -> [Any]?) -> [Any] { (defaults() ?? []) + (clearAccessibilityLabel == nil || loomClearFrame == nil ? [] : [clearElement]) }

    func answerEditor(_ event: LoomSearchEditorEvent) {
        switch event.answer(model, responder: isResponder, policy: loomEditorPolicy) {
        case let .change(state, animated): change(state: state, animated: animated)
        case .refocus: focusSearchInput()
        case .clear: setString("")
        case nil: break
        }
    }

    func handleWindowDeparture(to next: LoomHostWindow?) {
        if let window, window !== next { onWindowDeparture?() }
        if next == nil { answerEditor(.windowDetached) }
    }

    func performResponderChange(_ focused: Bool) {
        guard isResponder != focused else { return }
        isResponder = focused
        onResponder?(focused)
        if focused {
            becoming = true
            answerEditor(.became)
            becoming = false
        } else if !lock {
            answerEditor(.resigned)
        }
        reportSnapshot()
    }

    func reportSnapshot() {
        let next = Snapshot.reported(state: state, text: query, responder: isResponder)
        guard next != snapshot else { return }
        snapshot = next
        onSnapshot?(next)
    }

    func publishLoomChrome(animated: Bool) {
        guard let loomPresentation, !loomStateChanging else { return }
        let layout = searchLayout(in: loomPresentation.bounds.size)
        guard let value = chrome.update(model: model, layout: layout, isLeftOriented: isLeftOriented,
                                        placeholder: loomImages?.placeholder ?? "", icon: loomImages?.search ?? "", clear: loomImages?.clear ?? "",
                                        background: Self.searchHex(style.background), radius: style.cornerRadius,
                                        spinnerColor: Self.searchHex(style.textColor)) else { return }
        didUpdateLoomChrome()
        _ = loomPresentation.handle("searchChrome", [value, .bool(animated)])
    }

    func applyStyle() {
        guard !(editorOnly && loomPresentation == nil) else { return }
        let image = Self.placeholderImage(style.placeholder, font: style.font, color: style.placeholderColor, scale: scale)
        placeholderSize = image.size
        if let loomImages {
            loomImages.update(search: style.searchImage, clear: style.clearImage, placeholder: image.image)
            applyLoomEditorStyle(style)
            publishLoomChrome(animated: false)
            return
        }
        applyNativeStyle(style, placeholderImage: image.image)
    }

    func validateReplacement(_ string: String?, in range: NSRange, isEmpty: Bool) -> Bool {
        let replacement = LoomSearchFieldReplacement(string, range: range, fieldIsEmpty: isEmpty)
        guard let policy = loomEditorPolicy else { return replacement.isAccepted }
        guard policy.handle("searchValidateReplacement", [.bool(replacement.insertsAtStart), .bool(replacement.isBlank), .bool(replacement.isNewline), .bool(replacement.fieldIsEmpty)]),
              case let .bool(allowed)? = policy.value(of: "allowsReplacement") else { return false }
        return allowed
    }

    static func placeholderImage(_ string: String, font: LoomFont, color: LoomColor, scale: CGFloat) -> (image: LoomPixelImage?, size: CGSize) {
        let line = LoomCoreTextBackend.line(string, font: font, ink: color)
        let lineHeight = LoomTextBaseline.lineHeight(font)
        let spacing = LoomTextBaseline.spacing(lineHeight: lineHeight)
        let lift = LoomTextBaseline.lift(font, lineHeight: lineHeight, spacing: spacing)
        let raster = LoomSearchPlaceholderRasterPlan(lineWidth: LoomTypesetter.lineWidth(line), lineHeight: lineHeight, baselineLift: lift)
        return (drawPlaceholder(line, string: string, font: font, color: color, raster: raster, scale: scale), raster.size)
    }

    static func searchHex(_ color: LoomColor) -> String {
        guard let parts = LoomTheme.srgbComponents(color), parts.count == 4 else { return "#00000000" }
        return "#" + parts.map { part in
            let digits = String(Int((min(1, max(0, part)) * 255).rounded()), radix: 16)
            return digits.count == 1 ? "0" + digits : digits
        }.joined()
    }
}

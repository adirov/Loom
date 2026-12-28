import Foundation
import LoomCore

extension LoomView {
    public var focusesKeyField: Bool { focusedKeyField != nil }

    var focusedKeyField: LoomKeyFieldLayer? {
        guard let field = (window?.firstResponder as? LoomKeyFieldResponder)?.field, field.view === self else { return nil }
        return field
    }

    func timePicker(at p: CGPoint) -> TimePickerLayer? {
        guard renderer.timePickersCount > 0, let e = uncoveredControl(.timePicker, at: p) else { return nil }
        return e.renderObject as? TimePickerLayer
    }

    func keyFieldResponder(_ e: Element) -> LoomKeyFieldResponder? {
        guard e.kind == .timePicker || e.kind == .codeField || e.kind == .keyEntry, let layer = (rustPage?.hostedInput(for: e) ?? e).renderObject as? LoomKeyFieldLayer else { return nil }
        layer.view = self
        return (layer as? TimePickerLayer)?.responder ?? (layer as? CodeFieldLayer)?.responder ?? (layer as? KeyEntryLayer)?.responder
    }

    func keyEntryCursorName(at p: CGPoint) -> String? {
        keyEntry(at: p) != nil ? "iBeam" : nil
    }

    func resignKeyFieldFocus() {
        guard focusesKeyField else { return }
        window?.makeFirstResponder(nil)
    }

    func timePickerMouseDown(_ p: CGPoint) -> Bool {
        guard let layer = timePicker(at: p) else { return false }
        layer.view = self
        if layer.isEnabled, let index = layer.field(at: layer.convert(p, from: content)) { layer.focus(index) }
        return true
    }

    func keyFieldEdited(_ field: LoomLayer, _ e: Element, _ value: Value) {
        if !editedKeyFields.contains(where: { $0 === field }) { editedKeyFields.append(field) }
        nativeChanged(e, value)
    }

    func resyncEditedKeyFields() {
        let edited = editedKeyFields
        editedKeyFields.removeAll()
        for field in edited {
            if let e = field.owner { field.configure(e, theme: renderer.theme) }
        }
    }

    func screenRect(_ rect: CGRect, in layer: CALayer) -> CGRect {
        guard let window else { return .zero }
        return window.convertToScreen(convert(content.convert(rect, from: layer), to: nil))
    }
}

protocol LoomKeyFieldLayer: LoomLayer, LoomKeyFieldTarget {
    var view: LoomView? { get set }
}

protocol LoomInkedField: LoomLayer {
    var inkPlace: CALayer? { get set }
    var inkLayers: [CALayer] { get }
}

extension LoomInkedField {
    var ink: CALayer { inkPlace ?? self }

    func gatherInk() {
        guard let last = inkLayers.last, ink.sublayers?.last !== last else { return }
        for layer in inkLayers { ink.addSublayer(layer) }
    }
}

extension LoomKeyFieldResponder {
    var field: LoomKeyFieldLayer? {
        get { target as? LoomKeyFieldLayer }
        set { target = newValue }
    }
}

extension LoomKeyFieldLayer {
    var fieldHost: LoomHost? { view }
    var isPassivePreview: Bool { view?.isPassivePreview == true }
    var screenFrame: CGRect { view?.screenRect(bounds, in: self) ?? .zero }

    var isBusy: Bool {
        guard let view, let owner else { return false }
        return view.isBusy(owner)
    }
}

extension KeyEntryLayer: LoomKeyFieldLayer, LoomKeyEntryTarget {
    var selectedText: String { state.entry.selected }
    var selectedRange: NSRange { state.selectedRange }
    var fullRange: NSRange { state.fullRange }
    var spokenLabel: String? { state.accessibilityLabel }
    var spokenValue: String? { state.accessibilityValueDescription }
    var isUnlocked: Bool { !state.locked }

    func keyDown(_ event: LoomInputEvent) -> Bool {
        switch state.key(event.keyCode, shift: event.eventModifiers.contains(.shift), busy: isBusy) {
        case let .moveFocus(forward): moveFocus(forward: forward)
        case let .send(record): send(record)
        case .interpret: responder.interpret(event)
        case .ignored: break
        }
        return true
    }

    func string(in range: NSRange) -> String { state.string(in: range) }
    func insert(_ text: String) { send(state.insert(text, busy: isBusy)) }
    func perform(command: String) -> Bool { perform(state.action(for: command, busy: isBusy)) }
    func selectAll() { send(state.selectAll(busy: isBusy)) }
    func cut() -> (() -> Void)? { state.cut(busy: isBusy).map { record in { self.send(record) } } }
    func paste(_ text: () -> String?) { send(state.paste(busy: isBusy, text)) }
    func validates(_ command: String?, pasteboardHasText: () -> Bool) -> Bool { state.validates(command, busy: isBusy, pasteboardHasText: pasteboardHasText) }
    func replaceText(with text: String) { send(state.set(text, busy: isBusy)) }
    func select(_ range: NSRange) { send(state.select(range, busy: isBusy)) }

    func takeFocus() {
        guard !isFocused, responder.acceptsFirstResponder else { return }
        view?.window?.makeFirstResponder(responder)
    }

    func confirm() -> Bool {
        guard state.accepts(busy: isBusy) else { return false }
        submit()
        return true
    }
}

extension LoomKeyEntryAccessibility {
    var entry: KeyEntryLayer? { target as? KeyEntryLayer }
}

extension LoomTimePickerAccessibility {
    var picker: TimePickerLayer? { target as? TimePickerLayer }
}

extension LoomCodeFieldAccessibility {
    var field: CodeFieldLayer? { target as? CodeFieldLayer }
}

final class TimePickerLayer: LoomLayer, LoomKeyFieldLayer, LoomInkedField, LoomFieldGroupTarget, LoomFieldPartTarget {
    typealias Style = LoomTimePickerPalette<CGColor>

    static let font = LoomFont.systemFont(ofSize: 13)

    weak var view: LoomView?
    weak var inkPlace: CALayer? { didSet { gatherInk() } }
    var inkLayers: [CALayer] { separators + fieldLayers }
    private var input: LoomKeyFieldResponder?
    var responder: LoomKeyFieldResponder {
        if let input { return input }
        let responder = LoomKeyFieldResponder()
        responder.field = self
        input = responder
        return responder
    }
    private(set) var palette = Style { LoomTheme.light.color($0, default: $1) }
    var speech: LoomTimePickerSpeech {
        LoomTimePickerSpeech(time, label: label) { [environment = view?.runtime.environment] in environment?.localized($0) }
    }
    private(set) var label = ""
    private(set) var isEnabled = true
    private var state = LoomTimePickerState()
    private var layout: LoomTimePickerLayout?
    private(set) var fieldLayers: [LoomTimeTextLayer] = []
    private(set) var separators = [LoomTimeTextLayer(), LoomTimeTextLayer()]
    private var fieldElements: [LoomTimeFieldElement] = []
    private var group: LoomTimePickerAccessibility?
    var accessibilityGroup: LoomTimePickerAccessibility {
        if let group { return group }
        let group = LoomTimePickerAccessibility(self)
        self.group = group
        return group
    }

    var time: LoomTimeValue { state.time }
    var focusedField: Int? { state.focusedField }

    override func commonInit() {
        super.commonInit()
        for s in separators { addSublayer(s) }
    }

    override var contentsScale: CGFloat {
        didSet { if contentsScale != oldValue { setNeedsLayout() } }
    }

    func reset() {
        if isFocused { view?.window?.makeFirstResponder(nil) }
        state.end()
        input?.field = nil
        input = nil
        group?.target = nil
        group = nil
        for field in fieldElements { field.target = nil }
        fieldElements.removeAll()
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let palette = Style { theme.color($0, default: $1) }
        let paletteChanged = palette != self.palette
        self.palette = palette
        label = e.style.accessibilityLabel
        let enabled = !e.style.disabled
        if enabled != isEnabled {
            isEnabled = enabled
            if !enabled, isFocused { view?.window?.makeFirstResponder(nil) }
        }
        if state.show(LoomTimeValue(e.style.markers)) || fieldLayers.isEmpty {
            showTime()
        } else if paletteChanged {
            redraw()
        }
    }

    private func showTime() {
        if fieldLayers.count != time.fields.count { rebuildFields() }
        redraw()
    }

    private func rebuildFields() {
        let count = time.fields.count
        while fieldLayers.count > count { fieldLayers.removeLast().removeFromSuperlayer() }
        while fieldLayers.count < count {
            let l = LoomTimeTextLayer()
            l.radius = 4
            l.inset = CGSize(width: 6, height: 4)
            l.centered = true
            ink.addSublayer(l)
            fieldLayers.append(l)
        }
        while fieldElements.count > count { fieldElements.removeLast().target = nil }
        separators[1].isHidden = count < 3
    }

    var fieldAccessibilityElements: [LoomTimeFieldElement] {
        while fieldElements.count < fieldLayers.count {
            fieldElements.append(LoomTimeFieldElement(self, index: fieldElements.count))
        }
        return fieldElements
    }

    var isFocused: Bool { input != nil && view?.window?.firstResponder === input }

    private func redraw() {
        let scale = max(1, contentsScale)
        let focused = isFocused || becoming ? focusedField : nil
        LoomLayerTransaction.still {
            for (i, (l, digits)) in zip(fieldLayers, time.digits).enumerated() {
                l.configure(string: digits, color: focused == i ? palette.selected : palette.text, fill: focused == i ? palette.accent : nil, scale: scale)
            }
            for s in separators {
                s.configure(string: ":", color: palette.separator, fill: nil, scale: scale)
            }
            layoutFields()
            for layer in fieldLayers + separators { layer.displayIfNeeded() }
        }
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        gatherInk()
        if fieldLayers.first?.contentsScale != max(1, contentsScale) {
            redraw()
            return
        }
        LoomLayerTransaction.still { layoutFields() }
    }

    private func layoutFields() {
        layout = LoomTimePickerLayout(size: bounds.size, fields: fieldLayers.map { $0.measure() }, separator: separators[0].measure())
        guard let layout else { return }
        for (l, frame) in zip(fieldLayers + separators, layout.fields + layout.separators) { l.frame = frame }
    }

    func field(at point: CGPoint) -> Int? { layout?.field(at: point) }

    func focus(_ index: Int) {
        guard responder.acceptsFirstResponder, fieldLayers.indices.contains(index) else { return }
        if isFocused {
            guard state.select(index) else { return }
            redraw()
            fieldAccessibilityElements[index].announceFocus()
        } else {
            state.aim(at: index)
            if view?.window?.makeFirstResponder(responder) != true { state.aim(at: nil) }
        }
    }

    private var becoming = false

    func becameFocused() -> Bool {
        guard state.beginFocus(enabled: isEnabled) else { return false }
        becoming = true
        redraw()
        becoming = false
        return true
    }

    func resignedFocus() {
        state.end()
        redraw()
    }

    var acceptsFocus: Bool { isEnabled }

    func keyDown(_ event: LoomInputEvent) -> Bool {
        switch LoomTimePickerState.key(event.keyCode, shift: event.eventModifiers.contains(.shift), busy: isBusy, enabled: isEnabled) {
        case let .digit(digit): type(digit)
        case let .move(right): focus(state.neighbor(right: right))
        case .leave:
            view?.focus(nil)
            view?.window?.makeFirstResponder(view?.acceptsFocus == true ? view : nil)
        case .ignored: break
        }
        return true
    }

    func type(_ digit: Int) {
        guard let entry = state.type(digit, busy: isBusy, enabled: isEnabled) else { return }
        if entry.advances { focus(state.neighbor(right: true)) }
        apply(entry.time)
    }

    func apply(_ value: LoomTimeValue) {
        state.apply(value)
        showTime()
        if let view, let e = owner { view.keyFieldEdited(self, e, value.value) }
    }

    func adjust(_ index: Int, up: Bool) -> Bool {
        guard let value = state.adjust(index, up: up, busy: isBusy, enabled: isEnabled) else { return false }
        apply(value)
        return true
    }

    var spokenLabel: String? { speech.label }
    var spokenValue: String { speech.value }
    var spokenFields: [AnyObject] { fieldAccessibilityElements }
    var spokenGroup: AnyObject { accessibilityGroup }

    func spokenLabel(at index: Int) -> String? { speech.field(index)?.label }
    func spokenValue(at index: Int) -> String? { speech.field(index)?.value }
    func isFocused(at index: Int) -> Bool { isFocused && focusedField == index }

    func screenFrame(at index: Int) -> CGRect {
        guard index < fieldLayers.count, let view else { return .zero }
        return view.screenRect(fieldLayers[index].frame, in: self)
    }
}

final class LoomTimeTextLayer: LoomActionlessCALayer {
    private(set) var string = ""
    private(set) var color: CGColor = .black
    private(set) var fill: CGColor?
    var radius: CGFloat = 0
    var inset: CGSize = .zero
    var centered = false
    var font: LoomFont = TimePickerLayer.font

    override init() {
        super.init()
        needsDisplayOnBoundsChange = true
    }

    override init(layer: Any) {
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func configure(string: String, color: CGColor, fill: CGColor?, scale: CGFloat) {
        guard string != self.string || color != self.color || fill != self.fill || scale != contentsScale else { return }
        self.string = string
        self.color = color
        self.fill = fill
        contentsScale = scale
        setNeedsDisplay()
    }

    private struct Metrics {
        let line: LoomDrawnLine
        let width: CGFloat
        let size: CGSize
        let baseline: CGFloat
    }

    private var cached: (String, Metrics)?

    private func metrics() -> Metrics {
        if let (s, m) = cached, s == string { return m }
        let font = self.font
        let line = LoomCoreTextBackend.line(string, font: font, fromContext: true)
        let width = LoomTypesetter.lineWidth(line)
        let lineHeight = floor(font.ascender - font.descender)
        let spacing = floor(lineHeight * 0.12)
        let m = Metrics(line: LoomDrawnLine(line), width: width, size: CGSize(width: ceil(width), height: ceil(lineHeight + spacing)), baseline: floor(lineHeight - spacing * 2) + LoomTextBaseline.lift(font, lineHeight: lineHeight, spacing: spacing))
        cached = (string, m)
        return m
    }

    func measure() -> CGSize {
        let s = metrics().size
        return CGSize(width: s.width + inset.width, height: s.height + inset.height)
    }

    override func draw(in ctx: CGContext) {
        let m = metrics()
        if !contentsAreFlipped() {
            ctx.translateBy(x: 0, y: bounds.height)
            ctx.scaleBy(x: 1, y: -1)
        }
        if let fill {
            ctx.saveGState()
            ctx.addPath(CGPath(roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil))
            ctx.clip()
            ctx.setFillColor(fill)
            ctx.fill(bounds)
            ctx.restoreGState()
        }
        let x = ((bounds.width - m.size.width) / 2).rounded()
        let y = ((bounds.height - m.size.height) / 2).rounded()
        let pen = centered ? (m.size.width - m.width) / 2 : 0
        ctx.configureGlyphs(smooth: contentsScale == 1)
        ctx.setFillColor(color)
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: x + pen, y: y + m.baseline)
        m.line.draw(in: ctx)
    }
}

final class LoomCodeCell {
    private static let font: LoomFont = {
        if #available(macOS 10.15, *) { return .monospacedSystemFont(ofSize: 24, weight: .medium) }
        return LoomFont.named("Menlo-Regular", size: 24) ?? .systemFont(ofSize: 24)
    }()

    let layer = CALayer()
    private var text: LoomTimeTextLayer?

    init() {
        layer.anchorPoint = .zero
        layer.cornerRadius = 10
        if #available(macOS 10.15, *) { layer.cornerCurve = .continuous }
        layer.masksToBounds = true
        layer.borderWidth = 1
        layer.delegate = LoomActionlessDelegate.shared
    }

    func place(in frame: CGRect, scale: CGFloat) {
        layer.bounds = CGRect(origin: .zero, size: frame.size)
        layer.position = frame.origin
        if let text { place(text, in: LoomCodeDigitMotion(size: text.measure(), scale: scale).frame) }
    }

    private func place(_ text: LoomTimeTextLayer, in frame: CGRect) {
        text.bounds = CGRect(origin: .zero, size: frame.size)
        text.position = frame.origin
    }

    func paint(_ digit: Int?, fill: CGColor, border: CGColor, color: CGColor, scale: CGFloat) {
        layer.backgroundColor = fill
        layer.borderColor = border
        if let text, let digit { text.configure(string: "\(digit)", color: color, fill: nil, scale: scale) }
    }

    func show(_ digit: Int?, color: CGColor, scale: CGFloat, animated: Bool) {
        if let old = text {
            text = nil
            if animated { leave(old, scale: scale) } else { old.removeFromSuperlayer() }
        }
        guard let digit else { return }
        let next = LoomTimeTextLayer()
        next.font = Self.font
        next.anchorPoint = .zero
        next.configure(string: "\(digit)", color: color, fill: nil, scale: scale)
        let motion = LoomCodeDigitMotion(size: next.measure(), scale: scale)
        place(next, in: motion.frame)
        layer.addSublayer(next)
        text = next
        if animated { appear(next, motion) }
    }

    private func appear(_ text: LoomTimeTextLayer, _ motion: LoomCodeDigitMotion) {
        let ease = LoomCodeDigitMotion.ease
        text.add(ease.animation(keyPath: "opacity", from: 0, to: 1), forKey: "opacity")
        text.add(ease.animation(keyPath: "position", from: NSValue(point: motion.start), to: NSValue(point: motion.frame.origin)), forKey: "position")
        let spring = LoomCodeDigitMotion.spring.animation(keyPath: "transform", from: NSValue(caTransform3D: CATransform3D(motion.small)), to: NSValue(caTransform3D: CATransform3D(motion.full)))
        spring.speed = LoomCodeDigitMotion.springSpeed(settling: spring.duration)
        text.add(spring, forKey: "transform")
    }

    private func leave(_ text: LoomTimeTextLayer, scale: CGFloat) {
        let ease = LoomCodeDigitMotion.ease, motion = LoomCodeDigitMotion(size: text.bounds.size, scale: scale)
        let fade = ease.animation(keyPath: "opacity", from: text.presentation()?.opacity ?? text.opacity, to: 0)
        fade.delegate = LoomAnimationCompletion { [weak text] _ in text?.removeFromSuperlayer() }
        let shrink = ease.animation(keyPath: "transform", from: NSValue(caTransform3D: CATransform3D(motion.full)), to: NSValue(caTransform3D: CATransform3D(motion.gone)))
        for (key, animation) in [("opacity", fade), ("transform", shrink)] {
            animation.isRemovedOnCompletion = false
            animation.fillMode = .forwards
            text.add(animation, forKey: key)
        }
    }
}

extension CodeFieldLayer: LoomKeyFieldLayer, LoomPastingFieldTarget, LoomFieldGroupTarget, LoomFieldPartTarget {
    var cellLayers: [CALayer] { cells.map(\.layer) }

    func keyDown(_ event: LoomInputEvent) -> Bool {
        switch LoomCodeFieldKey(event, locked: locked, busy: isBusy) {
        case let .digit(digit): type(digit)
        case .delete: delete()
        case let .move(right): move(right: right, wrap: true)
        case .submit: invoke()
        case let .leave(forward): view?.moveFocus(from: self, forward: forward)
        case .refuse:
            if let i = focusedCell, i < cells.count { shake(i) }
            LoomView.beep()
        case .ignore: break
        case .pass: return false
        }
        return true
    }

    func paste(_ texts: () -> [String]?) {
        guard !locked, !isBusy, let texts = texts(), let digits = LoomCodeEntry.pasted(texts) else { return }
        insert(digits)
    }

    var isEnabled: Bool { !locked }
    var spokenLabel: String? { label.isEmpty ? nil : label }
    var spokenValue: String { code }
    var spokenFields: [AnyObject] { accessibilityCells }
    var spokenGroup: AnyObject { accessibilityGroup }

    func spokenLabel(at index: Int) -> String? { cellName(index) }
    func spokenValue(at index: Int) -> String? { cellValue(index) }
    func screenFrame(at index: Int) -> CGRect { screenFrame(index) }
    func isFocused(at index: Int) -> Bool { isCellFocused(index) }
    func adjust(_ index: Int, up: Bool) -> Bool { false }
}

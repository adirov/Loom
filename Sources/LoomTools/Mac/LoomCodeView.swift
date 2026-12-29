import AppKit
import LoomCore
import LoomCompiler
@_spi(LoomTools) import LoomUI

struct EditorPalette {
    let text, keyword, view, string, number, comment, enumCase, binding, symbol: NSColor

    static func current(dark: Bool) -> EditorPalette {
        func c(_ kind: LoomCodeToken.Kind) -> NSColor { LoomCodeEditorView.color(kind, dark: dark) }
        return EditorPalette(text: EditorDesign.color(CodeColors.text(dark: dark)), keyword: c(.keyword), view: c(.view), string: c(.string), number: c(.number),
                             comment: c(.comment), enumCase: c(.enumCase), binding: c(.binding), symbol: c(.symbol))
    }

    func color(_ kind: LoomToken.Kind) -> NSColor {
        switch kind {
        case .keyword: return keyword
        case .view: return view
        case .string, .interpolation: return string
        case .number: return number
        case .comment: return comment
        case .enumCase: return enumCase
        case .binding: return binding
        case .symbol: return symbol
        case .identifier: return text
        }
    }
}

final class CodeMinimapView: NSView {
    static let defaultWidth = EditorMinimap.defaultWidth

    weak var textView: LoomCodeTextView?
    weak var scrollView: NSScrollView?
    var diagnostics: [CodeDiagnosticMark] = [] { didSet { needsDisplay = true } }
    private var renderedImage: CGImage?
    private var renderedLines = 0
    private var renderedDark: Bool?
    private var pendingRender: DispatchWorkItem?
    private var dragging = false

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        setAccessibilityRole(.scrollBar)
        setAccessibilityLabel("Code minimap")
        setAccessibilityIdentifier("editor.minimap")
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        pendingRender?.cancel()
    }

    private var isDark: Bool { effectiveAppearance.loomIsDark }

    func scheduleRender(immediate: Bool = false) {
        pendingRender?.cancel()
        guard !isHidden else { return }
        if immediate {
            rebuildBitmap()
            return
        }
        let work = DispatchWorkItem { [weak self] in self?.rebuildBitmap() }
        pendingRender = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.14, execute: work)
    }

    func syncViewport() {
        guard !isHidden else { return }
        needsDisplay = true
    }

    @available(macOS 10.14, *)
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        if renderedDark != isDark { scheduleRender(immediate: true) }
    }

    override func setFrameSize(_ newSize: NSSize) {
        let changed = abs(newSize.width - frame.width) > 1
        super.setFrameSize(newSize)
        if changed && !isHidden { scheduleRender() }
    }

    private func rebuildBitmap() {
        pendingRender = nil
        guard !isHidden, let tv = textView else { return }
        let dark = isDark
        renderedDark = dark
        let raster = EditorMinimap.Raster(text: tv.string, boundsWidth: bounds.width)
        renderedLines = raster.lineCount
        guard let ctx = CGContext(data: nil, width: raster.pixelWidth, height: raster.pixelHeight,
                                  bitsPerComponent: 8, bytesPerRow: raster.pixelWidth * 4,
                                  space: EditorDesign.sRGBColorSpace,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
        ctx.scaleBy(x: raster.scaleX, y: raster.scaleY)
        ctx.translateBy(x: 0, y: CGFloat(raster.logicalHeight))
        ctx.scaleBy(x: 1, y: -1)
        let palette = EditorPalette.current(dark: dark)
        let normalColor = palette.text.withAlphaComponent(0.32).cgColor
        let keywordColor = palette.keyword.withAlphaComponent(0.55).cgColor
        let viewColor = palette.view.withAlphaComponent(0.58).cgColor
        let stringColor = palette.string.withAlphaComponent(0.52).cgColor
        let commentColor = palette.comment.withAlphaComponent(0.35).cgColor

        raster.forEachRow { rect, role in
            let color: CGColor
            switch role {
            case .normal: color = normalColor
            case .keyword: color = keywordColor
            case .view: color = viewColor
            case .string: color = stringColor
            case .comment: color = commentColor
            }
            ctx.setFillColor(color)
            ctx.fill(rect)
        }
        renderedImage = ctx.makeImage()
        needsDisplay = true
    }

    private var minimapLayout: EditorMinimap.Layout {
        EditorMinimap.Layout(renderedLines: renderedLines, bounds: bounds.size)
    }

    override func draw(_ dirtyRect: NSRect) {
        let dark = isDark
        EditorDesignPalette.editorBackground(dark: dark).color.setFill()
        dirtyRect.fill()

        EditorDesignPalette.separator(dark: dark).color.setFill()
        NSRect(x: 0, y: 0, width: 1, height: bounds.height).fill()

        let layout = minimapLayout
        if let image = renderedImage, let ctx = NSGraphicsContext.current?.cgContext {
            ctx.saveGState()
            ctx.interpolationQuality = .low
            let target = CGRect(x: 0, y: 0, width: bounds.width, height: layout.contentHeight)
            ctx.translateBy(x: 0, y: target.maxY)
            ctx.scaleBy(x: 1, y: -1)
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: target.width, height: target.height))
            ctx.restoreGState()
        }

        for mark in diagnostics {
            guard let rect = layout.diagnosticRect(line: mark.line) else { continue }
            (mark.isError ? EditorDesignPalette.error(dark: dark).color : EditorDesignPalette.warning(dark: dark).color).withAlphaComponent(0.85).setFill()
            rect.fill()
        }

        guard let scroll = scrollView, let doc = scroll.documentView else { return }
        let sliderRect = layout.sliderRect(documentHeight: doc.bounds.height, visible: scroll.documentVisibleRect)
        EditorDesignPalette.accent(dark: dark).color.withAlphaComponent(dark ? 0.18 : 0.12).setFill()
        NSBezierPath(roundedRect: sliderRect, xRadius: 3, yRadius: 3).fill()
        EditorDesignPalette.accent(dark: dark).color.withAlphaComponent(dark ? 0.36 : 0.28).setStroke()
        let border = NSBezierPath(roundedRect: sliderRect.insetBy(dx: 0.5, dy: 0.5), xRadius: 3, yRadius: 3)
        border.lineWidth = 1
        border.stroke()
    }

    private func scrollTo(point: NSPoint) {
        guard let scroll = scrollView, let doc = scroll.documentView else { return }
        let targetY = minimapLayout.scrollOffset(pointY: point.y, documentHeight: doc.bounds.height,
                                                 visibleHeight: scroll.documentVisibleRect.height)
        doc.scroll(NSPoint(x: 0, y: targetY))
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        dragging = true
        scrollTo(point: convert(event.locationInWindow, from: nil))
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging else { return }
        scrollTo(point: convert(event.locationInWindow, from: nil))
    }

    override func mouseUp(with event: NSEvent) {
        dragging = false
    }
}

final class LoomCodeTextView: NSTextView {
    var usesLoomCompletions = true
    var completionProvider: ((String, Int) -> (NSRange, [LoomCompletionItem]))?
    var completionData: (() -> LoomCompletionData?)?
    var signatureProvider: ((String, Int) -> LoomSignatureHelp?)?
    var docProvider: ((String, Int) -> (NSRange, LoomDocEntry)?)?
    var themeProvider: (() -> LoomTheme)?
    var imageResolver: ((String) -> NSImage?)?
    var onSave: (() -> Void)?
    var onFormat: (() -> Void)?
    var onToggleLibrary: (() -> Void)?
    var onJumpToRange: ((NSRange) -> Void)?
    var onJumpToDoc: ((LoomDocEntry) -> Void)?
    var onKeyCommand: ((NSEvent) -> Bool)?
    weak var fallbackUndo: UndoManager?
    let popup = CompletionPopup()
    let docPopover = DocPopover()
    let signaturePopover = SignatureHelpPopover()
    var lineIndex = LineOffsetIndex()
    var editingLanguage: LoomCodeEditorView.Language = .loom
    var diagnosticMarks: [CodeDiagnosticMark] = [] {
        didSet {
            if diagnosticMarks != oldValue { needsDisplay = true }
        }
    }
    private var suppressCompletion = false
    private var hoverTracking: NSTrackingArea?
    private var pendingHover: DispatchWorkItem?
    private var hoveredRange: NSRange?
    private var linkHighlightRange: NSRange?
    private var matchedBrackets: (Int, Int)?
    private var imagePreviewCache: [String: NSImage] = [:]
    private var lastCacheDark: Bool?

    private var undoTarget: UndoManager? {
        if let own = undoManager, own.canUndo { return own }
        return fallbackUndo ?? undoManager
    }

    private var redoTarget: UndoManager? {
        if let own = undoManager, own.canRedo { return own }
        return fallbackUndo ?? undoManager
    }

    @objc func undo(_ sender: Any?) {
        undoTarget?.undo()
    }

    @objc func redo(_ sender: Any?) {
        redoTarget?.redo()
    }

    override func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        switch item.action {
        case #selector(undo(_:)):
            let target = undoTarget
            (item as? NSMenuItem)?.title = target?.undoMenuItemTitle ?? "Undo"
            return target?.canUndo == true
        case #selector(redo(_:)):
            let target = redoTarget
            (item as? NSMenuItem)?.title = target?.redoMenuItemTitle ?? "Redo"
            return target?.canRedo == true
        default:
            return super.validateUserInterfaceItem(item)
        }
    }

    static let ignoredBracket = NSAttributedString.Key("LoomIgnoredBracket")

    deinit {
        pendingHover?.cancel()
        popup.hide()
        docPopover.hide()
        signaturePopover.hide()
    }

    var isDarkAppearance: Bool { effectiveAppearance.loomIsDark }

    static func codeFont() -> NSFont {
        (LoomFont.loomMonospaced(ofSize: 12.5, weight: .regular) as NSFont)
    }

    static func codeParagraphStyle() -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = 19
        style.maximumLineHeight = 19
        return style
    }

    func configureCode(dark: Bool, inset: NSSize) {
        configure()
        let font = Self.codeFont()
        let para = Self.codeParagraphStyle()
        self.font = font
        defaultParagraphStyle = para
        typingAttributes = [.font: font, .foregroundColor: EditorDesignPalette.text(dark: dark).color, .paragraphStyle: para]
        isAutomaticQuoteSubstitutionEnabled = false
        isAutomaticDashSubstitutionEnabled = false
        isAutomaticTextReplacementEnabled = false
        isAutomaticSpellingCorrectionEnabled = false
        isContinuousSpellCheckingEnabled = false
        isGrammarCheckingEnabled = false
        isRichText = false
        allowsUndo = true
        usesFindBar = true
        isIncrementalSearchingEnabled = true
        textContainerInset = inset
        isVerticallyResizable = true
        isHorizontallyResizable = false
        autoresizingMask = [.width]
        maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textContainer?.widthTracksTextView = true
    }

    func configure() {
        popup.onAccept = { [weak self] item in self?.accept(item) }
        setAccessibilityRole(.textArea)
        setAccessibilityLabel("Loom code editor")
        setAccessibilityIdentifier("editor.code")
        applyEditorAppearance()
    }

    func applyEditorAppearance() {
        let dark = isDarkAppearance
        backgroundColor = EditorDesignPalette.editorBackground(dark: dark).color
        insertionPointColor = EditorDesignPalette.accent(dark: dark).color
        selectedTextAttributes = [
            .backgroundColor: EditorDesignPalette.accent(dark: dark).color.withAlphaComponent(dark ? 0.30 : 0.18),
        ]
        if lastCacheDark != dark {
            lastCacheDark = dark
            imagePreviewCache.removeAll()
        }
        needsDisplay = true
    }

    func refreshInlineImagePreviews() {
        imagePreviewCache.removeAll()
        needsDisplay = true
    }

    @available(macOS 10.14, *)
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyEditorAppearance()
    }

    func rebuildLineIndex() {
        lineIndex.rebuild(string)
    }

    func updateBracketMatch() {
        let next = findMatchingBrackets()
        if next?.0 != matchedBrackets?.0 || next?.1 != matchedBrackets?.1 {
            matchedBrackets = next
            needsDisplay = true
        }
    }

    private var typing: CodeTyping { CodeTyping(textStorage?.mutableString ?? "", syntax: editingLanguage.syntax) }

    func findMatchingBrackets() -> (Int, Int)? {
        let selection = selectedRange()
        guard selection.length == 0 else { return nil }
        let storage = textStorage
        return typing.matchingBrackets(at: selection.location) {
            storage?.attribute(Self.ignoredBracket, at: $0, effectiveRange: nil) != nil
        }
    }

    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard let lm = layoutManager, let tc = textContainer else { return }
        let dark = isDarkAppearance
        let sel = selectedRange()
        if sel.length == 0, let line = lineRect(at: sel.location) {
            let band = NSRect(x: 0, y: line.minY, width: bounds.width, height: line.height)
            if band.intersects(rect) {
                EditorDesignPalette.currentLine(dark: dark).color.setFill()
                band.fill()
            }
        }
        let nsLen = (string as NSString).length
        if let pair = matchedBrackets, pair.0 < nsLen, pair.1 < nsLen {
            let fill = EditorDesignPalette.bracketFill(dark: dark).color
            let stroke = EditorDesignPalette.bracketBorder(dark: dark).color
            for pos in [pair.0, pair.1] {
                let glyph = lm.glyphIndexForCharacter(at: pos)
                if glyph < lm.numberOfGlyphs {
                    var box = lm.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: tc)
                    box.origin.x += textContainerOrigin.x
                    box.origin.y += textContainerOrigin.y
                    if box.intersects(rect) {
                        let rounded = box.insetBy(dx: -1, dy: 1)
                        let path = NSBezierPath(roundedRect: rounded, xRadius: 3, yRadius: 3)
                        fill.setFill()
                        path.fill()
                        stroke.setStroke()
                        path.lineWidth = 1
                        path.stroke()
                    }
                }
            }
        }
        drawDiagnosticSquiggles(in: rect, lm: lm, tc: tc, dark: dark)
    }

    private func drawDiagnosticSquiggles(in rect: NSRect, lm: NSLayoutManager, tc: NSTextContainer, dark: Bool) {
        guard !popup.isVisible, !diagnosticMarks.isEmpty else { return }
        let length = (string as NSString).length
        for mark in diagnosticMarks {
            guard mark.range.location >= 0, mark.range.location < length else { continue }
            let clamped = NSRange(location: mark.range.location, length: max(1, min(mark.range.length, length - mark.range.location)))
            let glyphRange = lm.glyphRange(forCharacterRange: clamped, actualCharacterRange: nil)
            guard glyphRange.length > 0 else { continue }
            var box = lm.boundingRect(forGlyphRange: glyphRange, in: tc)
            box.origin.x += textContainerOrigin.x
            box.origin.y += textContainerOrigin.y
            let waveRect = NSRect(x: box.minX, y: box.maxY - 3, width: max(10, box.width), height: 4)
            guard waveRect.intersects(rect) else { continue }
            let color = mark.isError ? EditorDesignPalette.error(dark: dark).color : EditorDesignPalette.warning(dark: dark).color
            color.setStroke()
            let path = NSBezierPath()
            path.lineWidth = 1.25
            let step: CGFloat = 3.0
            let amp: CGFloat = 1.5
            let baseY = box.maxY - 1.5
            var x = box.minX
            var up = true
            path.move(to: NSPoint(x: x, y: baseY))
            while x < box.maxX {
                let nextX = min(box.maxX, x + step)
                path.line(to: NSPoint(x: nextX, y: baseY + (up ? -amp : amp)))
                up.toggle()
                x = nextX
            }
            path.stroke()
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        drawInlineDecorations(in: dirtyRect)
    }

    private func drawInlineDecorations(in dirtyRect: NSRect) {
        guard let lm = layoutManager, let tc = textContainer else { return }
        let ns = string as NSString
        guard ns.length > 0 else { return }
        let dark = isDarkAppearance
        let visibleGlyphs = lm.glyphRange(forBoundingRect: dirtyRect, in: tc)
        guard visibleGlyphs.length > 0 else { return }
        let visibleChars = lm.characterRange(forGlyphRange: visibleGlyphs, actualGlyphRange: nil)
        let theme = themeProvider?() ?? (dark ? .dark : .light)

        var diagnosticsByLine: [Int: CodeDiagnosticMark] = [:]
        if !popup.isVisible {
            for mark in diagnosticMarks where mark.line > 0 {
                if let existing = diagnosticsByLine[mark.line] {
                    if !existing.isError && mark.isError { diagnosticsByLine[mark.line] = mark }
                } else {
                    diagnosticsByLine[mark.line] = mark
                }
            }
        }

        var offset = ns.lineRange(for: NSRange(location: visibleChars.location, length: 0)).location
        let maxOffset = min(ns.length, NSMaxRange(visibleChars))
        while offset < maxOffset {
            let lineRange = ns.lineRange(for: NSRange(location: offset, length: 0))
            let lineText = ns.substring(with: lineRange)
            let lineNumber = lineIndex.line(forOffset: lineRange.location)
            let contentEnd = lineRange.location + lineText.trimmingCharacters(in: .newlines).utf16.count
            let endChar = max(lineRange.location, min(contentEnd > 0 ? contentEnd - 1 : lineRange.location, ns.length - 1))
            let endGlyph = lm.glyphIndexForCharacter(at: endChar)
            var used = lm.lineFragmentUsedRect(forGlyphAt: endGlyph, effectiveRange: nil)
            used.origin.x += textContainerOrigin.x
            used.origin.y += textContainerOrigin.y
            var cursorX = used.maxX + 12

            var swatches: [(NSColor, String)] = []
            for token in LoomCodeLineScanner.colorTokens(in: lineText) {
                switch token {
                case let .token(name):
                    if let cg = theme.colors[name], let c = NSColor(cgColor: cg) {
                        swatches.append((c, "." + name))
                    }
                case let .hex(hex):
                    if let c = EditorDesign.parseHexColor(hex) {
                        swatches.append((c, hex))
                    }
                }
            }
            for (swatchColor, _) in swatches {
                guard cursorX + 14 < bounds.width - 12 else { break }
                let box = NSRect(x: cursorX, y: used.midY - 5.5, width: 11, height: 11)
                let path = NSBezierPath(roundedRect: box, xRadius: 3, yRadius: 3)
                swatchColor.setFill()
                path.fill()
                NSColor.labelColor.withAlphaComponent(dark ? 0.35 : 0.22).setStroke()
                path.lineWidth = 0.75
                path.stroke()
                cursorX += 15
            }

            for name in LoomCodeLineScanner.imageCalls(in: lineText) {
                guard cursorX + 18 < bounds.width - 12 else { break }
                if let preview = resolvePreviewImage(name, dark: dark) {
                    let pill = NSRect(x: cursorX, y: used.midY - 7.5, width: 17, height: 15)
                    let bg = NSBezierPath(roundedRect: pill, xRadius: 3.5, yRadius: 3.5)
                    EditorDesignPalette.surface(dark: dark).color.setFill()
                    bg.fill()
                    EditorDesignPalette.separator(dark: dark).color.setStroke()
                    bg.lineWidth = 0.75
                    bg.stroke()
                    preview.draw(in: pill.insetBy(dx: 2.5, dy: 1.5))
                    cursorX += 21
                }
            }

            if let mark = diagnosticsByLine[lineNumber], cursorX + 48 < bounds.width - 8 {
                let tint = mark.isError ? EditorDesignPalette.error(dark: dark).color : EditorDesignPalette.warning(dark: dark).color
                let glyph = mark.isError ? "⊗" : "▲"
                let maxWidth = bounds.width - cursorX - 10
                let labelText = "\(glyph) \(mark.message)" as NSString
                let para = NSMutableParagraphStyle()
                para.lineBreakMode = .byTruncatingTail
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: NSFont.systemFont(ofSize: 10.5, weight: .medium),
                    .foregroundColor: tint,
                    .paragraphStyle: para,
                ]
                let measured = labelText.size(withAttributes: attrs)
                let pillWidth = min(maxWidth, measured.width + 14)
                let pill = NSRect(x: cursorX, y: used.midY - 8, width: pillWidth, height: 16)
                let path = NSBezierPath(roundedRect: pill, xRadius: 4, yRadius: 4)
                tint.withAlphaComponent(dark ? 0.16 : 0.11).setFill()
                path.fill()
                tint.withAlphaComponent(dark ? 0.35 : 0.25).setStroke()
                path.lineWidth = 0.75
                path.stroke()
                labelText.draw(in: NSRect(x: pill.minX + 7, y: pill.minY + 1.5, width: pill.width - 14, height: 14), withAttributes: attrs)
            }

            let next = NSMaxRange(lineRange)
            if next <= offset { break }
            offset = next
        }
    }

    private func resolvePreviewImage(_ rawName: String, dark: Bool) -> NSImage? {
        let name = rawName.hasPrefix("sf:") ? String(rawName.dropFirst(3)) : rawName
        if let cached = imagePreviewCache[name] { return cached }
        var resolved: NSImage?
        if let custom = imageResolver?(rawName) ?? imageResolver?(name) {
            resolved = custom
        } else if let themeImg = themeProvider?().images?(name) {
            resolved = NSImage(cgImage: themeImg, size: NSSize(width: themeImg.width, height: themeImg.height))
        } else if #available(macOS 11.0, *), !name.isEmpty,
                  name.utf8.allSatisfy({ ($0 >= 97 && $0 <= 122) || ($0 >= 48 && $0 <= 57) || $0 == 46 }),
                  let sym = NSImage(systemSymbolName: name, accessibilityDescription: nil) {
            let config = NSImage.SymbolConfiguration(pointSize: 11, weight: .medium)
            let configured = sym.withSymbolConfiguration(config) ?? sym
            let tinted = NSImage(size: NSSize(width: 14, height: 14), flipped: false) { rect in
                EditorDesignPalette.text(dark: dark).color.set()
                configured.draw(in: rect)
                rect.fill(using: .sourceAtop)
                return true
            }
            resolved = tinted
        }
        if let resolved {
            if imagePreviewCache.count >= 128 { imagePreviewCache.removeAll() }
            imagePreviewCache[name] = resolved
        }
        return resolved
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = hoverTracking { removeTrackingArea(t) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area)
        hoverTracking = area
    }

    private func char(at index: Int) -> Character? {
        let ns = string as NSString
        guard index >= 0, index < ns.length, let scalar = Unicode.Scalar(ns.character(at: index)) else { return nil }
        return Character(scalar)
    }

    private func characterOffset(at windowPoint: NSPoint) -> Int? {
        guard let lm = layoutManager, let tc = textContainer else { return nil }
        let viewPoint = convert(windowPoint, from: nil)
        let containerPoint = NSPoint(x: viewPoint.x - textContainerOrigin.x, y: viewPoint.y - textContainerOrigin.y)
        guard containerPoint.x >= 0, containerPoint.y >= 0 else { return nil }
        let glyphIndex = lm.glyphIndex(for: containerPoint, in: tc, fractionOfDistanceThroughGlyph: nil)
        guard glyphIndex < lm.numberOfGlyphs else { return nil }
        let glyphRect = lm.boundingRect(forGlyphRange: NSRange(location: glyphIndex, length: 1), in: tc)
        guard glyphRect.insetBy(dx: -4, dy: -2).contains(containerPoint) else { return nil }
        let charIndex = lm.characterIndexForGlyph(at: glyphIndex)
        return charIndex < (string as NSString).length ? charIndex : nil
    }

    private func screenAnchor(for range: NSRange) -> NSRect {
        let ns = string as NSString
        let clamped = NSRange(location: max(0, min(range.location, ns.length)), length: max(0, min(range.length, max(0, ns.length - max(0, range.location)))))
        return firstRect(forCharacterRange: clamped, actualRange: nil)
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let jumpModifier = flags.contains(.command) || flags.contains(.option)

        guard let offset = characterOffset(at: event.locationInWindow) else {
            clearLinkHighlight()
            pendingHover?.cancel()
            hoveredRange = nil
            if !docPopover.contains(screenPoint: NSEvent.mouseLocation) {
                docPopover.hide()
            }
            return
        }

        if jumpModifier {
            if let (range, _) = docProvider?(string, offset) {
                setLinkHighlight(range)
                NSCursor.pointingHand.set()
            } else {
                clearLinkHighlight()
            }
        } else {
            clearLinkHighlight()
        }

        guard !popup.isVisible else {
            docPopover.hide()
            return
        }

        if let current = hoveredRange, NSLocationInRange(offset, current), docPopover.isVisible {
            return
        }
        pendingHover?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.showHoverDoc(at: offset)
        }
        pendingHover = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.22, execute: work)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        clearLinkHighlight()
        pendingHover?.cancel()
        hoveredRange = nil
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in
            guard let self else { return }
            if !self.docPopover.contains(screenPoint: NSEvent.mouseLocation) {
                self.docPopover.hide()
            }
        }
    }

    override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if !flags.contains(.command) && !flags.contains(.option) {
            clearLinkHighlight()
        }
    }

    override func mouseDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if (flags.contains(.command) || flags.contains(.option)), let offset = characterOffset(at: event.locationInWindow) {
            if jumpAt(offset: offset) {
                clearLinkHighlight()
                return
            }
        }
        popup.hide()
        docPopover.hide()
        super.mouseDown(with: event)
    }

    private func diagnosticHover(at offset: Int) -> (NSRange, LoomDocEntry)? {
        for mark in diagnosticMarks where NSLocationInRange(offset, mark.range) {
            let title = mark.isError ? "Compile Error" : "Compiler Warning"
            let sig = "Line \(mark.line), Column \(mark.column)"
            let hint = mark.hasQuickFix ? "A quick fix is available in the Diagnostics panel." : nil
            let entry = LoomDocEntry(name: title, qualifiedName: title, category: "Diagnostics", kind: .keyword,
                                     signature: sig, summary: mark.message, detail: mark.message, example: hint)
            return (mark.range, entry)
        }
        return nil
    }

    private func previewAttachment(for doc: LoomDocEntry, range: NSRange) -> DocPreviewAttachment? {
        let theme = themeProvider?() ?? (isDarkAppearance ? .dark : .light)
        if doc.kind == .token, let cg = theme.colors[doc.name] {
            let lightHex = LoomTheme.light.colors[doc.name].map(EditorDesign.hexString)
            let darkHex = LoomTheme.dark.colors[doc.name].map(EditorDesign.hexString)
            let subtitle = [lightHex.map { "Day \($0)" }, darkHex.map { "Night \($0)" }].compactMap { $0 }.joined(separator: "  ·  ")
            return .color(NSColor(cgColor: cg) ?? .labelColor, title: "." + doc.name, detail: subtitle.isEmpty ? EditorDesign.hexString(cg) : subtitle)
        }
        let ns = string as NSString
        if NSMaxRange(range) <= ns.length {
            let slice = ns.substring(with: range).trimmingCharacters(in: CharacterSet(charactersIn: "\""))
            if let hexColor = EditorDesign.parseHexColor(slice) {
                return .color(hexColor, title: slice, detail: "Literal color")
            }
            if doc.kind == .string, let img = resolvePreviewImage(slice, dark: isDarkAppearance) {
                return .image(img, title: slice)
            }
        }
        return nil
    }

    @discardableResult
    func showHoverDoc(at offset: Int) -> LoomDocEntry? {
        guard let window = window else { return nil }
        if let (range, diag) = diagnosticHover(at: offset) {
            hoveredRange = range
            let anchor = screenAnchor(for: range)
            docPopover.show(diag, range: range, anchor: anchor, parent: window, preview: nil)
            return diag
        }
        guard let (range, doc) = docProvider?(string, offset) else {
            docPopover.hide()
            hoveredRange = nil
            return nil
        }
        hoveredRange = range
        let anchor = screenAnchor(for: range)
        let preview = previewAttachment(for: doc, range: range)
        docPopover.show(doc, range: range, anchor: anchor, parent: window, preview: preview)
        return doc
    }

    @discardableResult
    func jumpAt(offset: Int) -> Bool {
        guard let (_, doc) = docProvider?(string, offset) else { return false }
        popup.hide()
        docPopover.hide()
        signaturePopover.hide()
        if case let .document(declRange)? = doc.sourceLocation {
            onJumpToRange?(declRange)
            return true
        }
        onJumpToDoc?(doc)
        return true
    }

    private func setLinkHighlight(_ range: NSRange) {
        guard linkHighlightRange != range else { return }
        clearLinkHighlight()
        let ns = string as NSString
        guard let lm = layoutManager, NSMaxRange(range) <= ns.length else { return }
        lm.addTemporaryAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, forCharacterRange: range)
        lm.addTemporaryAttribute(.foregroundColor, value: NSColor.linkColor, forCharacterRange: range)
        linkHighlightRange = range
    }

    private func clearLinkHighlight() {
        guard let range = linkHighlightRange, let lm = layoutManager else {
            linkHighlightRange = nil
            return
        }
        let ns = string as NSString
        if NSMaxRange(range) <= ns.length {
            lm.removeTemporaryAttribute(.underlineStyle, forCharacterRange: range)
        }
        linkHighlightRange = nil
    }

    private func canTriggerCompletion(at cursor: Int) -> Bool {
        guard usesLoomCompletions else { return true }
        let source = string as NSString
        guard cursor > 0, cursor <= source.length, let scalar = Unicode.Scalar(source.character(at: cursor - 1)) else { return false }
        return scalar == "." || scalar == "$" || scalar == "\"" || LoomCompletion.isIdentScalar(scalar)
    }

    func refreshCompletion(force: Bool) {
        guard let provider = completionProvider, let window = window, !suppressCompletion else { return }
        let caret = selectedRange()
        guard caret.length == 0 else {
            popup.hide()
            return
        }
        guard force || canTriggerCompletion(at: caret.location) else {
            popup.hide()
            refreshSignatureHelp(forceShow: false)
            return
        }
        let (range, items) = provider(string, caret.location)
        let partial = (string as NSString).substring(with: range)
        let before = char(at: range.location - 1)
        let trigger = (before == "." && !(char(at: range.location - 2)?.isNumber ?? false)) || before == "$" || (before == "\"" && LoomCompletion.isInString(string, at: caret.location))
        let exact = items.count == 1 && items[0].label == partial
        if items.isEmpty || exact || (!force && partial.isEmpty && !trigger) {
            popup.hide()
            refreshSignatureHelp(forceShow: false)
            return
        }
        docPopover.hide()
        signaturePopover.hide()
        let anchor = firstRect(forCharacterRange: NSRange(location: range.location, length: 0), actualRange: nil)
        popup.show(items: Array(items.prefix(300)), range: range, partial: partial, anchor: anchor, parent: window)
    }

    func refreshSignatureHelp(forceShow: Bool = false, resolving resolve: ((String, Int) -> LoomSignatureHelp?)? = nil) {
        guard let provider = resolve ?? signatureProvider, let window = window else {
            signaturePopover.hide()
            return
        }
        if popup.isVisible && !forceShow {
            signaturePopover.hide()
            return
        }
        let caret = selectedRange()
        guard caret.length == 0, let help = provider(string, caret.location) else {
            signaturePopover.hide()
            return
        }
        let anchor = firstRect(forCharacterRange: NSRange(location: caret.location, length: 0), actualRange: nil)
        signaturePopover.show(help, anchor: anchor, parent: window)
    }

    func hidePopovers() {
        popup.hide()
        docPopover.hide()
        signaturePopover.hide()
    }

    func hideCompletionIfCaretLeft() {
        guard popup.isVisible else { return }
        let caret = selectedRange().location
        if caret < popup.range.location || caret > NSMaxRange(popup.range) + 1 { popup.hide() }
    }

    func insertLibraryImport(_ library: String, preserving selection: NSRange) -> NSRange {
        let edit = typing.libraryImport(library, preserving: selection)
        if let text = edit.text { insertText(text, replacementRange: edit.range ?? selection) }
        return edit.selection ?? selection
    }

    private func apply(_ edit: CodeEdit) {
        if let text = edit.text { insertText(text, replacementRange: edit.range ?? selectedRange()) }
        if let selection = edit.selection { setSelectedRange(selection) }
    }

    func insertSnippet(_ text: String, replacementRange: NSRange? = nil) {
        let range = replacementRange ?? selectedRange()
        popup.hide()
        docPopover.hide()
        suppressCompletion = true
        insertText(text, replacementRange: range)
        suppressCompletion = false
        placeCaretInsideInserted(text, startLocation: range.location)
        refreshSignatureHelp(forceShow: false)
    }

    private func placeCaretInsideInserted(_ text: String, startLocation: Int) {
        if let caret = CodeTyping.caret(inInserted: text) {
            setSelectedRange(NSRange(location: startLocation + caret, length: 0))
        }
    }

    private func accept(_ item: LoomCompletionItem) {
        let prefix = popup.range
        let caret = selectedRange()
        guard caret.length == 0, caret.location == NSMaxRange(prefix) else {
            popup.hide()
            return
        }
        let (range, text) = completionData?()?.completionEdit(for: item, in: string, prefix: prefix) ?? (prefix, item.insert)
        popup.hide()
        docPopover.hide()
        suppressCompletion = true
        insertText(text, replacementRange: range)
        suppressCompletion = false
        placeCaretInsideInserted(text, startLocation: range.location)
        if item.retriggerCompletion {
            refreshCompletion(force: true)
        } else {
            refreshSignatureHelp(forceShow: false)
        }
    }

    func type(_ text: String) {
        for character in text {
            if character == "\n" {
                pressReturn()
            } else {
                insertText(String(character), replacementRange: NSRange(location: NSNotFound, length: 0))
            }
        }
    }

    func pressReturn() {
        doCommand(by: #selector(insertNewline(_:)))
    }

    override func doCommand(by selector: Selector) {
        if popup.isVisible {
            switch selector {
            case #selector(moveUp(_:)):
                return popup.move(-1)
            case #selector(moveDown(_:)):
                return popup.move(1)
            case #selector(insertNewline(_:)), #selector(insertTab(_:)):
                if let item = popup.selected { accept(item) }
                return
            case #selector(cancelOperation(_:)):
                return popup.hide()
            default:
                popup.hide()
            }
        } else if selector == #selector(cancelOperation(_:)) {
            if docPopover.isVisible || signaturePopover.isVisible {
                docPopover.hide()
                signaturePopover.hide()
                return
            }
        }
        super.doCommand(by: selector)
    }

    override func complete(_ sender: Any?) {
        refreshCompletion(force: true)
    }

    override func insertText(_ insert: Any, replacementRange: NSRange) {
        docPopover.hide()
        guard !suppressCompletion, let s = insert as? String, s.count == 1, let c = s.first, replacementRange.location == NSNotFound, selectedRange().length == 0 else {
            super.insertText(insert, replacementRange: replacementRange)
            return
        }
        let caret = selectedRange().location
        let edit = typing.insertion(of: c, at: caret)
        if let text = edit.text { super.insertText(text, replacementRange: edit.range ?? replacementRange) }
        if let selection = edit.selection { setSelectedRange(selection) }
        refreshCompletion(force: false)
    }

    override func deleteBackward(_ sender: Any?) {
        let sel = selectedRange()
        if sel.length == 0, let pair = typing.emptyPair(around: sel.location) {
            insertText("", replacementRange: pair)
        } else {
            super.deleteBackward(sender)
        }
        if popup.isVisible { refreshCompletion(force: false) }
        else { refreshSignatureHelp(forceShow: false) }
    }

    override func insertNewline(_ sender: Any?) {
        apply(typing.newline(at: selectedRange().location))
    }

    override func insertTab(_ sender: Any?) {
        insertText(String(repeating: " ", count: CodeTyping.indentWidth), replacementRange: selectedRange())
    }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let key = event.charactersIgnoringModifiers ?? ""
        if flags == .command && key == "s" { return onSave?() ?? () }
        if flags == .command && key == "/" { return toggleComment() }
        if flags == [.command, .shift] && key.lowercased() == "l" { return onToggleLibrary?() ?? () }
        if flags == .control && key == "i" { return onFormat?() ?? () }
        if flags == .control && key == " " { return refreshCompletion(force: true) }
        if onKeyCommand?(event) == true { return }
        super.keyDown(with: event)
    }

    override var string: String {
        willSet { layoutManager?.allowsNonContiguousLayout = false }
    }

    override func shouldChangeText(inRanges ranges: [NSValue], replacementStrings: [String]?) -> Bool {
        guard super.shouldChangeText(inRanges: ranges, replacementStrings: replacementStrings) else { return false }
        let reuse = canReuseLayout(in: ranges, replacements: replacementStrings)
        if layoutManager?.allowsNonContiguousLayout != reuse { layoutManager?.allowsNonContiguousLayout = reuse }
        return true
    }

    private func canReuseLayout(in ranges: [NSValue], replacements: [String]?) -> Bool {
        guard lineIndex.mayContainNonASCII, window != nil, !hasMarkedText(),
              ranges.count == 1, let range = ranges.first?.rangeValue,
              let replacement = replacements?.first, !replacement.contains(where: \.isNewline) else { return false }
        let viewport = visibleRect
        guard viewport.minY <= textContainerInset.height, viewport.maxY < bounds.maxY else { return false }
        let text = string as NSString
        guard range.location >= 0, range.length >= 0, range.location <= text.length - range.length else { return false }
        return text.rangeOfCharacter(from: .newlines, options: [], range: range).location == NSNotFound
    }

    override func resignFirstResponder() -> Bool {
        popup.hide()
        signaturePopover.hide()
        return super.resignFirstResponder()
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil {
            pendingHover?.cancel()
            hidePopovers()
        }
        super.viewWillMove(toWindow: newWindow)
    }

    func toggleComment() {
        apply(typing.commentToggle(selectedRange()))
    }

    func lineRect(at location: Int) -> NSRect? {
        guard let lm = layoutManager, let tc = textContainer else { return nil }
        let ns = string as NSString
        lm.ensureLayout(for: tc)
        var rect: NSRect
        if location >= ns.length, !lm.extraLineFragmentRect.isEmpty {
            rect = lm.extraLineFragmentRect
        } else {
            let glyph = lm.glyphIndexForCharacter(at: min(location, max(0, ns.length - 1)))
            rect = lm.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
        }
        rect.origin.x += textContainerOrigin.x
        rect.origin.y += textContainerOrigin.y
        return rect
    }

    override func setFrameSize(_ newSize: NSSize) {
        if newSize.width != frame.width, let layout = layoutManager, layout.allowsNonContiguousLayout {
            layout.allowsNonContiguousLayout = false
            if let textContainer { layout.ensureLayout(for: textContainer) }
        }
        super.setFrameSize(newSize)
        needsDisplay = true
    }
}

final class LineNumberRuler: NSRulerView {
    weak var textView: LoomCodeTextView?
    var errorLine: Int? { didSet { needsDisplay = true } }
    var diagnosticLines: [Int: Bool] = [:] { didSet { needsDisplay = true } }
    var changedLines: Set<Int> = [] { didSet { if changedLines != oldValue { needsDisplay = true } } }
    var onClickDiagnosticLine: ((Int) -> Void)?

    init(textView: LoomCodeTextView, scrollView: NSScrollView) {
        self.textView = textView
        super.init(scrollView: scrollView, orientation: .verticalRuler)
        ruleThickness = 50
        clientView = textView
    }

    required init(coder: NSCoder) { fatalError() }

    private var isDark: Bool { effectiveAppearance.loomIsDark }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let tv = textView, let lm = tv.layoutManager, let tc = tv.textContainer else { return }
        let dark = isDark
        EditorDesignPalette.gutterBackground(dark: dark).color.setFill()
        bounds.fill()
        EditorDesignPalette.separator(dark: dark).color.setFill()
        NSRect(x: ruleThickness - 1, y: 0, width: 1, height: bounds.height).fill()

        let ns = tv.string as NSString
        let visible = tv.visibleRect
        let glyphs = lm.glyphRange(forBoundingRect: visible, in: tc)
        let chars = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        var line = tv.lineIndex.line(forOffset: chars.location)
        let caretLine = tv.lineIndex.line(forOffset: tv.selectedRange().location)
        let regularFont = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .regular)
        let activeFont = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .semibold)
        var index = tv.lineIndex.offset(forLine: line)

        while true {
            guard let lineRect = tv.lineRect(at: index) else { break }
            let r = convert(lineRect, from: tv)
            let isCaret = line == caretLine
            let diagIsError = diagnosticLines[line] ?? (line == errorLine ? true : nil)

            if isCaret {
                EditorDesignPalette.currentLine(dark: dark).color.setFill()
                NSRect(x: 0, y: r.minY, width: ruleThickness - 1, height: r.height).fill()
                EditorDesignPalette.accent(dark: dark).color.setFill()
                NSRect(x: 0, y: r.minY + 1, width: 2.5, height: max(4, r.height - 2)).fill()
            }

            if changedLines.contains(line) {
                EditorDesignPalette.accent(dark: dark).color.setFill()
                NSRect(x: ruleThickness - 5, y: r.minY, width: 3, height: r.height).fill()
            }

            if let isError = diagIsError {
                let markerColor = isError ? EditorDesignPalette.error(dark: dark).color : EditorDesignPalette.warning(dark: dark).color
                markerColor.setFill()
                let dot = NSRect(x: 6, y: r.midY - 3.5, width: 7, height: 7)
                NSBezierPath(ovalIn: dot).fill()
            }

            let color: NSColor
            if let isError = diagIsError {
                color = isError ? EditorDesignPalette.error(dark: dark).color : EditorDesignPalette.warning(dark: dark).color
            } else if isCaret {
                color = EditorDesignPalette.text(dark: dark).color
            } else {
                color = EditorDesignPalette.muted(dark: dark).color
            }
            let label = "\(line)" as NSString
            let attrs: [NSAttributedString.Key: Any] = [.font: isCaret ? activeFont : regularFont, .foregroundColor: color]
            let size = label.size(withAttributes: attrs)
            label.draw(at: NSPoint(x: ruleThickness - size.width - 9, y: r.midY - size.height / 2), withAttributes: attrs)

            guard index < ns.length else { break }
            let lineRange = ns.lineRange(for: NSRange(location: index, length: 0))
            index = NSMaxRange(lineRange)
            line += 1
            if index > NSMaxRange(chars) || (index >= ns.length && ns.character(at: ns.length - 1) != 10) { break }
        }
    }

    override func mouseDown(with event: NSEvent) {
        guard let tv = textView, let lm = tv.layoutManager, let tc = tv.textContainer else { return }
        let local = convert(event.locationInWindow, from: nil)
        let tvPoint = tv.convert(local, from: self)
        let containerPoint = NSPoint(x: 0, y: max(0, tvPoint.y - tv.textContainerOrigin.y))
        let glyph = lm.glyphIndex(for: containerPoint, in: tc)
        let charIdx = lm.characterIndexForGlyph(at: glyph)
        let line = tv.lineIndex.line(forOffset: charIdx)
        if diagnosticLines[line] != nil || line == errorLine {
            onClickDiagnosticLine?(line)
        }
    }
}

public final class LoomCodeEditorView: NSView, NSTextViewDelegate, NSTextStorageDelegate {
    public var onChange: ((String) -> Void)?
    public var onSave: (() -> Void)?
    public var fallbackUndoManager: UndoManager? {
        get { codeView.fallbackUndo }
        set { codeView.fallbackUndo = newValue }
    }
    private let textUndo = UndoManager()
    public private(set) var language: Language = .loom {
        didSet {
            if language != .loom { completionSource.forgetScope() }
            codeView.usesLoomCompletions = language == .loom
        }
    }
    var completionSource = CodeCompletionSource()

    private let scroll = NSScrollView()
    private let codeView: LoomCodeTextView
    private let ruler: LineNumberRuler
    private var diagnostics: [LoomCodeDiagnostic] = []
    private var settingText = false
    private var highlighting = CodeHighlight()

    public override init(frame frameRect: NSRect) {
        if #available(macOS 13.0, *) {
            codeView = LoomCodeTextView(usingTextLayoutManager: false)
        } else {
            codeView = LoomCodeTextView(frame: .zero)
        }
        ruler = LineNumberRuler(textView: codeView, scrollView: scroll)
        super.init(frame: frameRect)
        configureCode()
        scroll.frame = bounds
        scroll.autoresizingMask = [.width, .height]
        scroll.documentView = codeView
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .noBorder
        scroll.verticalRulerView = ruler
        scroll.hasVerticalRuler = true
        scroll.rulersVisible = true
        ruler.ruleThickness = 40
        ruler.onClickDiagnosticLine = { [weak self] line in self?.reveal(line: line, column: 1) }
        addSubview(scroll)
        NotificationCenter.default.addObserver(self, selector: #selector(codeScrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
    }

    @objc private func codeScrolled() {
        codeView.hidePopovers()
    }

    required init?(coder: NSCoder) { fatalError() }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { completionSource.forgetScope() }
    }

    public var text: String { codeView.string }

    public var isEditable: Bool {
        get { codeView.isEditable }
        set { codeView.isEditable = newValue }
    }

    public func setText(_ text: String, language: Language) {
        guard text != codeView.string || language != self.language else { return }
        self.language = language
        codeView.editingLanguage = language
        settingText = true
        codeView.hidePopovers()
        codeView.string = text
        codeView.setSelectedRange(NSRange(location: 0, length: 0))
        textUndo.removeAllActions()
        settingText = false
        diagnostics = []
        highlight()
        syncDiagnostics()
    }

    public func setDiagnostics(_ diagnostics: [LoomCodeDiagnostic]) {
        guard diagnostics != self.diagnostics else { return }
        self.diagnostics = diagnostics
        syncDiagnostics()
    }

    public func reveal(line: Int, column: Int) {
        let range = LoomSyntax.range(codeView.string, line: line, column: column)
        codeView.setSelectedRange(NSRange(location: range.location, length: 0))
        codeView.scrollRangeToVisible(range)
        window?.makeFirstResponder(codeView)
    }

    public func focus() {
        window?.makeFirstResponder(codeView)
    }

    public var changedLines: Set<Int> {
        get { ruler.changedLines }
        set { ruler.changedLines = newValue }
    }

    func completionChanged() { highlight() }

    public func insert(_ template: String, importing library: String? = nil) {
        guard codeView.isEditable else { return }
        var caret = codeView.selectedRange()
        if let library, !library.isEmpty {
            caret = codeView.insertLibraryImport(library, preserving: caret)
        }
        window?.makeFirstResponder(codeView)
        codeView.insertSnippet(template, replacementRange: caret)
    }

    public func textDidChange(_ notification: Notification) {
        guard !settingText else { return }
        if !highlightJSONEdit() && !highlightEdit() { highlight() }
        diagnostics = []
        syncDiagnostics()
        codeView.updateBracketMatch()
        onChange?(codeView.string)
    }

    public func textStorage(_ textStorage: NSTextStorage, didProcessEditing mask: NSTextStorageEditActions,
                            range: NSRange, changeInLength delta: Int) {
        guard mask.contains(.editedCharacters) else { return }
        highlighting.noteEdit(range, changeInLength: delta, syntax: language.syntax)
    }

    public func undoManager(for view: NSTextView) -> UndoManager? {
        textUndo
    }

    public func textViewDidChangeSelection(_ notification: Notification) {
        codeView.updateBracketMatch()
        codeView.hideCompletionIfCaretLeft()
    }

    @available(macOS 10.14, *)
    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        codeView.applyEditorAppearance()
        highlight()
        ruler.needsDisplay = true
    }

    private func configureCode() {
        codeView.configureCode(dark: codeView.isDarkAppearance, inset: NSSize(width: 6, height: 8))
        codeView.delegate = self
        codeView.textStorage?.delegate = self
        codeView.setAccessibilityIdentifier("loomdev.code")
        codeView.completionData = { [weak self] in self?.language == .loom ? self?.completion : nil }
        codeView.completionProvider = { [weak self] text, cursor in
            guard let self else { return (NSRange(location: cursor, length: 0), []) }
            return self.completions(text, cursor: cursor)
        }
        codeView.signatureProvider = { [weak self] text, cursor in
            guard let self, self.language == .loom else { return nil }
            return LoomCompletion.signatureHelp(text, cursor: cursor, data: self.indexedCompletion)
        }
        codeView.docProvider = { [weak self] text, offset in
            guard let self, self.language == .loom else { return nil }
            return LoomCompletion.documentation(text, at: offset, data: self.indexedCompletion)
        }
        codeView.onSave = { [weak self] in self?.onSave?() }
    }

    static func color(_ kind: LoomCodeToken.Kind, dark: Bool) -> NSColor { EditorDesign.color(CodeColors.token(kind, dark: dark)) }

    public func tokens() -> [LoomCodeToken] {
        Self.classify(codeView.string, language: language, libraries: completionSource.libraryNames)
    }

    private func highlight() {
        codeView.rebuildLineIndex()
        guard let storage = codeView.textStorage else { return highlighting.discardEdits() }
        apply(highlighting.repaintAll(storage.string, length: storage.length, syntax: language.syntax, libraries: completionSource.libraryNames), to: storage)
        codeView.updateBracketMatch()
    }

    private func highlightEdit() -> Bool {
        guard let storage = codeView.textStorage,
              let repaint = highlighting.repaintEdit(codeView.string, length: storage.length, syntax: language.syntax, libraries: completionSource.libraryNames) else { return false }
        codeView.rebuildLineIndex()
        apply(repaint, to: storage)
        return true
    }

    private func highlightJSONEdit() -> Bool {
        guard let storage = codeView.textStorage,
              let repaint = highlighting.repaintJSONEdit(storage.string, length: storage.length, syntax: language.syntax, lines: &codeView.lineIndex) else { return false }
        apply(repaint, to: storage)
        return true
    }

    private func apply(_ repaint: CodeRepaint, to storage: NSTextStorage) {
        let range = repaint.range
        guard range.length > 0 else { return }
        let dark = codeView.isDarkAppearance
        let palette = EditorPalette.current(dark: dark)
        storage.beginEditing()
        storage.removeAttribute(LoomCodeTextView.ignoredBracket, range: range)
        storage.addAttributes([.foregroundColor: palette.text, .font: LoomCodeTextView.codeFont(), .paragraphStyle: LoomCodeTextView.codeParagraphStyle()], range: range)
        for token in repaint.tokens where NSMaxRange(token.range) <= range.length {
            let span = NSRange(location: range.location + token.range.location, length: token.range.length)
            storage.addAttribute(.foregroundColor, value: Self.color(token.kind, dark: dark), range: span)
            if token.kind == .string || token.kind == .key || token.kind == .comment || token.kind == .interpolation {
                storage.addAttribute(LoomCodeTextView.ignoredBracket, value: true, range: span)
            }
        }
        storage.endEditing()
        ruler.needsDisplay = true
    }

    private func syncDiagnostics() {
        let marked = CodeDiagnosticMarks(diagnostics, in: codeView.string)
        codeView.diagnosticMarks = marked.marks
        ruler.errorLine = marked.errorLine
        ruler.diagnosticLines = marked.lines
    }
}

import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomEditorView {
    public var selectedCode: String { (codeView.string as NSString).substring(with: codeView.selectedRange()) }
    public var signatureHelp: LoomSignatureHelp? { codeView.signaturePopover.isVisible ? codeView.signaturePopover.currentHelp : LoomCompletion.signatureHelp(codeView.string, cursor: codeView.selectedRange().location, data: config.completion) }
    public var errorText: String? { lastCompileFailed ? statusLineText : nil }
    public var outlinedNodes: Set<Int32> { caretNodes }
    public var treeRows: [String] { tree.rows }

    public func showSignatureHelp() {
        window?.makeFirstResponder(codeView)
        codeView.popup.hide()
        codeView.refreshSignatureHelp(forceShow: true)
    }

    public func type(_ text: String) {
        window?.makeFirstResponder(codeView)
        codeView.type(text)
        if pendingCompile != nil { compile(immediately: true) }
    }

    public func acceptCompletion() {
        codeView.pressReturn()
        if pendingCompile != nil { compile(immediately: true) }
    }

    public func select(_ range: NSRange) {
        window?.makeFirstResponder(codeView)
        codeView.setSelectedRange(range)
    }

    public func setInspecting(_ on: Bool) {
        inspecting = on
        overlay.inspecting = on
        if !on { hover(nil) }
        refreshOutlines()
        syncChromeBars()
    }

    public func pick(previewPoint: CGPoint) {
        guard let e = element(atPreviewPoint: previewPoint) else { return }
        pickElement(e)
    }

    public func hover(previewPoint: CGPoint) {
        guard let e = element(atPreviewPoint: previewPoint) else {
            hoverNode = nil
            canvas.showInspectorHUD(nil, targetRectInPreview: nil)
            refreshOutlines()
            return
        }
        hoverNode = e
        refreshOutlines()
        if let preview {
            let frame = preview.renderedFrame(e)
            canvas.showInspectorHUD(String(format: "%@ · %.0f × %.0f", tree.label(e), frame.width, frame.height), targetRectInPreview: frame)
        }
    }

    public func selectTheme(_ index: Int) {
        guard config.themes.indices.contains(index) else { return }
        selectedThemeIndex = index
        context.theme = config.themes[index].theme
        if editedScenario != nil {
            editedScenario?.theme = nil
            rebuildScenario()
        } else {
            journal.diagnostics.withRecording { preview?.update(context: context) }
        }
        canvas.layer?.backgroundColor = nil
        codeView.refreshInlineImagePreviews()
        syncChromeBars()
    }
}

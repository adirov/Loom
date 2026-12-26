import Foundation
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomEditorView: AssistantContextProviding {
    public func assistantContextTarget(atWindowPoint point: NSPoint) -> AssistantDropTarget? {
        guard window != nil else { return nil }
        if isBottomPanelVisible && selectedBottomTab == "tests" {
            let inTests = testsHost.convert(point, from: nil)
            if testsHost.bounds.contains(inTests) {
                return testResultContextTarget(atWindowPoint: point)
            }
        }
        let inCanvas = canvas.convert(point, from: nil)
        if canvas.bounds.contains(inCanvas) {
            return previewContextTarget(atWindowPoint: point)
        }
        let inCode = codeZone.convert(point, from: nil)
        if codeZone.bounds.contains(inCode) {
            return editorCodeContextTarget(atWindowPoint: point)
        }
        return editorCodeContextTarget(atWindowPoint: nil)
    }

    public func assistantDefaultContextTarget() -> AssistantDropTarget? {
        guard window != nil else { return nil }
        if isBottomPanelVisible && selectedBottomTab == "tests",
           let failing = testResults.enumerated().first(where: { !$0.element.passed }) {
            return makeTestTarget(index: failing.offset, test: failing.element, highlightRect: testsHost.convert(testsHost.bounds, to: nil))
        }
        return editorCodeContextTarget(atWindowPoint: nil)
    }

    private func previewContextTarget(atWindowPoint point: NSPoint) -> AssistantDropTarget {
        if let preview, let local = canvas.previewPoint(fromWindowPoint: point) {
            let hit = preview.deepestRenderedElement(at: local) { self.sourceMap[$0.node] != nil }
                ?? preview.deepestRenderedElement(at: local) { _ in true }
            if let hit {
                var mapped: Element? = hit
                while let current = mapped, sourceMap[current.node] == nil {
                    mapped = current.parent
                }
                let chosen = mapped ?? hit
                let elementName = tree.label(chosen)
                let rawFrame = preview.renderedFrame(chosen)
                let canvasRect = canvas.convert(canvas.bounds, to: nil)
                let elementRect = rawFrame.isEmpty ? canvasRect : canvas.windowRect(fromPreviewRect: rawFrame).intersection(canvasRect)
                let highlightRect = elementRect.isEmpty ? canvasRect : elementRect
                let range = resolveSourceRange(for: chosen, elementName: elementName)
                let ns = codeView.string as NSString
                var startLine = 0
                var endLine = 0
                var snippet = ""
                var rangeSpec = ""
                if let range, range.lowerBound >= 0, range.upperBound <= ns.length {
                    startLine = codeView.lineIndex.line(forOffset: range.lowerBound)
                    endLine = codeView.lineIndex.line(forOffset: max(range.lowerBound, range.upperBound - 1))
                    snippet = String(ns.substring(with: NSRange(location: range.lowerBound, length: range.count)).prefix(600))
                    rangeSpec = "\(range.lowerBound)..<\(range.upperBound)"
                }
                let lineSuffix = startLine > 0 ? (endLine > startLine ? " L\(startLine)-\(endLine)" : " L\(startLine)") : ""
                let chip = "\(elementName)\(lineSuffix)"
                let key = "loom-preview:\(fileDisplayName):\(chosen.node)"
                var metadata: [String: String] = [
                    "element": elementName,
                    "nodeId": "\(chosen.node)",
                ]
                if !chosen.style.id.isEmpty { metadata["elementId"] = chosen.style.id }
                if startLine > 0 {
                    metadata["lineStart"] = "\(startLine)"
                    metadata["lineEnd"] = "\(endLine)"
                    metadata["sourceRange"] = rangeSpec
                }
                if !snippet.isEmpty { metadata["snippet"] = snippet }
                return target(key, .previewElement, chip: chip, title: "\(title) · \(elementName)", rect: highlightRect, view: preview, metadata: metadata) {
                    $0.buildPreviewElementContext(elementName: elementName, styleID: chosen.style.id.isEmpty ? nil : chosen.style.id, startLine: startLine, endLine: endLine, snippet: snippet)
                }
            }
        }
        let canvasRect = canvas.convert(canvas.bounds, to: nil)
        let key = "loom-preview:\(fileDisplayName)"
        return target(key, .previewElement, chip: "Preview · \(fileDisplayName)", title: "\(title) · Preview", rect: canvasRect, radius: 10, view: canvas) {
            $0.buildEditorContext(dropLine: nil)
        }
    }

    private func testResultContextTarget(atWindowPoint point: NSPoint) -> AssistantDropTarget {
        let loom = testsHost.loomView
        loom.updateNow()
        let local = loom.convert(point, from: nil)
        for (index, test) in testResults.enumerated() {
            if let element = loom.element(id: "tests.row.\(index)") {
                let frame = loom.renderedFrame(element)
                if frame.contains(local) {
                    let rowRect = loom.convert(frame, to: nil)
                    return makeTestTarget(index: index, test: test, highlightRect: rowRect)
                }
            }
        }
        if let failing = testResults.enumerated().first(where: { !$0.element.passed }) {
            let rect: NSRect
            if let element = loom.element(id: "tests.row.\(failing.offset)") {
                rect = loom.convert(loom.renderedFrame(element), to: nil)
            } else {
                rect = testsHost.convert(testsHost.bounds, to: nil)
            }
            return makeTestTarget(index: failing.offset, test: failing.element, highlightRect: rect)
        }
        if let first = testResults.first {
            return makeTestTarget(index: 0, test: first, highlightRect: testsHost.convert(testsHost.bounds, to: nil))
        }
        let rect = testsHost.convert(testsHost.bounds, to: nil)
        return target("loom-tests:\(fileDisplayName)", .testResult, chip: "Tests · \(fileDisplayName)", title: "\(title) · Tests", rect: rect, view: testsHost) {
            $0.buildEditorContext(dropLine: nil)
        }
    }

    private func target(_ id: String, _ zone: AssistantContextZone, chip: String, title name: String, symbol: String? = nil, rect: CGRect, radius: CGFloat = 8,
                        view: LoomHost, metadata: [String: String] = [:], summary: @escaping (LoomEditorView) -> String?) -> AssistantDropTarget {
        AssistantDropTarget(id: id, zone: zone, chipLabel: chip, title: name, symbol: symbol, highlightRectInWindow: rect, cornerRadius: radius, view: view, window: window,
                            conversationKey: "loom-editor:\(title)", metadata: metadata.merging(["document": title, "file": fileDisplayName]) { own, _ in own }) { [weak self] in
            self.flatMap(summary)
        }
    }

    func makeTestTarget(index: Int, test: LoomEditorTestResult, highlightRect: NSRect) -> AssistantDropTarget {
        let chip = test.passed ? "Test · \(test.name)" : "Failed · \(test.name)"
        let key = "loom-test:\(fileDisplayName):\(index):\(test.name)"
        var metadata: [String: String] = [
            "testName": test.name,
            "passed": test.passed ? "true" : "false",
            "location": test.location,
            "error": test.error,
        ]
        if let sourceID = config.sourceID { metadata["sourceId"] = sourceID }
        return target(key, .testResult, chip: chip, title: test.name, symbol: test.passed ? "checkmark.diamond" : "xmark.diamond", rect: highlightRect, view: testsHost, metadata: metadata) {
            $0.buildTestContext(test)
        }
    }

    private func editorCodeContextTarget(atWindowPoint point: NSPoint?) -> AssistantDropTarget {
        let sel = codeView.selectedRange()
        let dropLine: Int?
        if let point {
            let local = codeView.convert(point, from: nil)
            let offset = codeView.characterIndexForInsertion(at: local)
            dropLine = codeView.lineIndex.line(forOffset: offset)
        } else {
            dropLine = nil
        }
        let lineForChip: String
        if sel.length > 0 {
            let start = codeView.lineIndex.line(forOffset: sel.location)
            let end = codeView.lineIndex.line(forOffset: max(sel.location, NSMaxRange(sel) - 1))
            lineForChip = end > start ? "L\(start)-\(end)" : "L\(start)"
        } else if let dropLine {
            lineForChip = "L\(dropLine)"
        } else {
            let ln = codeView.lineIndex.line(forOffset: sel.location)
            lineForChip = "L\(ln)"
        }
        let chip = "\(fileDisplayName) · \(lineForChip)"
        let rect = codeZone.convert(codeZone.bounds, to: nil)
        let key = "loom-editor:\(fileDisplayName):\(lineForChip)"
        var metadata: [String: String] = [
            "trust": config.trust.name,
            "line": lineForChip,
            "diagnosticsCount": "\(diagnostics.count)",
        ]
        if sel.length > 0 {
            metadata["selectionRange"] = "\(sel.location)..<\(NSMaxRange(sel))"
            metadata["selection"] = String(selectedCode.prefix(400))
        }
        return target(key, .editor, chip: chip, title: title, rect: rect, radius: 10, view: codeZone, metadata: metadata) {
            $0.buildEditorContext(dropLine: dropLine)
        }
    }

    private func resolveSourceRange(for element: Element, elementName: String) -> Range<Int>? {
        if let mapped = sourceMap[element.node] {
            return mapped
        }
        let ns = codeView.string as NSString
        guard ns.length > 0 else { return nil }
        var needles: [String] = []
        if !element.style.id.isEmpty {
            needles.append("id: \"\(element.style.id)\"")
            needles.append(".id(\"\(element.style.id)\")")
            needles.append("\"\(element.style.id)\"")
        }
        let trimmedText = element.style.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedText.isEmpty {
            let firstLine = trimmedText.split(separator: "\n", maxSplits: 1).first.map(String.init) ?? trimmedText
            needles.append("\"\(firstLine)\"")
        }
        let trimmedA11y = element.style.accessibilityLabel.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedA11y.isEmpty {
            needles.append("\"\(trimmedA11y)\"")
        }
        let kindToken = elementName.split(whereSeparator: { $0 == " " || $0 == "(" || $0 == "·" }).first.map(String.init) ?? ""
        if !kindToken.isEmpty {
            needles.append("\(kindToken)(")
            needles.append("\(kindToken) {")
        }
        needles.append("view {")
        for needle in needles {
            let found = ns.range(of: needle)
            if found.location != NSNotFound {
                let lineRange = ns.lineRange(for: found)
                return lineRange.location..<(lineRange.location + lineRange.length)
            }
        }
        let firstLine = ns.lineRange(for: NSRange(location: 0, length: 0))
        return firstLine.location..<(firstLine.location + firstLine.length)
    }

    private func buildEditorContext(dropLine: Int?) -> String? {
        guard window != nil else { return nil }
        let sel = codeView.selectedRange()
        let (ln, col) = codeView.lineIndex.lineAndColumn(forOffset: sel.location)
        var lines: [String] = [
            "[Attached Loom developer window — Editor]",
            "Document: \(title) (\(fileDisplayName), trust: \(config.trust.name))",
            "Cursor: Ln \(ln), Col \(col)" + (dropLine.map { " · Drop point: Ln \($0)" } ?? "")
        ]
        if sel.length > 0 {
            lines.append("Selection:\n```loom\n\(String(selectedCode.prefix(1200)))\n```")
        }
        let diags = compileDiagnostics
        if !diags.isEmpty {
            let formatted = diags.prefix(8).map { d in
                "\(d.isError ? "error" : "warning") \(d.line):\(d.column) — \(d.message)"
            }.joined(separator: "\n")
            lines.append("Diagnostics:\n\(formatted)")
        }
        lines.append("Current source:\n```loom\n\(String(source.prefix(4000)))\n```")
        return lines.joined(separator: "\n")
    }

    private func buildPreviewElementContext(elementName: String, styleID: String?, startLine: Int, endLine: Int, snippet: String) -> String? {
        guard window != nil else { return nil }
        var lines: [String] = [
            "[Attached Loom developer window — Preview element]",
            "Document: \(title) (\(fileDisplayName))",
            "Element: \(elementName)" + (styleID.map { " (id: \($0))" } ?? "")
        ]
        if startLine > 0 {
            lines.append("Source range: lines \(startLine)-\(endLine)")
        }
        if !snippet.isEmpty {
            lines.append("Element source:\n```loom\n\(snippet)\n```")
        }
        return joined(lines)
    }

    private func joined(_ lines: [String]) -> String {
        let messages = compileDiagnostics.prefix(4).map(\.message)
        return (messages.isEmpty ? lines : lines + ["Diagnostics: \(messages.joined(separator: "; "))"]).joined(separator: "\n")
    }

    private func buildTestContext(_ test: LoomEditorTestResult) -> String? {
        guard window != nil else { return nil }
        var lines: [String] = [
            "[Attached Loom developer window — Test result]",
            "Document: \(title) (\(fileDisplayName))",
            "Test: \(test.name) (\(test.passed ? "PASSED" : "FAILED"))",
        ]
        if !test.location.isEmpty {
            lines.append("Location: \(test.location)")
        }
        if !test.error.isEmpty {
            lines.append("Failure log:\n\(test.error)")
        }
        return joined(lines)
    }
}

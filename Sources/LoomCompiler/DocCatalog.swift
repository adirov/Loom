import Foundation
import LoomCore

enum LoomTokenScan {
    struct ScannedParameter {
        let doc: LoomParameterDoc, range: NSRange
    }

    static func tokenRange(_ token: Token) -> NSRange {
        NSRange(location: token.loc.offset, length: max(1, token.end - token.loc.offset))
    }

    static func trimmedSlice(in ns: NSString, start: Int, end: Int) -> String? {
        guard end > start, end <= ns.length else { return nil }
        let trimmed = ns.substring(with: NSRange(location: start, length: end - start)).trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty ? nil : trimmed
    }

    static func readType(in tokens: [Token], from startIndex: Int, source ns: NSString) -> (type: String?, nextIndex: Int) {
        var idx = startIndex
        guard idx < tokens.count else { return (nil, idx) }
        let startOff = tokens[idx].loc.offset
        var bracketDepth = 0
        var endOff = startOff
        while idx < tokens.count {
            switch tokens[idx].kind {
            case .symbol("["):
                bracketDepth += 1
                endOff = tokens[idx].end
                idx += 1
            case .symbol("]") where bracketDepth > 0:
                bracketDepth -= 1
                endOff = tokens[idx].end
                idx += 1
                if bracketDepth == 0 {
                    if idx < tokens.count, tokens[idx].kind == .symbol("?") {
                        endOff = tokens[idx].end
                        idx += 1
                    }
                    return (trimmedSlice(in: ns, start: startOff, end: endOff), idx)
                }
            case .symbol("?") where bracketDepth > 0, .symbol(":") where bracketDepth > 0:
                endOff = tokens[idx].end
                idx += 1
            case .ident:
                endOff = tokens[idx].end
                idx += 1
                if idx + 1 < tokens.count, tokens[idx].kind == .symbol("."), case .ident = tokens[idx + 1].kind {
                    endOff = tokens[idx + 1].end
                    idx += 2
                }
                if bracketDepth == 0 {
                    if idx < tokens.count, tokens[idx].kind == .symbol("?") {
                        endOff = tokens[idx].end
                        idx += 1
                    }
                    return (trimmedSlice(in: ns, start: startOff, end: endOff), idx)
                }
            default: return (trimmedSlice(in: ns, start: startOff, end: endOff), idx)
            }
        }
        return (trimmedSlice(in: ns, start: startOff, end: endOff), idx)
    }

    static func readDefaultValue(in tokens: [Token], from index: Int, source ns: NSString) -> (value: String?, nextIndex: Int) {
        var j = index
        let start = j < tokens.count ? tokens[j].loc.offset : 0
        var depth = 0
        var end = start
        while j < tokens.count {
            let kind = tokens[j].kind
            if kind == .symbol("(") || kind == .symbol("[") || kind == .symbol("{") {
                depth += 1
            } else if kind == .symbol(")") || kind == .symbol("]") || kind == .symbol("}") {
                if depth == 0 { break }
                depth -= 1
            } else if depth == 0 && kind == .symbol(",") {
                break
            }
            end = tokens[j].end
            j += 1
        }
        return (trimmedSlice(in: ns, start: start, end: end), j)
    }

    static func readParameters(in tokens: [Token], from index: Int, source ns: NSString, allowsDefaults: Bool) -> (parameters: [ScannedParameter], nextIndex: Int) {
        guard index < tokens.count, tokens[index].kind == .symbol("(") else { return ([], index) }
        var j = index + 1
        var parameters: [ScannedParameter] = []
        while j < tokens.count, tokens[j].kind != .symbol(")") {
            if case let .ident(name) = tokens[j].kind {
                let range = tokenRange(tokens[j])
                j += 1
                var type: String?
                if j < tokens.count, tokens[j].kind == .symbol(":") {
                    let (parsed, nextJ) = readType(in: tokens, from: j + 1, source: ns)
                    type = parsed
                    j = nextJ
                }
                var defaultValue: String?
                if allowsDefaults, j < tokens.count, tokens[j].kind == .symbol("=") {
                    let (parsed, nextJ) = readDefaultValue(in: tokens, from: j + 1, source: ns)
                    defaultValue = parsed
                    j = nextJ
                }
                let doc = LoomParameterDoc(name: name, type: type, defaultValue: defaultValue, optional: defaultValue != nil)
                parameters.append(ScannedParameter(doc: doc, range: range))
                if j < tokens.count, tokens[j].kind == .symbol(",") {
                    j += 1
                }
            } else {
                j += 1
            }
        }
        if j < tokens.count, tokens[j].kind == .symbol(")") {
            j += 1
        }
        return (parameters, j)
    }
}

public enum LoomDocCatalog {
    struct PageDocs {
        var views: [String: String] = [:]
        var modifiers: [String: String] = [:]
        var locations: [String: (topic: String, section: String)] = [:]
    }

    static let pageDocs: PageDocs = parsePages(LoomDocs.symbolPages.map { ($0, LoomDocs.page($0) ?? "") })
    static var languageViewDocs: [String: String] { pageDocs.views }
    static var languageModifierDocs: [String: String] { pageDocs.modifiers }
    private static let preludeDocsLock = NSLock()
    private static var preludeDocsCache: (source: String, table: [String: String])?

    private static func preludeDocs(_ source: String) -> [String: String] {
        preludeDocsLock.lock()
        defer { preludeDocsLock.unlock() }
        if let cache = preludeDocsCache, LoomCompiler.identicalSource(cache.source, source) { return cache.table }
        let table = parsePreludeTable(source)
        preludeDocsCache = (source, table)
        return table
    }

    public static func oneLineSummary(_ text: String, maxLength: Int = 140) -> String {
        let cleaned = text
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "<br>", with: " ")
            .replacingOccurrences(of: "`", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return "" }
        var sentence = cleaned
        if let range = cleaned.range(of: ". ") {
            let prefix = String(cleaned[..<range.lowerBound])
            if prefix.count >= 16 { sentence = prefix + "." }
        }
        if sentence.count <= maxLength { return sentence }
        let idx = sentence.index(sentence.startIndex, offsetBy: maxLength - 1)
        return String(sentence[..<idx]).trimmingCharacters(in: .whitespaces) + "…"
    }

    public static func extractPermission(from function: LoomFunction) -> String? {
        if let permission = function.permission, !permission.isEmpty { return permission }
        guard let marker = function.summary.range(of: "Permission ") else { return nil }
        let rest = function.summary[marker.upperBound...]
        let token = rest.prefix { $0 != " " && $0 != "," && $0 != ";" && $0 != "\n" }
        let trimmed = token.hasSuffix(".") ? String(token.dropLast()) : String(token)
        return trimmed.isEmpty ? nil : trimmed
    }

    public static func extractReturnType(from function: LoomFunction) -> String? {
        if let returnType = function.returnType, !returnType.isEmpty { return returnType }
        let summary = function.summary
        for prefix in ["One result. ", "Live results. ", "One local result. "] {
            if summary.hasPrefix(prefix) {
                let rest = summary.dropFirst(prefix.count)
                if let end = rest.range(of: ". Permission ") {
                    let value = String(rest[..<end.lowerBound]).trimmingCharacters(in: .whitespaces)
                    if !value.isEmpty { return value }
                }
                if let dot = rest.firstIndex(of: ".") {
                    let value = String(rest[..<dot]).trimmingCharacters(in: .whitespaces)
                    if !value.isEmpty { return value }
                }
            }
        }
        return nil
    }

    public static func entry(for function: LoomFunction, library: LoomLibrary, recordShapes: [LoomCompletionHints.RecordShape] = []) -> LoomDocEntry {
        let short = function.name.hasPrefix(library.name + ".") ? String(function.name.dropFirst(library.name.count + 1)) : function.name
        let parts = short.split(separator: ".").map(String.init)
        let leaf = parts.last ?? short
        let group = parts.count > 1 ? parts.dropLast().joined(separator: ".") : nil
        let category = group.map { "\(library.name) · \($0)" } ?? library.name
        let kind: LoomDocEntry.Kind
        switch function.kind {
        case .pure: kind = .pure
        case .action: kind = .action
        case .source: kind = .source
        case .async: kind = .async
        }
        let permission = extractPermission(from: function)
        let returnType = extractReturnType(from: function)
        let returnShape = LoomCompletionHints.recordShape(for: returnType, in: recordShapes)
        let requiredCount = function.parameters.count - function.optional
        let params: [LoomParameterDoc] = function.parameters.enumerated().map { index, name in
            let type = index < function.parameterTypes.count ? function.parameterTypes[index] : nil
            return LoomParameterDoc(name: name, type: type, optional: index >= requiredCount)
        }
        let paramSig = params.map(\.displayLabel).joined(separator: ", ")
        var sig = "\(function.name)(\(paramSig))"
        if let returnType, !returnType.isEmpty { sig += " -> \(returnType)" }
        let example: String
        if let explicit = function.example, !explicit.isEmpty {
            example = explicit
        } else {
            let callArgs = params.filter { !$0.optional }.map(\.name).joined(separator: ", ")
            switch function.kind {
            case .source: example = "state \(leaf) = nil from \(function.name)(\(callArgs))"
            case .async: example = "let result = await \(function.name)(\(callArgs))"
            case .action: example = "\(function.name)(\(callArgs))"
            case .pure: example = "let value = \(function.name)(\(callArgs))"
            }
        }
        let oneLine = oneLineSummary(function.summary.isEmpty ? library.summary : function.summary)
        let fullDetail = function.summary.isEmpty ? library.summary : function.summary
        let insertArgs = function.parameters.isEmpty ? "()" : "(" + function.parameters.prefix(requiredCount == 0 ? 0 : requiredCount).map { "\($0): " }.joined(separator: ", ") + ")"
        let insertName = function.name + (function.parameters.isEmpty ? "()" : insertArgs)
        return LoomDocEntry(
            name: leaf,
            qualifiedName: function.name,
            category: category,
            kind: kind,
            signature: sig,
            parameters: params,
            returnType: returnType,
            returnShape: returnShape,
            access: function.access,
            permission: permission,
            summary: oneLine,
            detail: fullDetail,
            example: example,
            insertTemplate: insertName,
            sourceLocation: .library(name: library.name, function: function.name)
        )
    }

    public static func libraryEntry(_ library: LoomLibrary) -> LoomDocEntry {
        let minAccess = library.functions.map(\.access).min() ?? .public
        let kinds = Dictionary(grouping: library.functions, by: \.kind)
        var counts: [String] = []
        if let n = kinds[.source]?.count, n > 0 { counts.append("\(n) source\(n == 1 ? "" : "s")") }
        if let n = kinds[.action]?.count, n > 0 { counts.append("\(n) action\(n == 1 ? "" : "s")") }
        if let n = kinds[.pure]?.count, n > 0 { counts.append("\(n) pure") }
        if let n = kinds[.async]?.count, n > 0 { counts.append("\(n) async") }
        let suffix = counts.isEmpty ? "" : " (\(counts.joined(separator: ", ")))"
        let full = library.summary + (suffix.isEmpty ? "" : "\n\nIncludes \(counts.joined(separator: ", ")).")
        return LoomDocEntry(
            name: library.name,
            qualifiedName: library.name,
            category: "Libraries",
            kind: .library,
            signature: "import \(library.name)",
            access: minAccess,
            summary: oneLineSummary(library.summary) + suffix,
            detail: full,
            example: "import \(library.name)",
            insertTemplate: library.name,
            sourceLocation: .library(name: library.name, function: nil)
        )
    }

    struct Prelude: Equatable {
        let source, host, docs: String

        init(_ source: String) {
            let profile = LoomHostProfile.current
            self.source = source
            host = profile.name
            docs = profile.preludeDocs ?? ""
        }

        static func == (lhs: Self, rhs: Self) -> Bool {
            LoomCompletion.identical(lhs.source, rhs.source)
                && LoomCompletion.identical(lhs.host, rhs.host)
                && LoomCompletion.identical(lhs.docs, rhs.docs)
        }
    }

    public static func preludeEntries(from prelude: String) -> [LoomDocEntry] {
        preludeEntries(Prelude(prelude))
    }

    static func preludeEntries(_ input: Prelude) -> [LoomDocEntry] {
        let prelude = input.source
        let docs = preludeDocs(input.docs)
        var lexer = Lexer(prelude)
        let tokens = (try? lexer.tokens()) ?? lexer.produced
        let ns = prelude as NSString
        var out: [LoomDocEntry] = []
        var i = 0
        while i + 1 < tokens.count {
            if tokens[i].kind == .ident("component"), case let .ident(name) = tokens[i + 1].kind {
                let startOffset = tokens[i].loc.offset
                let (scanned, afterParams) = LoomTokenScan.readParameters(in: tokens, from: i + 2, source: ns, allowsDefaults: true)
                let params = scanned.map(\.doc)
                var j = afterParams
                var bodyEnd = j < tokens.count ? tokens[j].end : startOffset
                if j < tokens.count, tokens[j].kind == .symbol("{") {
                    var braceDepth = 1
                    j += 1
                    while j < tokens.count && braceDepth > 0 {
                        if tokens[j].kind == .symbol("{") { braceDepth += 1 }
                        else if tokens[j].kind == .symbol("}") { braceDepth -= 1; bodyEnd = tokens[j].end }
                        j += 1
                    }
                }
                let declRange = NSRange(location: startOffset, length: max(1, min(bodyEnd, ns.length) - startOffset))
                let rawSnippet = declRange.location + declRange.length <= ns.length ? ns.substring(with: declRange) : ""
                let snippetLines = Array(LoomDocText.markdownLines(rawSnippet))
                let snippet = snippetLines.count > 12 ? snippetLines.prefix(12).joined(separator: "\n") + "\n    …" : rawSnippet
                let docBody = docs[name] ?? "\(input.host) prelude component."
                let paramSig = params.map(\.displayLabel).joined(separator: ", ")
                let signature = "\(name)(\(paramSig))"
                let insertArgs = params.map { "\($0.name): " }.joined(separator: ", ")
                let insert = params.isEmpty ? "\(name)()" : "\(name)(\(insertArgs))"
                let requiredArgs = params.filter { !$0.optional }.map { "\($0.name): …" }.joined(separator: ", ")
                let example = "\(name)(\(requiredArgs))"
                out.append(LoomDocEntry(
                    name: name,
                    qualifiedName: name,
                    category: "Prelude",
                    kind: .component,
                    signature: signature,
                    parameters: params,
                    summary: oneLineSummary(docBody),
                    detail: docBody,
                    example: example,
                    insertTemplate: insert,
                    sourceLocation: .prelude(symbol: name, range: declRange, snippet: snippet)
                ))
                i = max(i + 1, j)
                continue
            }
            i += 1
        }
        return out
    }

    private struct Entry: Decodable {
        struct Parameter: Decodable {
            let name, label: String
            let type, `default`, summary: String?

            var doc: LoomParameterDoc {
                LoomParameterDoc(name: name, type: type, defaultValue: `default`,
                                 optional: `default` != nil || label.hasPrefix(name + "?"), summary: summary)
            }
        }

        let name, badge, signature, category, summary, insert: String
        let detail, example, returnType, trust, topic, section: String?
        let parameters: [Parameter]

        func doc(_ kind: LoomDocEntry.Kind) -> LoomDocEntry {
            let qualified = kind == .modifier ? "." + name : name
            let location: LoomDocSource?
            let body: String?
            switch kind {
            case .view, .modifier:
                body = kind == .view ? languageViewDocs[name] : languageModifierDocs[name]
                location = pageDocs.locations[qualified].map { .languageDoc(topic: $0.topic, section: $0.section) }
                    ?? (kind == .view ? .languageDoc(topic: "views", section: "Index") : .languageDoc(topic: "reference", section: "Properties"))
            case .stdlib:
                body = detail
                location = .languageDoc(topic: "stdlib", section: "Standard library")
            case .timer:
                body = detail
                location = .languageDoc(topic: "state", section: "Timers")
            case .type:
                body = detail
                location = .languageDoc(topic: "language", section: "Typed records and enums")
            default:
                body = detail
                if let topic, let section { location = .languageDoc(topic: topic, section: section) }
                else { location = nil }
            }
            return LoomDocEntry(name: name, qualifiedName: qualified, category: category, kind: kind, signature: signature,
                                parameters: parameters.map(\.doc), returnType: returnType, access: trust == "public" ? .public : nil,
                                summary: summary, detail: body, example: example, insertTemplate: insert, sourceLocation: location)
        }
    }

    private static let entries: [LoomDocEntry.Kind: [LoomDocEntry]] = {
        do {
            let reply = try CompilerReply.request(["operation": "catalog", "source": ""])
            guard let bytes = reply.document else { return [:] }
            let decoder = JSONDecoder()
            let docs = try bytes.split(separator: 10).map { line -> LoomDocEntry in
                let entry = try decoder.decode(Entry.self, from: line)
                guard let kind = LoomDocEntry.Kind(rawValue: entry.badge) else { throw CocoaError(.coderReadCorrupt) }
                return entry.doc(kind)
            }
            return Dictionary(grouping: docs, by: \.kind)
        } catch {
            assertionFailure("Invalid bundled Loom documentation \(error)")
            return [:]
        }
    }()

    public static let viewEntries = entries[.view] ?? []
    public static let modifierEntries = entries[.modifier] ?? []
    public static let stdlibEntries = entries[.stdlib] ?? []
    public static let timerEntries = entries[.timer] ?? []
    public static let builtinTypeEntries = entries[.type] ?? []
    public static let keywordEntries = entries[.keyword] ?? []

    public static let cancelTimerEntry = LoomDocEntry(
        name: "cancel",
        qualifiedName: "TimerHandle.cancel",
        category: "Timers",
        kind: .action,
        signature: "handle.cancel()",
        access: .public,
        summary: "Cancels a scheduled after, every, debounce, or throttle timer handle.",
        detail: "Stops the timer referenced by handle if still pending or repeating. Safe to call on nil or already-finished handles.",
        example: "clock.cancel()",
        insertTemplate: "cancel()",
        sourceLocation: .languageDoc(topic: "state", section: "Timers")
    )

    static func parsePages(_ pages: [(topic: String, markdown: String)]) -> PageDocs {
        var docs = PageDocs()
        let views = Set(LoomSyntax.views)
        for (topic, markdown) in pages {
            for section in LoomDocs.sections(topic, markdown: markdown) where section.level == 3 {
                for name in section.names {
                    if views.contains(name) {
                        guard docs.views[name] == nil else { continue }
                        docs.views[name] = hoverText(section.lines, dropSignature: true)
                        docs.locations[name] = (topic, section.heading)
                    } else if name.first?.isLowercase == true, docs.modifiers[name] == nil {
                        docs.modifiers[name] = hoverText(section.lines, dropSignature: false)
                        docs.locations["." + name] = (topic, section.heading)
                    }
                }
            }
            var heading = ""
            for line in LoomDocText.markdownLines(markdown) {
                if line.hasPrefix("#") { heading = line.drop { $0 == "#" }.trimmingCharacters(in: .whitespaces) }
                guard line.hasPrefix("- `") else { continue }
                let body = String(line.dropFirst(2))
                for name in scanBacktickNames(body.prefix(120), stripDot: true, stopAtColon: true, limit: 4) where docs.modifiers[name] == nil {
                    docs.modifiers[name] = body
                    docs.locations["." + name] = (topic, heading)
                }
            }
        }
        return docs
    }

    static func hoverText(_ lines: [String], dropSignature: Bool) -> String {
        var paragraphs: [String] = []
        var current: [String] = []
        func flush() { if !current.isEmpty { paragraphs.append(current.joined(separator: " ")); current = [] } }
        var fence = false
        for line in lines {
            if line.hasPrefix("```") { fence.toggle(); flush(); continue }
            if fence || line.hasPrefix("    ") { continue }
            if line.trimmingCharacters(in: .whitespaces).isEmpty { flush(); continue }
            if line.hasPrefix("- ") || line.hasPrefix("|") { flush() }
            current.append(line.trimmingCharacters(in: .whitespaces))
        }
        flush()
        if dropSignature, let first = paragraphs.first, first.hasPrefix("`") { paragraphs.removeFirst() }
        if dropSignature { paragraphs.removeAll { $0.hasPrefix("Also written ") } }
        return paragraphs.joined(separator: "\n")
    }

    static func parsePreludeTable(_ markdown: String) -> [String: String] {
        var result: [String: String] = [:]
        for line in LoomDocText.markdownLines(markdown) where line.hasPrefix("| `") {
            let cols = splitTableRow(line)
            guard cols.count >= 3 else { continue }
            let names = scanBacktickNames(cols[1][...])
            let desc = cols[2].replacingOccurrences(of: "<br>", with: "\n")
            for name in names where result[name] == nil {
                result[name] = desc
            }
        }
        return result
    }

    static func splitTableRow(_ line: String) -> [String] {
        var cells: [String] = []
        var current = ""
        var i = line.startIndex
        var codeTicks = 0
        while i < line.endIndex {
            let ch = line[i]
            if ch == "`" {
                var j = i
                var ticks = 0
                while j < line.endIndex && line[j] == "`" {
                    ticks += 1
                    j = line.index(after: j)
                }
                if codeTicks == 0 {
                    var scan = j
                    var hasClose = false
                    while scan < line.endIndex {
                        if line[scan] == "`" {
                            var end = scan
                            var count = 0
                            while end < line.endIndex && line[end] == "`" {
                                count += 1
                                end = line.index(after: end)
                            }
                            if count == ticks { hasClose = true; break }
                            scan = end
                        } else {
                            scan = line.index(after: scan)
                        }
                    }
                    if hasClose { codeTicks = ticks }
                } else if ticks == codeTicks {
                    codeTicks = 0
                }
                current.append(contentsOf: line[i..<j])
                i = j
                continue
            }
            if codeTicks == 0 && ch == "\\" {
                let next = line.index(after: i)
                if next < line.endIndex && line[next] == "|" {
                    current.append("|")
                    i = line.index(after: next)
                    continue
                }
            }
            if codeTicks == 0 && ch == "|" {
                cells.append(current.trimmingCharacters(in: .whitespaces))
                current.removeAll(keepingCapacity: true)
                i = line.index(after: i)
                continue
            }
            current.append(ch)
            i = line.index(after: i)
        }
        cells.append(current.trimmingCharacters(in: .whitespaces))
        return cells
    }

    private static func scanBacktickNames(_ text: Substring, stripDot: Bool = false, stopAtColon: Bool = false, limit: Int = .max) -> [String] {
        var out: [String] = []
        var i = text.startIndex
        while i < text.endIndex && out.count < limit {
            if text[i] == "`" {
                let start = text.index(after: i)
                if let end = text[start...].firstIndex(of: "`") {
                    var inner = text[start..<end]
                    if stripDot, inner.hasPrefix(".") { inner.removeFirst() }
                    let ident = String(inner.prefix { $0.isLetter || $0.isNumber || $0 == "_" })
                    if !ident.isEmpty, !stripDot || ident.first?.isLowercase == true {
                        out.append(ident)
                    }
                    i = text.index(after: end)
                    continue
                }
            }
            if stopAtColon && text[i] == ":" && !out.isEmpty { break }
            i = text.index(after: i)
        }
        return out
    }
}

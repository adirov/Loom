import Foundation
import LoomCompiler
import LoomCore

func unhex(_ text: Substring) -> String {
    if text == "-" { return "" }
    var bytes = [UInt8]()
    var index = text.startIndex
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        bytes.append(UInt8(text[index..<next], radix: 16)!)
        index = next
    }
    return String(decoding: bytes, as: UTF8.self)
}

func hex(_ text: String) -> String { text.isEmpty ? "-" : text.utf8.map { String(format: "%02x", $0) }.joined() }
func bits(_ x: Double) -> String { String(format: "%016llx", x.bitPattern) }
func double(_ bits: Substring) -> Double { Double(bitPattern: UInt64(bits, radix: 16)!) }

func canonical(_ value: Value) -> String {
    switch value {
    case .null: return "N"
    case let .bool(b): return b ? "B1" : "B0"
    case let .int(i): return "I\(i)"
    case let .double(d): return "D" + bits(d)
    case let .string(s): return "S" + hex(s)
    case let .list(items): return "L[" + items.map(canonical).joined(separator: ",") + "]"
    case let .record(record): return "R{" + record.keys.sorted().map { hex($0) + ":" + canonical(record[$0]!) }.joined(separator: ",") + "}"
    case .spans: return "?"
    }
}

func value(_ tokens: inout IndexingIterator<[Substring]>) -> Value {
    let token = tokens.next()!
    let body = token.dropFirst()
    switch token.first! {
    case "N": return .null
    case "B": return .bool(body == "1")
    case "I": return .int(Int(body)!)
    case "D": return .double(double(body))
    case "S": return .string(unhex(body))
    case "L": return .list((0..<Int(body)!).map { _ in value(&tokens) })
    default:
        var record = [String: Value]()
        for _ in 0..<Int(body)! {
            let key = unhex(tokens.next()!)
            record[key] = value(&tokens)
        }
        return .record(record)
    }
}

func values(_ text: Substring) -> [Value] {
    var tokens = text.split(separator: ".", omittingEmptySubsequences: false).makeIterator()
    let head = tokens.next()!
    return (0..<Int(head.dropFirst())!).map { _ in value(&tokens) }
}

func color(_ c: EditorDesignPalette.ColorValue) -> String { String(format: "%06x", c.hex) + ":" + bits(c.alpha) }

// MARK: the palette

let palette: [(String, (Bool) -> EditorDesignPalette.ColorValue)] = [
    ("chromeBackground", EditorDesignPalette.chromeBackground), ("sidebarBackground", EditorDesignPalette.sidebarBackground),
    ("editorBackground", EditorDesignPalette.editorBackground), ("gutterBackground", EditorDesignPalette.gutterBackground),
    ("canvasBackground", EditorDesignPalette.canvasBackground), ("surface", EditorDesignPalette.surface),
    ("surfaceStrong", EditorDesignPalette.surfaceStrong), ("card", EditorDesignPalette.card), ("separator", EditorDesignPalette.separator),
    ("accent", EditorDesignPalette.accent), ("listSelection", EditorDesignPalette.listSelection), ("listSelectionText", EditorDesignPalette.listSelectionText),
    ("sectionHeader", EditorDesignPalette.sectionHeader), ("text", EditorDesignPalette.text), ("secondary", EditorDesignPalette.secondary),
    ("muted", EditorDesignPalette.muted), ("currentLine", EditorDesignPalette.currentLine), ("bracketFill", EditorDesignPalette.bracketFill),
    ("bracketBorder", EditorDesignPalette.bracketBorder), ("error", EditorDesignPalette.error), ("warning", EditorDesignPalette.warning),
    ("success", EditorDesignPalette.success),
]

func paletteLine(_ dark: Bool) -> String {
    let chrome = EditorDesignPalette.chromeColors(dark: dark)
    return palette.map { $0.0 + "=" + color($0.1(dark)) }.joined(separator: " ") + " | " + chrome.keys.sorted().map { $0 + "=" + color(chrome[$0]!) }.joined(separator: " ")
}

// MARK: the tree

func buildTree(_ spec: Substring) -> [Element] {
    var nodes: [Element] = []
    var stack: [Element] = []
    for item in spec.split(separator: ";") {
        let f = item.split(separator: "/", omittingEmptySubsequences: false)
        let element = Element(ElementKind(rawValue: String(f[1]))!)
        element.style.id = unhex(f[2])
        element.style.hidden = f[3] == "1"
        element.rendered = f[4] == "1"
        if f[5] != "-" {
            element.isLazy = true
            element.rowCount = Int(f[5])!
        }
        let depth = Int(f[0])!
        stack.removeLast(stack.count - depth)
        stack.last?.add(element)
        stack.append(element)
        nodes.append(element)
    }
    return nodes
}

func treeLine(_ spec: Substring, _ limit: Int, _ detach: Int?) -> String {
    let nodes = buildTree(spec)
    var parts: [String] = []
    let rows = EditorTreeModel.rows(root: nodes[0], limit: limit) { element, index, depth in
        "\(index),\(depth),\(hex(EditorTreeModel.label(element))),\(hex(EditorTreeModel.flags(element)))"
    }
    parts.append(rows.joined(separator: " "))
    parts.append(nodes.map { node in EditorTreeModel.ancestors(of: node).map { hex(EditorTreeModel.label($0)) }.joined(separator: ">") }.joined(separator: " "))
    func retained() -> String {
        nodes.indices.map { i in nodes.indices.map { r in EditorTreeModel.retainedSelection(nodes[i], root: nodes[r]) === nodes[i] ? "1" : "0" }.joined() + (EditorTreeModel.retainedSelection(nil, root: nodes[i]) == nil ? "n" : "?") }.joined(separator: " ")
    }
    parts.append(retained())
    if let detach {
        let node = nodes[detach]
        if let parent = node.parent { parent.children.removeAll { $0 === node } }
        node.parent = nil
        parts.append(retained())
    }
    return parts.joined(separator: " | ")
}

func modelLine(_ ops: Substring) -> String {
    var roots: [Element?] = [Element(.vstack), Element(.vstack), nil]
    var model = EditorTreeModel()
    var out: [String] = []
    for op in ops.split(separator: "/") {
        let f = op.split(separator: ",", omittingEmptySubsequences: false)
        let slot = Int(f[1])!
        switch f[0] {
        case "r":
            var evaluated = false
            let generation = f[2] == "-" ? nil : Int(f[2])!
            let offscreen = f[3] == "1"
            let result = model.reload(root: roots[slot], generation: generation, hasOffscreenRows: { evaluated = true; return offscreen }())
            out.append((result == .cells ? "cells" : "hier") + (evaluated ? "+e" : ""))
        case "i":
            let result = model.initialExpansion(for: roots[slot])
            out.append(result.map { found in "root\(roots.firstIndex { $0 === found } ?? -1)" } ?? "nil")
        default:
            if slot < 2 { roots[slot] = Element(.vstack) }
            out.append("x")
        }
    }
    return out.joined(separator: " ")
}

// MARK: the browser

var browser = LibraryBrowserState()

func entry(_ text: Substring) -> LoomDocEntry {
    let f = text.split(separator: ":", omittingEmptySubsequences: false)
    let parameters = f[7] == "-" ? [] : f[7].split(separator: "+").map { item -> LoomParameterDoc in
        let p = item.split(separator: "~", omittingEmptySubsequences: false)
        return LoomParameterDoc(name: unhex(p[0]), type: p[1] == "-" ? nil : unhex(p[1]), defaultValue: p[2] == "-" ? nil : unhex(p[2]), optional: p[3] == "1")
    }
    let access: LoomAccess? = ["p": .public, "u": .user, "a": .app][String(f[3])]
    return LoomDocEntry(name: unhex(f[0]), qualifiedName: unhex(f[1]), kind: LoomDocEntry.Kind(rawValue: String(f[2]))!, parameters: parameters, returnType: f[8] == "-" ? nil : unhex(f[8]),
                        access: access, permission: f[4] == "-" ? nil : unhex(f[4]), summary: unhex(f[5]), insertTemplate: f[6] == "-" ? nil : unhex(f[6]))
}

func sections(_ text: Substring) -> [LoomBrowserSection] {
    if text == "-" { return [] }
    return text.split(separator: ";").map { item in
        let f = item.split(separator: ".", omittingEmptySubsequences: false)
        let items = f[3] == "-" ? [] : f[3].split(separator: "|").map(entry)
        return LoomBrowserSection(title: unhex(f[0]), libraryName: f[2] == "-" ? nil : unhex(f[2]), imported: f[1] == "1", items: items)
    }
}

func describe(_ outcome: LibraryBrowserState.Outcome) -> String {
    switch outcome {
    case .none: return "none"
    case .changed: return "changed"
    case .close: return "close"
    case let .insert(entry, missingImport): return "insert:\(hex(entry.qualifiedName)):\(entry.kind.rawValue):\(missingImport.map(hex) ?? "~")"
    }
}

func selection(_ pair: (entry: LoomDocEntry, missingImport: String?)?) -> String {
    pair.map { "\(hex($0.entry.qualifiedName)):\($0.entry.kind.rawValue):\($0.missingImport.map(hex) ?? "~")" } ?? "nil"
}

func state() -> String {
    "rows=\(browser.rows.count) rev=\(browser.revision) sel=\(browser.selectedRow) q=\(hex(browser.query)) f=\(browser.filterTab.map(String.init) ?? "nil")"
}

func valueLines(dark: Bool) -> String {
    (browser.listValues(dark: dark) + browser.documentValues(dark: dark)).map { $0.0 + "=" + canonical($0.1) }.joined(separator: " ")
}

func browserLine(_ ops: Substring) -> String {
    browser = LibraryBrowserState()
    LoomCompletion.sections = []
    var out: [String] = []
    for op in ops.split(separator: "/") {
        let f = op.split(separator: ",", omittingEmptySubsequences: false)
        switch f[0] {
        case "L":  // L,searchChanged,pending,resolver,sections
            if f[4] != "=" { LoomCompletion.sections = sections(f[4]) }
            browser.data.moduleResolver = f[3] == "1" ? 1 : nil
            out.append(String(browser.reload(searchChanged: f[1] == "1", sourcePending: f[2] == "1", previousEntry: f[5] == "1" ? browser.selected?.entry : nil)))
        case "H":  // H,event,args,pending,sections
            if f[4] != "=" { LoomCompletion.sections = sections(f[4]) }
            out.append(describe(browser.handle(unhex(f[1]), values(f[2]), sourcePending: f[3] == "1")))
        case "C": out.append(String(browser.clearSearch()))
        case "F": out.append(String(browser.selectFilter(tab: Int(f[1])!)))
        case "S": out.append(String(browser.select(row: Int(f[1])!)))
        case "K": out.append(selection(browser.selection(at: Int(f[1])!)))
        case "I":  // I,row: insertion of the entry of the selection at row, with the selected row
            out.append(selection(browser.selected.flatMap { browser.insertion(requested: $0.entry, selectedRow: Int(f[1])!) }))
        case "N": out.append(browser.findRow(named: unhex(f[1]), kind: f[2] == "-" ? nil : LoomDocEntry.Kind(rawValue: String(f[2]))).map(String.init) ?? "nil")
        case "W":  // W,source,query,filter
            browser.source = unhex(f[1])
            browser.query = unhex(f[2])
            browser.filter = LoomBrowserFilter(rawValue: String(f[3]))!
            out.append("w")
        case "T": out.append(hex(LibraryBrowserState.insertTitle(missingImport: f[1] == "-" ? nil : unhex(f[1]))))
        case "P":  // P,source,location,entry
            out.append(hex(LibraryBrowserState.snippet(for: entry(f[3]), in: unhex(f[1]), at: Int(f[2])!)))
        case "V": out.append(valueLines(dark: f[1] == "1"))
        default: out.append("?")
        }
        out.append("{" + state() + "}")
    }
    out.append(hex(browser.visibleEntryNames.joined(separator: "\n")))
    return out.joined(separator: " ")
}

// MARK: the commands

while let line = readLine() {
    let f = line.split(separator: " ", omittingEmptySubsequences: false)
    switch f[0] {
    case "PAL": print(paletteLine(f[1] == "1"))
    case "PH":
        let c = EditorDesignPalette.parseHex(unhex(f[1]))
        print(c.map { String(format: "%06x", $0.hex) + ":" + bits($0.alpha) } ?? "nil")
    case "FH": print(hex(EditorDesignPalette.formatHex(red: double(f[1]), green: double(f[2]), blue: double(f[3]), alpha: double(f[4]))))
    case "LP": print(hex(values("A1." + f[2])[0].literalPrefix(Int(f[1])!)))
    case "TR": print(treeLine(f[1], Int(f[2])!, f[3] == "-" ? nil : Int(f[3])!))
    case "TM": print(modelLine(f[1]))
    case "LB": print(browserLine(f[1]))
    default: print("?")
    }
}

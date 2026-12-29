import XCTest
import LoomCore
@testable import LoomCompiler

final class CompilerSymbolScanTests: XCTestCase {

    func testHoverAndDefinitionFollowShadowedBindings() throws {
        let source = """
        state title: int = 1
        component Badge(title: string) {
            VStack {
                Text(title + "/before")
                VStack {
                    let title =
                        title + "/initializer"
                    Text(title + "/inside")
                }
                Text(title + "/after")
            }
        }
        VStack {
            Badge(title: "parameter")
            VStack {
                let title = title + 1
                Text(title)
            }
            Text(str(title))
        }
        """
        let symbols = DocumentSymbols.scan(source)
        XCTAssertEqual(symbols.locals.map(\.name), ["title", "title", "title"])
        let text = source as NSString
        let data = LoomCompletionData()
        let identifierLength = "title".utf16.count
        let nestedDeclaration = "title =\n"
        for (reference, declaration, signature) in [
            (#"title + "/before""#, "title: string", "let title: string"),
            (#"title + "/initializer""#, "title: string", "let title: string"),
            (#"title + "/inside""#, nestedDeclaration, "let title"),
            (#"title + "/after""#, "title: string", "let title: string"),
            ("title + 1", "title: int", "state title: int"),
            ("title))", "title: int", "state title: int"),
        ] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data), reference)
            XCTAssertEqual(hover.range, NSRange(location: use, length: identifierLength), reference)
            XCTAssertEqual(hover.doc.signature, signature, reference)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: identifierLength)), reference)
        }
    }

    func testHoverInIncompleteInitializerUsesOuterBinding() throws {
        let source = """
        state title: int = 1
        VStack {
            let title = title +
            ¿
        """
        let text = source as NSString
        let reference = text.range(of: "title +").location
        let declaration = text.range(of: "title: int").location
        let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: LoomCompletionData()))
        XCTAssertEqual(hover.doc.signature, "state title: int")
        XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: "title".utf16.count)))
    }

    func testHoverIgnoresIdentifiersInComponentParameterDefaults() throws {
        let source = """
        state title: int = 1
        component Badge(label: int = max(0, title), suffix) {
            Text(str(title))
        }
        """
        let symbols = DocumentSymbols.scan(source)
        XCTAssertEqual(symbols.locals.map(\.name), ["label", "suffix"])
        let text = source as NSString
        let reference = text.range(of: "title))").location
        let declaration = text.range(of: "title: int").location
        let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: LoomCompletionData()))
        XCTAssertEqual(hover.doc.signature, "state title: int")
        XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: "title".utf16.count)))
    }

    func testHoverInTypeAnnotationUsesTypeWithSameNamedLocal() throws {
        let source = """
        type Row { title: string }
        enum Style { compact, regular }
        state row: Row?
        VStack {
            let Row = 1
            let Style = 2
            let value: Row? = row
            let style: Style? = nil
            Text(str(Row))
        }
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (name, signature) in [("Row", "type Row { title: string }"), ("Style", "enum Style { compact, regular }")] {
            let reference = text.range(of: "\(name)? =", options: .backwards).location
            let declaration = text.range(of: "\(name) {").location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: data))
            XCTAssertEqual(hover.doc.signature, signature)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: name.utf16.count)))
        }
        let valueReference = text.range(of: "Row))").location
        let localDeclaration = text.range(of: "Row =").location
        let valueHover = try XCTUnwrap(LoomCompletion.documentation(source, at: valueReference + 1, data: data))
        XCTAssertEqual(valueHover.doc.signature, "let Row")
        XCTAssertEqual(valueHover.doc.sourceLocation, .document(NSRange(location: localDeclaration, length: "Row".utf16.count)))
    }

    func testHoverAfterAColonInAOneLineComponentUsesTheParameter() throws {
        let source = """
        enum tab { all, unread }
        component Title(tab) { Text(tab == "all" ? "All chats" : tab) }
        """
        let reference = (source as NSString).range(of: "tab)", options: .backwards).location
        let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference, data: LoomCompletionData()))
        XCTAssertEqual(hover.doc.signature, "let tab")
    }

    func testOneLineDeclarationsCompleteLikeWrappedOnes() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        for (header, typed, expected) in [
            ("func toggle(id) {", "selected = contains(selected, id) ? filter(selected, x => x != id) : sel", "selected"),
            ("func money(n) {", #"return "€" + (floor(n) == n ? str(n) : fix"#, "fixed"),
            ("func width(wide: bool) -> int =", "wide ? 1 : ma", "max"),
            ("func size(n) =", #"["width": n, "height": ma"#, "max"),
            ("func route(from, to) =", #"from + " -> " + st"#, "str"),
            ("component Day(n, out) {", #"Text(out ? "" : str(n)).frame(width: ma"#, "max"),
            ("component Chosen {", "for id, i in compact ? [] : sel", "selected"),
            ("component Day(n) {", "let width: int = n > 9 ? 40 : ma", "max"),
            ("component Day(n) {", "let width: in", "int"),
            ("component Day(size: [string: int] =", #"["width": ma"#, "max"),
            ("component Day(n, tint =", "color(.text, opacity: ma", "max"),
        ] {
            func labels(_ separator: String) -> [String] {
                let source = "state selected = []\n" + header + separator + typed
                return LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items.map(\.label)
            }
            XCTAssertTrue(labels(" ").contains(expected), header + " " + typed)
            XCTAssertEqual(labels(" "), labels("\n"), header + " " + typed)
        }
    }

    func testAnnotationsInOneLineDeclarationsOfferTypes() {
        let data = LoomCompletionData()
        for annotation in [
            "func f(a: ", "func f(a: int, b: [string: ", "func f<T, U>(a: T, b: ", "func f(a: int) -> [", "async func f(a) -> ",
            "component C(a: int = max(0, 1), b: ", "component C(a = color(.text, opacity: 1), b: ", #"component C(a = ")", b: ["#,
            "component C(a: int = 1) { let b: ", "component C { let a: int = 1; let b: [string: ", "func f(a: int) { var b: ",
        ] {
            for (before, after) in [("", ""), ("Text(\"Unclosed)\n", " = 1 }\nText(\"Unclosed)")] {
                let start = before + annotation + "st"
                let items = LoomCompletion.complete(start + after, cursor: start.utf16.count, data: data).items
                XCTAssertEqual(items.map(\.label), ["string"], start + after)
            }
        }
    }

    func testHoverFollowsActionVarAfterInitializer() throws {
        let source = """
        state total: int = 1
        on increment() {
            var total = total + 1
            emit("changed", total)
        }
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (reference, declaration) in [("total +", "total: int"), ("total)", "total =")] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data))
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: "total".utf16.count)))
        }
    }

    func testHoverFindsATimerHandleInsideItsOwnBody() throws {
        let source = """
        state ticks = 0
        on start(delay) {
            let ticker = every(1) {
                ticks += 1
                if ticks > 3 { ticker.cancel() }
            }
            let delay = after(delay + 1) { delay.cancel() }
        }
        Text("")
        """
        _ = try LoomCompiler.compile(source)
        let text = source as NSString
        let data = LoomCompletionData()
        for (reference, declaration, name) in [
            ("ticker.cancel()", "ticker = every", "ticker"),
            ("delay + 1", "delay) {", "delay"),
            ("delay.cancel()", "delay = after", "delay"),
        ] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data), reference)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: name.utf16.count)), reference)
        }
    }

    func testHoverFollowsFunctionParametersIntoAnExpressionBody() throws {
        let source = """
        state width: int = 1
        func area(width: int, height: int) = width * height
        func scaled(height: int) -> int = height * width
        Text(str(width))
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (reference, declaration, signature) in [
            ("width * height", "width: int, height", "let width: int"),
            ("height\nfunc", "height: int) = width", "let height: int"),
            ("height * width", "height: int) ->", "let height: int"),
            ("width\nText", "width: int = 1", "state width: int"),
            ("width))", "width: int = 1", "state width: int"),
        ] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data), reference)
            XCTAssertEqual(hover.doc.signature, signature, reference)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: hover.range.length)), reference)
        }
    }

    func testLocalVisibilityAcrossCompletedNestedSiblingAndOpenScopes() throws {
        let source = """
        state entries: [string] = ["A"]
        async func refresh(seed: int) {
            for entry, position in entries {
                let label = str(position)
                emit inside(label)
            }
            emit outside(seed)
        }
        VStack {
            let outer = "A"
            HStack {
                let inner = outer
                Text(insideView)
            }
            Text(afterSibling)
        }
        VStack {
            let unfinished = "B"
            Text(atEnd)
        """
        let symbols = DocumentSymbols.scan(source)
        let text = source as NSString
        func visible(_ marker: String) -> Set<String> {
            Set(symbols.localsInScope(at: text.range(of: marker).location).map(\.name))
        }
        XCTAssertEqual(visible("inside(label)"), ["seed", "entry", "position", "label"])
        XCTAssertEqual(visible("outside(seed)"), ["seed"])
        XCTAssertEqual(visible("insideView"), ["outer", "inner"])
        XCTAssertEqual(visible("afterSibling"), ["outer"])
        XCTAssertEqual(visible("atEnd"), ["unfinished"])
        XCTAssertEqual(try XCTUnwrap(symbols.locals.first { $0.name == "unfinished" }).scopeEnd, text.length)
    }

    func testFunctionParametersAreVisibleOnlyInTheirExpression() {
        let source = """
        import kit from "./kit.loom"
        func area(width: int, height) -> kit.Size = kit.size(width, inExpression)

        func caption(card: kit.Card, limit: int?) -> [kit.Card]? =
            limit > 3 ? card : onTheNextLine
        func open(value) = max(value,
        func next(other) { return afterOpenCall }
        func empty() = withoutParameters
        Text(afterBodies)
        """
        let symbols = DocumentSymbols.scan(source)
        let text = source as NSString
        func visible(at offset: Int) -> [String] {
            symbols.localsInScope(at: offset).map { symbols.localDoc($0).signature }
        }
        let expressionEnd = NSMaxRange(text.range(of: "inExpression)"))
        XCTAssertEqual(visible(at: expressionEnd), ["let width: int", "let height"])
        XCTAssertEqual(visible(at: expressionEnd + 1), [])
        for (marker, signatures) in [
            ("inExpression", ["let width: int", "let height"]), ("onTheNextLine", ["let card: kit.Card", "let limit: int?"]),
            ("afterOpenCall", ["let other"]), ("withoutParameters", []), ("afterBodies", []),
        ] {
            XCTAssertEqual(visible(at: text.range(of: marker).location), signatures, marker)
        }
    }

    func testFunctionParametersAreOfferedWhileTheExpressionIsTyped() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        let typed = [
            ("", "width"), ("wid", "width"), ("width * ", "height"), ("width * hei", "height"), ("max(width, ", "height"), ("shop.cart.size(width, ", "height"),
            ("[width, hei", "height"), ("\"\\(wid", "width"), ("map(range(width), row => row * hei", "height"), ("width > 8 ? width : hei", "height"),
            ("/* 🗺️ */ \"area: \\(hei", "height"),
        ]
        for header in ["func area(width, height) = ", "func area(width, height) =\n    ", "func area(width, height) -> [string: int]? = "] {
            for (code, parameter) in typed {
                for rest in ["", "\n\nfunc twice(value) = value * 2\nText(str(twice(4)))"] {
                    let start = "import shop\n" + header + code
                    let items = LoomCompletion.complete(start + rest, cursor: start.utf16.count, data: data).items
                    XCTAssertEqual(items.first { $0.label == parameter }?.signature, "let \(parameter)", start + rest)
                }
            }
        }
    }

    func testComparingAFunctionParameterOffersTheCasesOfItsEnum() {
        let source = "enum Tab { all, unread }\nfunc isUnread(tab: Tab) = tab == ."
        let items = LoomCompletion.complete(source, cursor: source.utf16.count, data: LoomCompletionData()).items
        XCTAssertEqual(items.map(\.label), ["all", "unread"])
    }

    func testPreludeEntriesScanTypedAndNestedDefaultParameters() {
        let source = """
        component Empty {
            Spacer()
        }

        component Card(
            title: string,
            counts: [string: int] = ["a": 1, "b": (2 + 3)],
            tags: [string]? = [fmt("x", "y"), "z"],
            flag: bool = false
        ) {
            VStack {
                Text(title)
                Text("1")
                Text("2")
                Text("3")
                Text("4")
                Text("5")
                Text("6")
                Text("7")
                Text("8")
                Text("9")
                Text("10")
                Text("11")
            }
        }
        """
        let entries = LoomDocCatalog.preludeEntries(from: source)
        XCTAssertEqual(entries.map(\.name), ["Empty", "Card"])
        XCTAssertTrue(entries[0].parameters.isEmpty)
        XCTAssertEqual(entries[0].signature, "Empty()")
        XCTAssertEqual(entries[0].insertTemplate, "Empty()")

        let params = entries[1].parameters
        XCTAssertEqual(params.count, 4)
        XCTAssertEqual(params[0].name, "title")
        XCTAssertEqual(params[0].type, "string")
        XCTAssertNil(params[0].defaultValue)
        XCTAssertFalse(params[0].optional)

        XCTAssertEqual(params[1].name, "counts")
        XCTAssertEqual(params[1].type, "[string: int]")
        XCTAssertEqual(params[1].defaultValue, "[\"a\": 1, \"b\": (2 + 3)]")
        XCTAssertTrue(params[1].optional)

        XCTAssertEqual(params[2].name, "tags")
        XCTAssertEqual(params[2].type, "[string]?")
        XCTAssertEqual(params[2].defaultValue, "[fmt(\"x\", \"y\"), \"z\"]")
        XCTAssertTrue(params[2].optional)

        XCTAssertEqual(params[3].name, "flag")
        XCTAssertEqual(params[3].type, "bool")
        XCTAssertEqual(params[3].defaultValue, "false")
        XCTAssertTrue(params[3].optional)

        if case let .prelude(symbol, _, snippet)? = entries[1].sourceLocation {
            XCTAssertEqual(symbol, "Card")
            XCTAssertTrue(snippet.hasSuffix("\n    …"))
        } else {
            XCTFail("expected prelude sourceLocation")
        }
    }

    func testDocumentSymbolsScanComponentsFunctionsTypesAndDeepestScope() {
        let source = """
        type Row {
            id: string,
            meta: [string: int]?
        }
        enum Status { idle, busy }
        state items: [Row] = []
        func helper(a: [string], b: int?) -> string {
            return "ok"
        }
        component Badge(label: string, config: [string: any] = ["n": fn(1, 2), "k": [3, 4]], active: bool = true) {
            VStack {
                Text(label).onTap {
                    let tapped = active
                }
            }
        }
        VStack {
            Badge(label: "hi")
        }
        """
        let symbols = DocumentSymbols.scan(source)

        XCTAssertEqual(symbols.types["Row"]?.fields.map(\.0), ["id", "meta"])
        XCTAssertEqual(symbols.types["Row"]?.fields.map(\.1), ["string", "[string: int]?"])
        XCTAssertEqual(symbols.enums["Status"]?.cases, ["idle", "busy"])
        XCTAssertEqual(symbols.functions.map(\.name), ["helper"])
        XCTAssertEqual(symbols.functions[0].params.map(\.type), ["[string]", "int?"])
        XCTAssertEqual(symbols.functions[0].returnType, "string")

        XCTAssertEqual(symbols.components.count, 1)
        let badge = symbols.components[0]
        XCTAssertEqual(badge.name, "Badge")
        XCTAssertEqual(badge.params.count, 3)
        XCTAssertEqual(badge.params[0].name, "label")
        XCTAssertEqual(badge.params[0].type, "string")
        XCTAssertNil(badge.params[0].defaultValue)
        XCTAssertEqual(badge.params[1].name, "config")
        XCTAssertEqual(badge.params[1].type, "[string: any]")
        XCTAssertEqual(badge.params[1].defaultValue, "[\"n\": fn(1, 2), \"k\": [3, 4]]")
        XCTAssertEqual(badge.params[2].name, "active")
        XCTAssertEqual(badge.params[2].type, "bool")
        XCTAssertEqual(badge.params[2].defaultValue, "true")

        let ns = source as NSString
        let actionOffset = ns.range(of: "let tapped").location
        let viewOffset = ns.range(of: "Text(label)").location
        XCTAssertEqual(symbols.scope(at: actionOffset), .action)
        XCTAssertEqual(symbols.scope(at: viewOffset), .view)
        XCTAssertEqual(symbols.scope(at: 0), .topLevel)

        let nestedScopes = """
        state x: string
        state y from store.
        VStack {
            Text {
                Span("hi")
            }
            Scene3D {
                Box()
            }
        }
        """
        let nestedSymbols = DocumentSymbols.scan(nestedScopes)
        let nestedNS = nestedScopes as NSString
        XCTAssertEqual(nestedSymbols.scope(at: nestedNS.range(of: "string").location + 3), .typeAnnotation)
        XCTAssertEqual(nestedSymbols.scope(at: nestedNS.range(of: "store.").location + 6), .source)
        XCTAssertEqual(nestedSymbols.scope(at: nestedNS.range(of: "Span").location), .textSpans)
        XCTAssertEqual(nestedSymbols.scope(at: nestedNS.range(of: "Box").location), .scene3D)
    }

    func testCompletionOffersGenericFunctions() {
        let source = "func identity<T>(value: T) -> T = value\nText(iden)"
        let cursor = (source as NSString).range(of: "iden)").location + 4
        let items = LoomCompletion.complete(source, cursor: cursor, data: LoomCompletionData()).items
        XCTAssertEqual(items.first { $0.label == "identity" }?.signature, "func identity(value: T) -> T")
    }

    func testFunctionBodiesCompleteLikeEventHandlers() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        func labels(in declaration: String, typing text: String) -> [String] {
            let start = "import scroll\nimport time\nstate unread = 3\n\(declaration) {\n    unread = 0\n    \(text)"
            let source = start + "\n}\nVStack { Text(str(unread)) }"
            return LoomCompletion.complete(source, cursor: start.utf16.count, data: data).items.map(\.label).filter { $0 != "jumpToBottom" }
        }
        let handler = "on jumpToBottom()"
        XCTAssertEqual(labels(in: handler, typing: "scroll.to"), ["to", "toOffset"])
        XCTAssertEqual(labels(in: handler, typing: "await time."), ["sleep"])
        let statements = Set(labels(in: handler, typing: ""))
        XCTAssertTrue(statements.isSuperset(of: ["unread", "scroll", "after", "emit", "withAnimation", "return", "if", "for"]))
        XCTAssertTrue(statements.isDisjoint(with: ["VStack", "component", "state", "import"]))
        for declaration in ["func jumpToBottom()", "func jumpToBottom() -> bool", "async func jumpToBottom()"] {
            for text in ["", "e", "scroll.", "scroll.to", "unread.", "await ", "await time.", "if unread > 0 { scroll."] {
                XCTAssertEqual(labels(in: declaration, typing: text), labels(in: handler, typing: text), "\(declaration) { \(text)")
            }
        }
    }

    func testFunctionBelowAnUnclosedBlockKeepsParametersAndActions() {
        let start = "VStack {\n    Text(\"Chat\")\nfunc open(chat) {\n    "
        let labels = LoomCompletion.complete(start + "\n}", cursor: start.utf16.count, data: LoomCompletionData()).items.map(\.label)
        XCTAssertEqual(labels.first, "chat")
        XCTAssertTrue(labels.contains("emit"))
        XCTAssertFalse(labels.contains("VStack"))
    }

    func testHoverFindsParametersOfFunctionsWithReturnTypes() throws {
        let source = """
        import kit from "./kit.loom"
        func join(first: string, last: kit.Name?) -> kit.Name {
            return kit.name(first + " ", last)
        }
        """
        let text = source as NSString
        for (reference, declaration, signature) in [("first +", "first:", "let first: string"), ("last)", "last:", "let last: kit.Name?")] {
            let use = text.range(of: reference).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use, data: LoomCompletionData()))
            XCTAssertEqual(hover.doc.signature, signature)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: text.range(of: declaration).location, length: hover.range.length)))
        }
    }

    func testActionsSuggestFunctionsAndConstantsOfModules() {
        let modules: LoomModuleResolver = { path, _ in
            LoomModuleSource(id: path, text: "component Tile { Text(1) }\nlet longest = 3\nfunc shorten(text) = slice(text, 0, longest)")
        }
        var data = LoomCompletionData()
        data.moduleResolver = modules
        for declaration in ["on rename(text)", "func rename(text)"] {
            let start = "import kit from \"./kit.loom\"\nimport \"./parts.loom\"\nstate title = \"\"\n\(declaration) {\n    title = "
            let source = start + "shorten(text) + kit.shorten(text) + str(longest)\n}\nText(title)"
            XCTAssertNoThrow(try LoomCompiler.compile(source, modules: modules), declaration)
            let labels = Set(LoomCompletion.complete(source, cursor: start.utf16.count, data: data).items.map(\.label))
            XCTAssertTrue(labels.isSuperset(of: ["kit", "shorten", "longest"]), declaration)
            XCTAssertFalse(labels.contains("Tile"), declaration)
        }
    }

    func testIncrementalCompletionTokensMatchFreshLexingThroughEdits() throws {
        let editedTails = [
            "    Text(val)\n}",
            "    Text(value)\n}",
            "    Text(value)",
            "    Text(value)\n}\n",
            "    Text(\"Café\")\n}",
            "    Text(\"Cafe\u{301}\")\n}",
            "    Text(\"Café 👩🏽‍💻\")\n}",
            "    Text(\"Café \\(value)\")\n}",
            "    Text(\"Café \\(value\")\n}",
            "    Text(\"Café \\(value)\")\n}",
            "    Text(\"\"\"\n    multi\n    line\n    \"\"\")\n}",
            "    Text(\"\"\"\n    multi\n    other\n    \"\"\")\n}",
            "    Text(\"\"\"\n    multi\n    other\n",
            "    /* closed\n    */ Text(value)\n}",
            "    /* open\n",
            "    /* open\n    still a comment\n    */ Text(value)\n}",
            "    Text(20%)\n}",
            "    Text(20% 3)\n}",
            "    Text(20%\n    3)\n}",
            "    Text(20%    3)\n}",
            "    Text(20%\n    3)\n}",
            "    § Text(value)\n}",
            "    Text(value)\n}"
        ]
        let prefix = "state value: string = \"👩🏽‍💻\"\n// change this comment\n" +
            String(repeating: "// an unchanged comment with no token\n", count: 18) + "VStack {\n"
        for lineEnding in ["\n", "\r\n"] {
            var sources = editedTails.map {
                (prefix + $0).replacingOccurrences(of: "\n", with: lineEnding)
            }
            let last = try XCTUnwrap(sources.last)
            let extended = last + lineEnding +
                String(repeating: "// added comment with no token" + lineEnding, count: 18)
            sources.append(extended + "Text(1)")
            sources.append(extended + "Text(2)")
            let editedPrefix = last.replacingOccurrences(of: "change this comment", with: "edited comment")
            sources.append(editedPrefix)
            sources.append(editedPrefix.replacingOccurrences(of: "state value", with: "state item"))
            var previousSource: String?
            var previous: CompletionTokenSnapshot?
            for source in sources {
                let updated = CompletionTokenSnapshot.scan(source, previousSource: previousSource, previous: previous)
                assertFresh(updated, source)
                previous = updated
                previousSource = source
            }
        }
    }

    private func assertFresh(_ updated: CompletionTokenSnapshot, _ source: String) {
        var lexer = Lexer(source)
        let fresh = (try? lexer.tokens()) ?? LoomSyntax.lexerPartial(source)
        let tokens = updated.tokens
        XCTAssertEqual(tokens.count, fresh.count, source)
        for (token, expected) in zip(tokens, fresh) {
            XCTAssertEqual(token.kind, expected.kind, source)
            XCTAssertEqual(token.loc.offset, expected.loc.offset, source)
            XCTAssertEqual(token.loc.line, expected.loc.line, source)
            XCTAssertEqual(token.loc.column, expected.loc.column, source)
            XCTAssertEqual(token.end, expected.end, source)
            XCTAssertEqual(token.contentLine, expected.contentLine, source)
            XCTAssertEqual(token.interpolations.map(\.offset), expected.interpolations.map(\.offset), source)
            XCTAssertEqual(token.interpolations.map(\.line), expected.interpolations.map(\.line), source)
            XCTAssertEqual(token.interpolations.map(\.column), expected.interpolations.map(\.column), source)
        }
    }

    func testIncrementalCompletionTokensMatchFreshLexingThroughRandomEdits() {
        let block = "state name = \"a\"\r\nVStack(spacing: 5%) {\n    Text(\"\\(name) и 👩🏽‍💻\") // note\n    Text(\"\"\"\n  raw\n  \"\"\")\n    /* over\n lines */\n    name.count + 1.5\n}\n"
        let parts = ["a", "name", " ", "\"", "\"\"\"", "/*", "*/", "//", "\\(", ")", "{", "}", "5%", "§", "\n", "\r\n", "\n\n\n", "и", "👩🏽‍💻", "\u{301}", "", "", "", "Text(\"x\")\nlet b = 2\n"]
        var seed: UInt64 = 5
        func roll(_ count: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(seed >> 33) % count
        }
        for _ in 0..<4 {
            var characters = Array(String(repeating: block, count: 12)), source = String(characters)
            var snapshot = CompletionTokenSnapshot.scan(source)
            for step in 0..<250 {
                let at = roll(characters.count + 1), end = min(characters.count, at + (roll(3) == 0 ? roll(roll(12) == 0 ? 600 : 6) : 0))
                characters.replaceSubrange(at..<end, with: parts[roll(parts.count)])
                if step % 40 == 39 { characters = Array(String(repeating: block, count: 12)) }
                let next = String(characters)
                snapshot = CompletionTokenSnapshot.scan(next, previousSource: source, previous: snapshot)
                source = next
                characters = Array(source)
                assertFresh(snapshot, source)
                if testRun?.totalFailureCount ?? 0 > 0 { return XCTFail("step \(step)") }
            }
        }
    }

    func testIncrementalCompletionResultsMatchFreshSymbolScans() {
        let uncached = LoomCompletionData()
        var cached = LoomCompletionData()
        cached.enableDocumentSymbolCaching()
        let markedSources = [
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let pending = value\r\n    Text(§pen)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let pending = value\r\n    Text(pe§n)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n    Text(qu§e)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n}\r\nText(qu§e)",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n\r\nText(qu§e)"
        ]
        for markedSource in markedSources {
            let cursor = (markedSource as NSString).range(of: "§").location
            let source = markedSource.replacingOccurrences(of: "§", with: "")
            let fresh = LoomCompletion.complete(source, cursor: cursor, data: uncached)
            let updated = LoomCompletion.complete(source, cursor: cursor, data: cached)
            XCTAssertEqual(updated.range, fresh.range)
            XCTAssertEqual(updated.items, fresh.items)
        }
    }

    func testTypedMemberResultsStayInSyncWithTheSourceAndPrefix() {
        var cached = LoomCompletionData()
        cached.enableDocumentSymbolCaching()
        let fresh = LoomCompletionData()
        let base = """
        type Address { postalCode: string, phone: string, region: string }
        type Customer { address: Address }
        state customer: Customer = ["address": ["postalCode": "A", "phone": "B", "region": "C"]]
        Text(customer.address.
        """
        for (start, end) in [(base, ")"), (base, ""), (base.replacingOccurrences(of: "postalCode", with: "postcode"), ")"),
                             (base.replacingOccurrences(of: "customer.address", with: "customer[\"address\"]"), ")")] {
            for prefix in ["", "p", "po", "pos", "p", "r"] {
                let source = start + prefix + end
                let cursor = (start + prefix).utf16.count
                let reference = LoomCompletion.complete(source, cursor: cursor, data: fresh)
                let actual = LoomCompletion.complete(source, cursor: cursor, data: cached)
                XCTAssertEqual(actual.range, reference.range)
                XCTAssertEqual(actual.items, reference.items)
                XCTAssertEqual(actual.items.first?.kind, .field)
            }
        }
    }

    func testMemberCompletionKeepsBuiltinDatesWhenOnlyAnnotationsEnableTypeChecking() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        for declaration in ["state seed: int = 0", "let seed: int = 0", "var seed: int = 0",
                            "func read(d: date) = d", "func one() -> int = 1", "func identity<T>(a) = a"] {
            let prefix = declaration + "\nText(dateParse(\"type\").se"
            for suffix in [")", "", ")\nText(\""] {
                let result = LoomCompletion.complete(prefix + suffix, cursor: prefix.utf16.count, data: data)
                XCTAssertEqual(result.items.map(\.label), ["seconds"], declaration)
            }
        }
    }

    func testCompletionOffersEnumCasesWithoutTheirPayloadTypes() {
        let selection = """
        import parts from "./parts.loom"
        type Ticket { title: string }
        enum Selection { empty, date(date), ticket(Ticket?), tile(parts.Tile), notes([string: Ticket]), closed }

        """
        let selectionCases = ["empty", "date", "ticket", "tile", "notes", "closed"]
        for (source, cases) in [
            (selection + "Text(Selection.", selectionCases),
            (selection + "state selection: Selection = .", selectionCases),
            ("enum Tab { all, unread(int, archived }\nText(Tab.", ["all", "unread", "archived"]),
            ("enum Tab { all, unread(int) archived }\nText(Tab.", ["all", "unread", "archived"]),
        ] {
            let completion = LoomCompletion.complete(source, cursor: source.utf16.count, data: LoomCompletionData())
            XCTAssertEqual(completion.items.map(\.label), cases, source)
        }
    }

    func testHoverAndLibraryBrowserListEnumCasesWithoutTheirPayloadTypes() {
        let source = """
        type Ticket { title: string }
        enum Selection { empty, ticket(Ticket) }
        state selection: Selection = Selection.Ticket
        """
        let text = source as NSString
        let data = LoomCompletionData()
        let summary = "Document enum with cases: empty, ticket."
        let name = text.range(of: "Selection =").location
        XCTAssertEqual(LoomCompletion.documentation(source, at: name, data: data)?.doc.summary, summary)
        let browser = LoomCompletion.browserSections(source: source, data: data).flatMap(\.items)
        XCTAssertEqual(browser.first { $0.name == "Selection" }?.summary, summary)
        let payloadType = NSMaxRange(text.range(of: "Selection.Ticket")) - 1
        XCTAssertNotEqual(LoomCompletion.documentation(source, at: payloadType, data: data)?.doc.kind, .enumCase)
    }

    func testMemberProbeRequiresTheSameBytesOffsetAndCompilerInputs() {
        var cached = LoomCompletionData()
        cached.enableDocumentSymbolCaching()
        var calls = 0
        func lookup(_ data: LoomCompletionData, _ probe: String = "Café", _ offset: Int = 0) {
            _ = data.typedMembers(for: probe, at: offset) { _ in
                calls += 1
                return TypeCompletion(fields: [("value", "string")], isEnum: false)
            }
        }
        lookup(cached)
        lookup(cached)
        XCTAssertEqual(calls, 1)
        lookup(cached, "Cafe\u{301}")
        lookup(cached, "Cafe\u{301}", 1)
        lookup(cached)
        XCTAssertEqual(calls, 4)
        var copy = cached
        copy.prelude = "let rate = 3"
        lookup(copy)
        copy.sourceID = "main.loom"
        lookup(copy)
        copy.libraries = []
        lookup(copy)
        copy.trust = .user
        lookup(copy)
        lookup(copy)
        lookup(cached)
        XCTAssertEqual(calls, 8)
    }

    func testMemberProbeRetriesFailedAndResourceDependentLookups() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        var calls = 0
        for expected in [nil, "first", "second"] {
            let result = data.typedMembers(for: "probe", at: 0) { resources in
                calls += 1
                guard let expected else { return nil }
                XCTAssertNil(resources?("icon.svg"))
                return TypeCompletion(fields: [(expected, "string")], isEnum: false)
            }
            XCTAssertEqual(result?.fields.first?.0, expected)
        }
        XCTAssertEqual(calls, 3)
    }

    func testTypedMemberCompletionResolvesAnImportAgainForEachRequest() {
        let start = """
        import parts from "./parts.loom"
        type Item { label: string }
        type Wrapper { item: Item }
        state box: Wrapper = ["item": ["label": "Value"]]
        Text(box.item.
        """
        let range = NSRange(location: start.utf16.count, length: 1)
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        var module = "component Tile { Text(1) }"
        data.moduleResolver = { path, _ in LoomModuleSource(id: path, text: module) }
        XCTAssertEqual(LoomCompletion.typedMembers(start + "l)", replacing: range, data: data)?.map(\.label), ["label"])
        module = "component Tile {"
        XCTAssertNil(LoomCompletion.typedMembers(start + "l)", replacing: range, data: data))
    }

    func testModuleSuggestionsRespectTheFirstImportAndStopAtLexicalErrors() {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        var name = "First"
        data.moduleResolver = { path, _ in
            let component = path == "./one.loom" ? name : "Second"
            return LoomModuleSource(id: path, text: "component \(component) { Text(1) }")
        }
        let line = "import parts from \"./one.loom\"\r\n"
        let next = "import parts from \"./two.loom\"\r\n"
        func labels(_ imports: String) -> [String] {
            let text = imports + "parts."
            return LoomCompletion.complete(text, cursor: text.utf16.count, data: data).items.map(\.label)
        }
        XCTAssertEqual(labels(line + next), ["First"])
        name = "Revised"
        XCTAssertEqual(labels(line + next), ["Revised"])
        XCTAssertEqual(labels(line + "¿\r\n" + next), ["Revised"])
        XCTAssertFalse(labels("¿\r\n" + next).contains("Second"))
        XCTAssertEqual(labels(next), ["Second"])
    }

    func testModuleHelpUsesTheEditedPathAndOnlyCompleteImports() throws {
        let prefix = String(repeating: " ", count: 300) + "\n"
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        data.moduleResolver = { path, _ in
            let field = path == "./one.loom" ? "first" : "second"
            return LoomModuleSource(id: path, text: "func captionFor(\(field): string) -> string = \(field)")
        }
        for (path, field) in [("one", "first"), ("two", "second")] {
            let code = prefix + "import \"./\(path).loom\"\nText(captionFor("
            let cursor = code.utf16.count
            let help = try XCTUnwrap(LoomCompletion.signatureHelp(code, cursor: cursor, data: data))
            XCTAssertEqual(help.parameters.first?.name, field)
            XCTAssertEqual(LoomCompletion.documentation(code, at: cursor - 2, data: data)?.doc, help.doc)
        }
        let broken = prefix + "¿\nimport \"./two.loom\"\nText(captionFor("
        XCTAssertNil(LoomCompletion.signatureHelp(broken, cursor: broken.utf16.count, data: data))
        XCTAssertNil(LoomCompletion.documentation(broken, at: broken.utf16.count - 2, data: data))
    }

    func testTypeValidationAndModuleRemappingPinRecordEnumAndImportSemantics() throws {
        let validSource = """
        type Card {
            title: string,
            subtitle: string?
        }
        enum Kind { plain, accent }
        state kind: Kind = Kind.plain
        state card: Card = ["title": "Hello"]
        VStack {
            Text(card.title)
        }
        """
        _ = try LoomCompiler.compile(validSource, trust: .app)

        let missingField = """
        type Card {
            title: string,
            count: int
        }
        state card: Card = ["title": "Hello"]
        VStack { Text(card.title) }
        """
        XCTAssertThrowsError(try LoomCompiler.compile(missingField, trust: .app)) { error in
            XCTAssertTrue("\(error)".contains("missing field count"))
        }

        let unknownField = """
        type Card { title: string }
        state card: Card = ["title": "Hello", "extra": 1]
        VStack { Text(card.title) }
        """
        XCTAssertThrowsError(try LoomCompiler.compile(unknownField, trust: .app)) { error in
            XCTAssertTrue("\(error)".contains("unknown field extra"))
        }

        let unknownEnumCase = """
        enum Kind { plain, accent }
        state kind: Kind = Kind.missing
        VStack { Text("x") }
        """
        XCTAssertThrowsError(try LoomCompiler.compile(unknownEnumCase, trust: .app)) { error in
            XCTAssertTrue("\(error)".contains("unknown case missing"))
        }

        let moduleSource = """
        type Box { label: string }
        let defaultLabel: string = "FromModule"
        func formatLabel(box: Box) -> string {
            return box.label
        }
        component Pill(box: Box) {
            Text(formatLabel(box))
        }
        """
        let mainSource = """
        import m from "./mod.loom"
        state item: m.Box = ["label": m.defaultLabel]
        VStack {
            m.Pill(box: item)
        }
        """
        let doc = try LoomCompiler.compile(mainSource, trust: .app, modules: { path, _ in
            XCTAssertEqual(path, "./mod.loom")
            return LoomModuleSource(id: "mod.loom", text: moduleSource)
        })
        let rt = LoomTestPage(document: try Document(data: doc.encoded()), trust: .app)
        rt.flush()
        XCTAssertEqual(rt.value(of: "item"), Value.record(["label": .string("FromModule")]))
    }

    func testSyntaxTokensPreserveValidMultilinePrefixWhenALaterLineHasAnError() {
        let source = #"""
        VStack {
          Text("""
            Café 👩🏽‍💻
                 preserved indent
          """)
          Text(¿)
          // End-of-line comment
          Text("Later")
        }
        """#
        let literal = #"""
        """
            Café 👩🏽‍💻
                 preserved indent
          """
        """#
        for input in [source, source.replacingOccurrences(of: "¿", with: #""OK""#)] {
            for ending in ["\n", "\r\n"] {
                let text = input.replacingOccurrences(of: "\n", with: ending)
                let ns = text as NSString
                let tokens = LoomSyntax.tokens(text)
                let expectedLiteral = ns.range(of: literal.replacingOccurrences(of: "\n", with: ending))
                XCTAssertTrue(tokens.contains { $0.kind == .string && $0.range == expectedLiteral })
                XCTAssertTrue(tokens.contains { $0.kind == .comment && $0.range == ns.range(of: "// End-of-line comment") })
                XCTAssertTrue(tokens.contains { $0.kind == .string && $0.range == ns.range(of: #""Later""#) })
            }
        }
    }
}

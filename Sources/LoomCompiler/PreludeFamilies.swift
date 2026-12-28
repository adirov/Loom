import Foundation
import LoomCore

extension LoomCompiler {
    struct PreludeParts {
        var components: [String: ComponentAST]
        var constants = PreludeConstants()
        var types: [String: TypeDeclaration]
        var functions: [String: PureFunction] = [:]
        var functionTypes: [String: FunctionTypes] = [:]
        var funcBindings: [String: [PureBinding]] = [:]
        var references: [Lazy<PreludeDefinitions>] = []
        var shaders: [(name: String, source: String, loc: Location)] = []
        var typesAreChecked = false

        static func parse(_ source: String, ordinal: Int) throws -> PreludeParts {
            var lexer = Lexer(source, offsetBase: LoomCompiler.preludeBase + ordinal << 32)
            var parser = Parser(try lexer.tokens())
            let file = try parser.file(allowingComponentOverrides: true)
            if let action = file.actionFunctions.values.min(by: { $0.loc.offset < $1.loc.offset }) {
                throw CompileError(message: "a prelude func must be pure: \(action.name) runs actions", line: action.loc.line, column: action.loc.column)
            }
            var parts = PreludeParts(components: file.components, types: file.types)
            let stack = VMStack()
            for (name, value, loc) in file.state where file.constantNames.contains(name) { parts.constants.add(name, value, loc, stack: stack) }
            parts.typesAreChecked = (try? Codegen(file: file, includesSourceMap: false).validateDeclarations()) != nil
            parts.references = [Lazy { [names = file.functions.map(\.name)] in PreludeDefinitions(source, functions: names) }]
            parts.shaders = file.shaders
            guard !file.functions.isEmpty else { return parts }
            parts.functions = Dictionary(file.functions.map { ($0.name, $0) }) { first, _ in first }
            parts.functionTypes = file.functionTypes
            parts.funcBindings = file.funcBindings
            return parts
        }

        mutating func add(_ family: PreludeParts) {
            components.merge(family.components) { _, later in later }
            constants.add(family.constants)
            typesAreChecked = typesAreChecked && family.typesAreChecked
            types.merge(family.types) { _, later in later }
            references += family.references
            for shader in family.shaders {
                shaders.removeAll { $0.name == shader.name }
                shaders.append(shader)
            }
            guard !family.functions.isEmpty else { return }
            functions.merge(family.functions) { _, later in later }
            functionTypes.merge(family.functionTypes) { _, later in later }
            funcBindings.merge(family.funcBindings) { _, later in later }
        }

        mutating func joinReferences() {
            guard var joined = references.first?.value else { return }
            for later in references.dropFirst() { joined.add(later.value) }
            references = [Lazy { joined }]
        }

        func functions(reachableFrom texts: [LoomWordScan]) -> [PureFunction] {
            guard !functions.isEmpty else { return [] }
            let tables = references.reversed().map(\.value)
            let filter = tables.reduce(into: LoomWordFilter([])) { $0.formUnion($1.filter) }
            var reached = Set<String>()
            var queue: [String] = []
            func reach(_ words: [LoomWord]) {
                for word in words where filter.mayContain(word) && reached.insert(word.text).inserted { queue.append(word.text) }
            }
            for text in texts { reach(text.words(in: filter)) }
            while let name = queue.popLast() {
                if let words = tables.lazy.compactMap({ $0.words[name] }).first { reach(words.value) }
            }
            return reached.compactMap { functions[$0] }.sorted { $0.loc.offset < $1.loc.offset }
        }
    }

    struct PreludeConstants {
        private(set) var keys: [String: String] = [:]
        private(set) var expressions: [String: (ExprAST, Location)] = [:]
        private(set) var origins: [String: Int] = [:]
        private(set) var values: [String: Value] = [:]
        private(set) var ordered: [(name: String, key: String)] = []

        var unevaluated: [String] { ordered.lazy.map(\.key).filter { values[$0] == nil } }

        mutating func add(_ name: String, _ expression: ExprAST, _ loc: Location, stack: VMStack) {
            let key = "@prelude.\(name)"
            insert(name, key, (expression, loc), Codegen.literalValue(expression, stack: stack))
        }

        mutating func add(_ other: PreludeConstants) {
            if ordered.isEmpty { self = other; return }
            for (name, key) in other.ordered {
                if let expression = other.expressions[key] { insert(name, key, expression, other.values[key]) }
            }
        }

        private mutating func insert(_ name: String, _ key: String, _ expression: (ExprAST, Location), _ value: Value?) {
            keys[name] = key
            expressions[key] = expression
            origins[key] = ModuleGraph.preludeModule
            values[key] = value
            ordered.append((name, key))
        }
    }

    static func preludeFile(offset: Int, families: [String]) -> String {
        let ordinal = (offset - preludeBase) >> 32
        guard ordinal > 0, ordinal <= families.count else { return "prelude" }
        return "prelude/" + families[ordinal - 1]
    }
}

final class Lazy<Value> {
    private let lock = NSLock()
    private let make: () -> Value
    private var made: Value?

    init(_ make: @escaping () -> Value) { self.make = make }

    var value: Value {
        lock.lock()
        defer { lock.unlock() }
        if let made { return made }
        let value = make()
        made = value
        return value
    }
}

struct PreludeDefinitions {
    private(set) var words: [String: Lazy<[LoomWord]>], filter: LoomWordFilter

    init(_ source: String, functions: some Sequence<String>) {
        words = LoomPreludeChanges.definitions(in: source).mapValues { text in Lazy { LoomWordScan(text).words() } }
        filter = LoomWordFilter(Array(words.keys) + functions)
    }

    mutating func add(_ later: PreludeDefinitions) {
        words.merge(later.words) { $1 }
        filter.formUnion(later.filter)
    }
}

final class PreludeSection {
    let name: String, ordinal: Int, text: String
    let declared: [String], words: Lazy<[String]>
    private let parsed: Lazy<Result<LoomCompiler.PreludeParts, Error>>

    init(name: String, ordinal: Int, text: String) {
        (self.name, self.ordinal, self.text) = (name, ordinal, text)
        declared = LoomPreludeNames.declared(in: text)
        words = Lazy { LoomPreludeNames.words(in: text) }
        parsed = Lazy { Result { try LoomCompiler.PreludeParts.parse(text, ordinal: ordinal) } }
    }

    func parts() throws -> LoomCompiler.PreludeParts { try parsed.value.get() }
}

final class PreludeSectionCache {
    static let shared = PreludeSectionCache()
    static let maximumBytes = 8 << 20
    static let maximumVariants = 3

    private let lock = NSLock()
    private var entries: [PreludeSection] = []
    private var bytes = 0

    func section(name: String, ordinal: Int, text: String) -> PreludeSection {
        lock.lock()
        defer { lock.unlock() }
        if let index = entries.lastIndex(where: { $0.ordinal == ordinal && $0.name == name && LoomCompiler.identicalSource($0.text, text) }) {
            let hit = entries.remove(at: index)
            entries.append(hit)
            return hit
        }
        let section = PreludeSection(name: name, ordinal: ordinal, text: text)
        let variants = entries.indices.filter { entries[$0].ordinal == ordinal && entries[$0].name == name }
        if variants.count >= Self.maximumVariants, let oldest = variants.first {
            bytes -= entries.remove(at: oldest).text.utf8.count
        }
        entries.append(section)
        bytes += text.utf8.count
        while bytes > Self.maximumBytes, entries.count > 1 {
            bytes -= entries.removeFirst().text.utf8.count
        }
        return section
    }
}

final class PreludeFamilyIndex {
    let families: [PreludeSection], owner: [String: Int]
    private let filter: LoomWordFilter
    let required: [Int]
    static let maximumCombinations = 8

    private let core: PreludeSection
    private let lock = NSLock()
    private var dependencies: [Int: [Int]] = [:]
    private var combinations: [(families: [Int], parts: LoomCompiler.PreludeParts)] = []

    init(core: PreludeSection, families: [PreludeSection]) {
        (self.core, self.families) = (core, families)
        var owner: [String: Int] = [:]
        for (index, family) in families.enumerated() {
            for name in family.declared { owner[name] = index }
        }
        self.owner = owner
        filter = LoomWordFilter(owner.keys)
        required = Set(core.words.value.compactMap { owner[$0] }).sorted()
    }

    var names: [String] { families.map(\.name) }

    func dependencies(of index: Int) -> [Int] {
        lock.lock()
        if let known = dependencies[index] {
            lock.unlock()
            return known
        }
        lock.unlock()
        let found = Set(families[index].words.value.compactMap { owner[$0] }).subtracting([index]).sorted()
        lock.lock()
        dependencies[index] = found
        lock.unlock()
        return found
    }

    func collect(_ source: String, into indices: inout Set<Int>) {
        indices.formUnion(LoomPreludeNames.words(in: source).compactMap { owner[$0] })
    }

    var keptCombinations: Int {
        lock.lock()
        defer { lock.unlock() }
        return combinations.count
    }

    func combined(_ indices: [Int]) throws -> LoomCompiler.PreludeParts {
        lock.lock()
        if let index = combinations.lastIndex(where: { $0.families == indices }) {
            let known = combinations.remove(at: index)
            combinations.append(known)
            lock.unlock()
            return known.parts
        }
        lock.unlock()
        var parts = try core.parts()
        for index in indices { parts.add(try families[index].parts()) }
        lock.lock()
        defer { lock.unlock() }
        combinations.removeAll { $0.families == indices }
        if combinations.count >= Self.maximumCombinations { combinations.removeFirst() }
        combinations.append((indices, parts))
        return parts
    }

    func needed(naming texts: [LoomWordScan], including appended: Set<Int> = []) -> [Int] {
        var needed = appended
        needed.formUnion(required)
        for text in texts {
            for word in text.words(in: filter) { if let family = owner[word.text] { needed.insert(family) } }
        }
        var queue = Array(needed)
        while let next = queue.popLast() {
            for dependency in dependencies(of: next) where needed.insert(dependency).inserted {
                queue.append(dependency)
            }
        }
        return needed.sorted()
    }
}

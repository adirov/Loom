import XCTest
import LoomCore
@testable import LoomCompiler

final class ParameterEmissionTests: XCTestCase {
    private struct Generator {
        var state: UInt64
        var usesMatch = false

        mutating func next(_ bound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(bound))
        }

        mutating func expression(_ depth: Int) -> String {
            guard depth > 0 else { return ["count", "2", "name", "flag", "\"text\"", "item.width", "item", "7.5"][next(8)] }
            let a = expression(depth - 1), b = expression(depth - 1), c = expression(depth - 1)
            switch next(usesMatch ? 13 : 12) {
            case 0: return "(\(a) ? \(b) : \(c))"
            case 1: return "(\(a) && \(b))"
            case 2: return "(\(a) ?? \(b))"
            case 3: return "(\(a) + \(b))"
            case 4: return "[\(a), \(b)][1]"
            case 5: return "[\"left\": \(a), \"right\": \(b)].right"
            case 6: return "twice(\(a))"
            case 7: return "pick(\(a), \(b))"
            case 8: return "count(filter([\(a), \(b)], x => x == \(c) || flag))"
            case 9: return "\"\\(\(a)) and \\(\(b))\""
            case 10: return "wrap(\(a))"
            case 11: return "[\(a), \(b)].count"
            default: return "match(step, Step.busy, x => [x, \(a)], \(b))"
            }
        }
    }

    private static let header = """
    state count = 3
    state name = "Ada"
    state flag = false
    state item = ["width": 12, "title": "One"]
    func twice(x) = x == nil ? 0 : [x, x]
    func pick(a, b) = flag ? a : (b ?? count)
    func wrap(x) = [x]

    """

    private static let stepHeader = """
    enum Step { idle, busy(string) }
    state step: Step = Step.busy("now")

    """

    private static let body = """
    VStack(spacing: #a) {
        Text(str(#a)).opacity(flag ? #b : #a).padding(#a)
        Text("\\(#b), \\(#a)").width((#a ?? 1) + (#b ?? 2))
        for row in [1, 2] { Text(str([row, #a, #b])).height(row == 1 && #a) }
        inline for part in [1, 2] { Text(str([part, #a])).hidden(#b == nil) }
        Text(str(wrap(#a)))
        if #a { Text(str(twice(#a))) } else { Text(str(#b)) }
        Button("Add") { count = #a; name = str(#b) }
    }
    """

    private static func document(_ a: String, _ b: String, ownParameterForEachUse: Bool) -> String {
        var parameters: [String] = [], arguments: [String] = [], body = ""
        for (index, piece) in Self.body.components(separatedBy: "#").enumerated() {
            guard index > 0, let use = piece.first else { body += piece; continue }
            let name = ownParameterForEachUse ? "\(use)\(index)" : "\(use)"
            if !parameters.contains(name) {
                parameters.append(name)
                arguments.append("\(name): \(use == "a" ? a : b)")
            }
            body += name + piece.dropFirst()
        }
        return header + "component Card(\(parameters.joined(separator: ", "))) {\n\(body)\n}\nCard(\(arguments.joined(separator: ", ")))"
    }

    func testAnArgumentUsedOftenGivesTheSameCodeAsOneArgumentForEachUse() throws {
        var generator = Generator(state: 41)
        var compared = 0
        for round in 0..<300 {
            generator.usesMatch = round % 2 == 1
            let types = generator.usesMatch ? Self.stepHeader : ""
            let a = generator.expression(1 + generator.next(3)), b = generator.expression(1 + generator.next(2))
            let expected = Result { try LoomCompiler.compile(types + Self.document(a, b, ownParameterForEachUse: true)).encoded() }
            let shared = Result { try LoomCompiler.compile(types + Self.document(a, b, ownParameterForEachUse: false)).encoded() }
            XCTAssertEqual(try? shared.get(), try? expected.get(), "\(a), \(b)")
            if case .success = expected { compared += 1 }
        }
        XCTAssertGreaterThan(compared, 250)
    }

    func testAFieldReadsTheNearestDeclarationOfItsName() throws {
        func screen(_ parameter: String, _ row: String, _ local: String, _ inner: String) -> String {
            Self.header + """
            component Label(\(inner)) { Text(\(inner).title).opacity(\(inner).width ?? item.width) }
            component Card(\(parameter), other) {
                Text(\(parameter).title).width(\(parameter).width).height(other.width)
                for \(row) in [["title": name, "width": count]] { Text(\(row).title).width(\(row).width + other.width) }
                VStack {
                    let \(local) = ["title": name, "width": count * 2]
                    Text(\(local).title).width(\(local).width)
                    Label(\(inner): \(local))
                    Label(\(inner): other)
                }
                Label(\(inner): \(parameter))
            }
            Card(\(parameter): ["title": "Two", "width": count], other: item)
            Card(\(parameter): item, other: ["width": 4])
            """
        }
        let shared = try LoomCompiler.compile(screen("entry", "entry", "entry", "entry"))
        let apart = try LoomCompiler.compile(screen("first", "second", "third", "fourth"))
        XCTAssertEqual(shared.encoded(), apart.encoded())
        XCTAssertTrue(shared.exprs.contains { $0.code == [.slot(3), .field("title")] })
    }

    func testALibraryIsCheckedInEveryModuleThatUsesIt() throws {
        let modules: [String: String] = ["./shapes.loom": "import format\nfunc side(x) = format.bytes(x)"]
        func compile(_ source: String) throws -> Document {
            try LoomCompiler.compile(source, modules: { name, _ in LoomModuleSource(id: name, text: modules[name] ?? "") })
        }
        XCTAssertNoThrow(try compile("import format\nimport shapes from \"./shapes.loom\"\nstate size = 4\nText(format.bytes(size) + format.bytes(size * 2) + shapes.side(size))"))
        XCTAssertThrowsError(try compile("import shapes from \"./shapes.loom\"\nstate size = 4\nText(shapes.side(size) + format.bytes(size))")) {
            XCTAssertTrue("\($0)".contains("import format"), "\($0)")
        }
    }

    func testAStoredExpressionDoesNotKeepTheRoomOfALongerOne() throws {
        let long = "[" + (0..<60).map { "count + \($0)" }.joined(separator: ", ") + "]"
        let short = (0..<20).map { "Row(a: flag ? [\($0), name] : [count, \($0)])" }.joined(separator: "\n")
        let document = try LoomCompiler.compile(Self.header + "component Row(a) { Text(str(a)).opacity(a[0]) }\nVStack {\nText(str(\(long)))\n\(short)\n}")
        let code = document.exprs.map(\.code)
        XCTAssertGreaterThan(code.map(\.count).max() ?? 0, 180)
        XCTAssertGreaterThan(code.count, 40)
        for expression in code where expression.count < 20 { XCTAssertLessThan(expression.capacity, 40) }
    }
}

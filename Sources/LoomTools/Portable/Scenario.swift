import Foundation
import LoomCompiler
import LoomCore

public struct LoomScenario: Equatable {
    public var state: [String: Value] = [:]
    public var update: [String: Value] = [:]
    public var libraries: [String: Value] = [:]
    public var strings: [String: Value] = [:]
    public var actions: [Value] = []
    public var theme: String?
    public var direction: String?
    public var width: Double?
    public var height: Double?

    public init() {}

    fileprivate init(_ value: Value) throws {
        let item = try LoomRecordFields(value)
        state = item["state"]?.fixtureFields ?? [:]
        update = item["update"]?.fixtureFields ?? [:]
        libraries = item["libraries"]?.fixtureFields ?? [:]
        strings = item["strings"]?.fixtureFields ?? [:]
        actions = item["actions"]?.asList ?? []
        theme = item["theme"]?.asString
        direction = item["direction"]?.asString
        width = item["width"]?.asDouble
        height = item["height"]?.asDouble
    }

    private var fields: [String: Any] {
        var fields: [String: Any] = ["state": state.mapValues(\.json), "update": update.mapValues(\.json),
                                     "libraries": libraries.mapValues(\.json), "strings": strings.mapValues(\.json),
                                     "actions": actions.map(\.json)]
        fields["theme"] = theme
        fields["direction"] = direction
        fields["width"] = width
        fields["height"] = height
        return fields
    }

    func validate(document: Document, registry: LoomLibraries) throws {
        let known = libraries.keys.filter { registry.function($0) != nil }
        _ = try LoomToolRequest.run("scenario", ["base": fields, "slots": document.state.map(\.name), "functions": Array(known)])
    }

    mutating func apply(_ values: [String: Value]) throws {
        self = try Self(LoomScenarioFile.request(["base": fields, "apply": values.mapValues(\.json)]))
    }

    static let testSetupCommands: Set<String> = ["scenario", "fixture"]
}

public struct LoomScenarioFile {
    public let names: [String]
    private let scenarios: [String: LoomScenario]

    public init() {
        names = ["default"]
        scenarios = ["default": LoomScenario()]
    }

    @_spi(LoomDesktop) public init(desktopFile file: URL) throws {
        if file.pathExtension == "loom" {
            try self.init(loom: String(contentsOf: file, encoding: .utf8))
        } else {
            guard let value = LoomJSON.decodeUTF8(try Data(contentsOf: file), maxBytes: 64 << 20, maxNodes: 2_000_000, maxDepth: 48) else {
                throw LoomToolError("\(file.path): expected a JSON object")
            }
            if let base = value.fixtureFields?["scenarios"]?.fixtureFields?["default"], base.fixtureFields == nil {
                throw LoomToolError("default scenario in \(file.lastPathComponent) must be an object")
            }
            try self.init(json: value)
        }
    }

    fileprivate static func request(_ fields: [String: Any]) throws -> Value {
        let data = try LoomToolRequest.run("scenario", fields)
        guard let value = LoomJSON.decodeUTF8(data, maxBytes: 128 << 20, maxNodes: 2_000_000, maxDepth: 48) else {
            throw LoomToolError("invalid scenario data")
        }
        return value
    }

    init(json: Value) throws {
        try self.init(request: ["input": json.json])
    }

    init(loom source: String) throws {
        try self.init(request: ["source": source])
    }

    private init(request: [String: Any]) throws {
        guard let items = try Self.request(request).asList else { throw LoomToolError("expected a scenario object") }
        let rows = try items.map { try LoomRecordFields($0) }
        names = try rows.map { try $0.text("name") }
        let values = try rows.map { try LoomScenario($0.value("scenario")) }
        scenarios = Dictionary(zip(names, values), uniquingKeysWith: { _, last in last })
    }

    var previewSettings: [String: Any] {
        scenarios.mapValues { scenario in
            var settings: [String: Any] = [:]
            settings["width"] = scenario.width
            settings["height"] = scenario.height
            settings["theme"] = scenario.theme
            return settings
        }
    }

    public func resolve(_ name: String?) throws -> LoomScenario {
        let name = name ?? "default"
        guard let scenario = scenarios[name] else {
            throw LoomToolError("unknown scenario \(name). Available: \(names.joined(separator: ", "))")
        }
        return scenario
    }

    public static func loadIfPresent(beside screen: URL) throws -> Self? {
        let stem = screen.deletingPathExtension()
        guard ["mock.json", "mock.loom"].contains(where: { FileManager.default.fileExists(atPath: stem.appendingPathExtension($0).path) }) else { return nil }
        return try load(beside: screen)
    }

    public static func load(beside screen: URL) throws -> Self {
        let stem = screen.deletingPathExtension()
        let json = stem.appendingPathExtension("mock.json")
        let loom = stem.appendingPathExtension("mock.loom")
        let files = [json, loom].filter { FileManager.default.fileExists(atPath: $0.path) }
        guard let file = files.first else { return Self() }
        guard files.count == 1 else { throw LoomToolError("use one mock file for \(screen.lastPathComponent)") }
        do {
            return try file == json ? Self(json: LoomPortableJSON.read(json)) : Self(loom: String(contentsOf: loom, encoding: .utf8))
        } catch {
            throw LoomToolError("\(file.path): \(error)")
        }
    }
}

extension Value {
    var fixtureFields: [String: Value]? {
        guard case let .record(record) = self else { return nil }
        return Dictionary(uniqueKeysWithValues: record.map { ($0.key, $0.value) })
    }
}

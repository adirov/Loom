import Foundation

// The part of Scenario.swift that the variants read: the theme and the size of a named scenario.
public struct LoomScenario: Equatable {
    public var theme: String?
    public var width: Double?
    public var height: Double?
    public init() {}
}

public struct LoomScenarioFile {
    var scenarios: [String: LoomScenario] = [:]

    public init(json: [String: Any]) throws {
        func apply(_ fields: [String: Any], to scenario: inout LoomScenario) {
            if let theme = fields["theme"] as? String { scenario.theme = theme }
            if let width = fields["width"] as? NSNumber { scenario.width = width.doubleValue }
            if let height = fields["height"] as? NSNumber { scenario.height = height.doubleValue }
        }
        var base = LoomScenario()
        apply(json, to: &base)
        var variants = json["scenarios"] as? [String: [String: Any]] ?? [:]
        if let fields = variants.removeValue(forKey: "default") { apply(fields, to: &base) }
        for (name, fields) in variants {
            var scenario = base
            apply(fields, to: &scenario)
            scenarios[name] = scenario
        }
        scenarios["default"] = base
    }

    public var names: [String] { ["default"] + scenarios.keys.filter { $0 != "default" }.sorted() }

    public func resolve(_ name: String?) throws -> LoomScenario {
        let name = name ?? "default"
        guard let scenario = scenarios[name] else {
            throw LoomToolError("unknown scenario \(name). Available: \(names.joined(separator: ", "))")
        }
        return scenario
    }
}

func autoreleasepool<T>(_ body: () throws -> T) rethrows -> T { try body() }

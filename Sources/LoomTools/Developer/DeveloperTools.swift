import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomDeveloperTools {
    func withoutReducedMotion<T>(_ body: () throws -> T) rethrows -> T {
        let reduceMotion = LoomAccessibilityDisplay.reduceMotion
        let reduceTransparency = LoomAccessibilityDisplay.reduceTransparency
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.reduceTransparency = { false }
        defer {
            LoomAccessibilityDisplay.reduceMotion = reduceMotion
            LoomAccessibilityDisplay.reduceTransparency = reduceTransparency
        }
        return try body()
    }

    struct ShotSummary {
        let png: String
        let width: Int
        let height: Int
        let scenario: String
        let theme: String
        let layers: Int

        var dictionary: [String: Any] {
            ["png": png, "width": width, "height": height, "scenario": scenario, "theme": theme, "layers": layers]
        }
    }

    public func shot(_ screen: URL, scenario name: String? = nil, dark: Bool = false, to output: URL) throws -> [String: Any] {
        try shotSummary(screen, scenario: name, dark: dark, to: output).dictionary
    }

    func shotSummary(_ screen: URL, scenario name: String? = nil, dark: Bool = false, rightToLeft: Bool = false, to output: URL) throws -> ShotSummary {
        var scenario = try LoomScenarioFile.load(beside: screen).resolve(name)
        if rightToLeft { scenario.direction = "rtl" }
        let document = try compile(screen)
        return try shotSummary(document, scenario: scenario, name: name ?? "default", dark: dark, to: output)
    }

    func shotSummary(_ document: Document, scenario: LoomScenario, name: String, dark: Bool, to output: URL) throws -> ShotSummary {
        var scenario = scenario
        if dark { scenario.theme = "dark" }
        return try LoomView.withSoftwareSnapshot {
            let session = try makeSession(document, scenario: scenario)
            try session.playScenario()
            let view = session.view
            guard let data = view.snapshotPNG(scale: 2, drawsNativeControls: true) else { throw LoomToolError("failed to capture PNG") }
            try data.write(to: output, options: .atomic)
            if ProcessInfo.processInfo.environment["LOOM_SHOT_TREE"] == "1" {
                let rows = view.inspectionRows()
                let tree = LoomElementDiff.snapshot(rows)
                let issues = LoomElementIndex(rows).validate(safeArea: view.bounds, dark: view.theme.isDark)
                try JSONSerialization.data(withJSONObject: issues, options: [.sortedKeys]).write(to: output.appendingPathExtension("layout"), options: .atomic)
                try JSONSerialization.data(withJSONObject: tree, options: [.sortedKeys]).write(to: output.appendingPathExtension("json"), options: .atomic)
            }
            return ShotSummary(
                png: output.path,
                width: Int(view.bounds.width * 2),
                height: Int(view.bounds.height * 2),
                scenario: name,
                theme: scenario.theme ?? "light",
                layers: view.metrics.liveLayers
            )
        }
    }

    public func validateLayout(_ screen: URL, scenario name: String?, width: Double?, inset: Double) throws -> [[String: Any]] {
        let document = try compile(screen)
        let base = try LoomScenarioFile.load(beside: screen).resolve(name)
        return try LoomTestState.validateThemes(base: base, width: width, inset: inset) { scenario, inset in
            let session = try makeSession(document, scenario: scenario)
            try session.playScenario()
            let view = session.view
            return view.layoutFindings(safeArea: view.bounds.insetBy(dx: inset, dy: inset))
        }
    }

    public func tree(_ screen: URL, scenario name: String? = nil, element: String? = nil, question: String? = nil, tokens: Int? = nil, width: Double? = nil, analysis: Bool = false) throws -> [[String: Any]] {
        var scenario = try LoomScenarioFile.load(beside: screen).resolve(name)
        try LoomTestState.validateWidth(width)
        if let width { scenario.width = width }
        let document = try compile(screen)
        let session = try makeSession(document, scenario: scenario)
        try session.playScenario()
        var rows = analysis ? session.view.inspectionRows() : session.view.agentTree(
            limit: LoomTestState.inspectLimit, details: true, element: element, question: question, tokens: tokens ?? LoomTestState.inspectTokens
        )
        rows = try LoomTestState.requireMatchedElement(rows, element: element)
        if !profile.skinImplementations.isEmpty {
            for i in rows.indices {
                for call in rows[i]["components"] as? [String] ?? [] {
                    guard let name = call.split(separator: "@").first.map(String.init), let skin = profile.skinImplementations[name] else { continue }
                    rows[i]["skin"] = "\(skin)/components/\(name).loom"
                    break
                }
            }
        }
        return rows
    }

    public static func describeTree(_ elements: [[String: Any]]) -> String {
        LoomElementInspector.describeTree(elements)
    }
}

extension LoomDeveloperSession {
    func pinShift(_ element: Element) -> CGFloat { view.automationPinShift(element) }

    func openMenu(of element: Element, at local: CGPoint?) -> Bool { view.automationMenu(element, at: local) }

    func focus(on element: Element) { view.focus(element) }

    func press(_ key: String) -> Bool { view.automationKey(key) }

    func select(_ index: Int, in element: Element) -> Bool { view.automationSelect(element, index: index) }

    func move(_ element: Element, to index: Int) -> String? { view.automationMove(element, to: index) }
}

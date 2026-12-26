import Foundation
import LoomCompiler
import LoomCore
import LoomRenderer
@_spi(LoomDesktop) import LoomTools

typealias Scenario = LoomScenario

extension LoomScenario {
    var rightToLeft: Bool {
        get { direction == "rtl" }
        set { direction = newValue ? "rtl" : "ltr" }
    }

    init(_ file: URL?, name: String?) throws {
        guard let file else {
            if let name { throw Failure("no mock file for scenario \(name)") }
            self.init()
            return
        }
        do {
            let cases = try LoomScenarioFile(desktopFile: file)
            guard name.map(cases.names.contains) ?? true else {
                throw Failure("no scenario \(name ?? "") in \(file.lastPathComponent); available: \(cases.names.joined(separator: ", "))")
            }
            self = try cases.resolve(name)
        } catch let error as LoomToolError {
            throw Failure(error.description)
        }
    }

    func edits(since old: Scenario) -> Set<String> {
        let (values, before) = (state.merging(update) { $1 }, old.state.merging(old.update) { $1 })
        return Set(values.keys).union(before.keys).filter { values[$0] != before[$0] }
    }

    func steps() throws -> [Options.Step] {
        try actions.map { action in
            guard let fields = action.fields, fields.count == 1, let (name, value) = fields.first else { throw Failure("each scenario action is one command") }
            switch name {
            case "handle":
                guard let handler = value.asString ?? value.fields?["name"]?.asString else { break }
                return .handle(handler, value.fields?["args"]?.asList ?? [])
            case "tap": if let id = value.asString { return .tap(id) }
            case "type": if let parts = value.asList, parts.count == 2 { return .fill(parts[0].text, parts[1].text) }
            case "advance": if let time = value.asDouble { return .wait(time / 1000) }
            case "scroll": if let distance = value.asDouble { return .scrollFirst(distance) }
            default: break
            }
            throw Failure("scenario action \(name) is not supported here")
        }
    }
}

protocol ScreenLibraries: AnyObject {
    func libraries(_ registry: LoomLibraries, for document: Document) -> LoomLibraries
}

final class Mock: ScreenLibraries {
    private let session = LoomMockSession(recordCalls: false)
    private let scripts: [String: Value]

    init(_ scripts: [String: Value], clock: Clock) {
        self.scripts = scripts
        session.delivery = { clock.schedule($0 / 1000, $1) }
        session.missing = { Log.note("mock call: \($0)") }
    }

    func libraries(_ registry: LoomLibraries, for document: Document) -> LoomLibraries {
        session.libraries(registry, document: document, responses: scripts)
    }
}

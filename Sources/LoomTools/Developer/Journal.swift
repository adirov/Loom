import Foundation
import LoomCore

extension LoomDeveloperTools {
    public func run(_ screen: URL, scenario name: String? = nil, writing output: URL? = nil) throws -> LoomJournal {
        try LoomJournal.capture(writing: output) { diagnostics, profiler in
            let scenario = try LoomScenarioFile.load(beside: screen).resolve(name)
            return try makeSession(compile(screen), scenario: scenario, diagnostics: diagnostics, recordCalls: scenario.expectsCalls, profiler: profiler)
        }
    }
}

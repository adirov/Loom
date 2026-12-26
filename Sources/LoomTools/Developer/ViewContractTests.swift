import Foundation
@_spi(LoomTools) import LoomCore
import LoomCompiler
@_spi(LoomTools) import LoomUI

extension LoomAgentTools {
    func contractTest(_ input: [String: Any]) throws -> [String: Any] {
        guard let name = input["component"] as? String, let contract = previewContracts[name] else { throw LoomToolError("Unknown component") }
        let key = input["skin"] as? String ?? "builtin"
        let skin = try previewSkins?()[key]?()
        guard key == "builtin" || skin != nil else { throw LoomToolError("Unknown skin") }
        let result = try LoomContractTests.check(contract, reference: { try self.compile($0, id: nil, useCurrentSource: false) }) {
            try self.compile($0, id: nil, useCurrentSource: false, prelude: skin?.prelude)
        }
        return ["passed": result.failures.isEmpty, "failures": result.failures, "frames": result.frames, "conditional": result.conditional, "fired": result.fired.sorted()]
    }
}

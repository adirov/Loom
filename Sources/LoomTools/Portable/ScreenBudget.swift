import Foundation
import LoomCore

public struct LoomScreenBudget {
    public let kind: String
    public var limits: [String: Double]
    public var costLimits: [String: Double]
    public let costSource: String?

    public init(_ document: Document, file: URL?) throws {
        kind = document.meta["presentation"]?.asString ?? "screen"
        struct Limits: Decodable {
            let limits, costLimits: [String: Double]
            let costSource: String?
        }
        var request = ["kind": kind]
        if let url = file?.deletingPathExtension().appendingPathExtension("budget.json"), FileManager.default.fileExists(atPath: url.path) {
            guard let data = try? LoomPortableJSON.readBytes(url, limit: 4096), let text = String(data: data, encoding: .utf8) else {
                throw LoomToolError("Expected a numeric budget object in " + url.lastPathComponent)
            }
            request["text"] = text
            request["name"] = url.lastPathComponent
        }
        let reply = try JSONDecoder().decode(Limits.self, from: LoomToolRequest.run("budget", request))
        limits = reply.limits
        costLimits = reply.costLimits
        costSource = reply.costSource
    }

    public func report(_ samples: [[String: Double]]) -> [String: Any] {
        do {
            let data = try LoomToolRequest.run("budget", ["kind": kind, "limits": limits, "samples": samples])
            guard let report = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw LoomToolError("invalid budget report") }
            return report
        } catch {
            return ["passed": false, "regressions": [String(describing: error)]]
        }
    }
}

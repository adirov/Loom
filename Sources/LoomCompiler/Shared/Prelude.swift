import LoomCore

public struct LoomPreludeComposition {
    private var plain: String
    private var bundle: LoomPreludeBundle?
    private let owners: [String: Int]

    public init(_ text: String) {
        bundle = LoomPreludeBundle(text)
        plain = bundle == nil ? text : ""
        owners = bundle?.owners() ?? [:]
    }

    public var text: String { bundle?.text ?? plain }

    public var isBundle: Bool { bundle != nil }

    public func appending(_ definition: String, declaring name: String) -> LoomPreludeComposition {
        var next = self
        if var bundle = next.bundle {
            bundle.append(definition, toFamily: owners[name])
            next.bundle = bundle
        } else {
            next.plain += "\n" + definition + "\n"
        }
        return next
    }
}

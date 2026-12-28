import LoomCore

public struct LoomCompletionItem: Equatable {
    public enum Kind: String {
        case view, component, modifier, token, state, keyword, function, string, value
        case pure, action, source, async, library, timer, type, field, enumCase

        public var badgeText: String {
            switch self {
            case .component: return "comp"
            case .modifier: return "mod"
            case .keyword: return "key"
            case .function: return "stdlib"
            case .string: return "str"
            case .value: return "val"
            case .library: return "lib"
            case .enumCase: return "enum"
            default: return rawValue
            }
        }
    }

    public let label, insert: String
    public let detail: String, kind: Kind
    public let signature, summary: String
    public let access: LoomAccess?, permission: String?, doc: LoomDocEntry?
    public let retriggerCompletion: Bool

    public init(label: String, insert: String, detail: String, kind: Kind, signature: String? = nil, summary: String? = nil, access: LoomAccess? = nil, permission: String? = nil, doc: LoomDocEntry? = nil, retriggerCompletion: Bool = false) {
        (self.label, self.insert, self.detail) = (label, insert, detail)
        self.kind = kind
        self.signature = signature ?? label
        self.summary = summary ?? detail
        (self.access, self.permission, self.doc) = (access, permission, doc)
        self.retriggerCompletion = retriggerCompletion
    }
}

public enum LoomBrowserFilter: String, Equatable, CaseIterable {
    case all, libraries, prelude, stdlib, views, modifiers, timers
}

public struct LoomBrowserSection: Equatable {
    public let title: String, libraryName: String?, imported: Bool
    public let items: [LoomDocEntry]

    public init(title: String, libraryName: String? = nil, imported: Bool = false, items: [LoomDocEntry]) {
        (self.title, self.libraryName, self.imported) = (title, libraryName, imported)
        self.items = items
    }
}

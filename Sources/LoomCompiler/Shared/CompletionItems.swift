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
    public let detail: String
    public let kind: Kind
    public let signature, summary: String
    public let access: LoomAccess?
    public let permission: String?
    public let doc: LoomDocEntry?
    public let retriggerCompletion: Bool

    public init(label: String, insert: String, detail: String, kind: Kind, signature: String? = nil, summary: String? = nil, access: LoomAccess? = nil, permission: String? = nil, doc: LoomDocEntry? = nil, retriggerCompletion: Bool = false) {
        self.label = label
        self.insert = insert
        self.detail = detail
        self.kind = kind
        self.signature = signature ?? label
        self.summary = summary ?? detail
        self.access = access
        self.permission = permission
        self.doc = doc
        self.retriggerCompletion = retriggerCompletion
    }
}

public enum LoomBrowserFilter: String, Equatable, CaseIterable {
    case all, libraries, prelude, stdlib, views, modifiers, timers
}

public struct LoomBrowserSection: Equatable {
    public let title: String
    public let libraryName: String?
    public let imported: Bool
    public let items: [LoomDocEntry]

    public init(title: String, libraryName: String? = nil, imported: Bool = false, items: [LoomDocEntry]) {
        self.title = title
        self.libraryName = libraryName
        self.imported = imported
        self.items = items
    }
}

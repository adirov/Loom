// What the library browser reads of LoomCompiler: the doc entries, the sections of the browser and the search that makes them.
// The search itself is not built; its answer is the sections the driver sets.
import Foundation
import LoomCore

public struct LoomParameterDoc: Equatable {
    public let name: String
    public let type: String?
    public let defaultValue: String?
    public let optional: Bool
    public let summary: String?

    public init(name: String, type: String? = nil, defaultValue: String? = nil, optional: Bool = false, summary: String? = nil) {
        self.name = name
        self.type = type
        self.defaultValue = defaultValue
        self.optional = optional
        self.summary = summary
    }

    public var displayLabel: String {
        var out = name
        if optional && defaultValue == nil { out += "?" }
        if let type, !type.isEmpty { out += ": \(type)" }
        if let defaultValue, !defaultValue.isEmpty { out += " = \(defaultValue)" }
        return out
    }
}

public struct LoomDocEntry: Equatable {
    public enum Kind: String, Equatable, CaseIterable {
        case pure, action, source, async, view, component, modifier, stdlib, timer, library, state, field, enumCase, type, keyword, token, string, value

        public var badgeText: String { self == .enumCase ? "enum" : rawValue }
    }

    public let name: String
    public let qualifiedName: String
    public let kind: Kind
    public let parameters: [LoomParameterDoc]
    public let returnType: String?
    public let access: LoomAccess?
    public let permission: String?
    public let summary: String
    public let insertTemplate: String?

    public init(name: String, qualifiedName: String, kind: Kind, parameters: [LoomParameterDoc], returnType: String?, access: LoomAccess?, permission: String?, summary: String, insertTemplate: String?) {
        self.name = name
        self.qualifiedName = qualifiedName
        self.kind = kind
        self.parameters = parameters
        self.returnType = returnType
        self.access = access
        self.permission = permission
        self.summary = summary
        self.insertTemplate = insertTemplate
    }

    public var trustDisplay: String? {
        if let permission, !permission.isEmpty {
            if let access, access != .public {
                return "\(permission) · \(access.name)"
            }
            return permission
        }
        return access?.name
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

public struct LoomBrowserSearch {
    public init() {}
}

public struct LoomCompletionData {
    public var moduleResolver: Int?
    public init() {}
}

public enum LoomCompletionItem {
    public enum Kind { case view, source, component, async, modifier, token, action, state, field, keyword, timer, function, pure, string, value, enumCase, library, type }
}

public enum LoomCompletion {
    nonisolated(unsafe) public static var sections: [LoomBrowserSection] = []

    package static func browserSections(source: String, data: LoomCompletionData, query: String, filter: LoomBrowserFilter, search: inout LoomBrowserSearch) -> [LoomBrowserSection] {
        sections
    }
}

import Foundation
import LoomCore

public struct LoomParameterDoc: Equatable {
    public let name: String
    public let type, defaultValue: String?
    public let optional: Bool
    public let summary: String?

    public init(name: String, type: String? = nil, defaultValue: String? = nil, optional: Bool = false, summary: String? = nil) {
        (self.name, self.type, self.defaultValue) = (name, type, defaultValue)
        (self.optional, self.summary) = (optional, summary)
    }

    public var displayLabel: String {
        var out = name
        if optional && defaultValue == nil { out += "?" }
        if let type, !type.isEmpty { out += ": \(type)" }
        if let defaultValue, !defaultValue.isEmpty { out += " = \(defaultValue)" }
        return out
    }
}

public enum LoomDocSource: Equatable {
    case document(NSRange)
    case module(path: String, symbol: String)
    case prelude(symbol: String, range: NSRange, snippet: String)
    case languageDoc(topic: String, section: String)
    case library(name: String, function: String?)
}

public struct LoomDocEntry: Equatable {
    public enum Kind: String, Equatable, CaseIterable {
        case pure, action, source, async, view, component, modifier, stdlib, timer
        case library, state, field, enumCase, type, keyword, token, string, value

        public var badgeText: String { self == .enumCase ? "enum" : rawValue }
    }

    public let name, qualifiedName: String
    public let category: String
    public let kind: Kind
    public let signature: String
    public let parameters: [LoomParameterDoc]
    public let returnType, returnShape: String?
    public let access: LoomAccess?
    public let permission: String?
    public let summary, detail: String
    public let example, insertTemplate: String?
    public let sourceLocation: LoomDocSource?

    public init(name: String, qualifiedName: String? = nil, category: String, kind: Kind, signature: String, parameters: [LoomParameterDoc] = [], returnType: String? = nil, returnShape: String? = nil, access: LoomAccess? = nil, permission: String? = nil, summary: String, detail: String? = nil, example: String? = nil, insertTemplate: String? = nil, sourceLocation: LoomDocSource? = nil) {
        self.name = name
        self.qualifiedName = qualifiedName ?? name
        self.category = category
        self.kind = kind
        self.signature = signature
        self.parameters = parameters
        (self.returnType, self.returnShape) = (returnType, returnShape)
        (self.access, self.permission) = (access, permission)
        self.summary = summary
        self.detail = detail ?? summary
        (self.example, self.insertTemplate) = (example, insertTemplate)
        self.sourceLocation = sourceLocation
    }

    public var trustDisplay: String? {
        guard let permission, !permission.isEmpty else { return access?.name }
        guard let access, access != .public else { return permission }
        return "\(permission) · \(access.name)"
    }

    public var formattedDocumentation: String {
        var lines = [signature]
        var meta: [String] = [kind.badgeText]
        if let trustDisplay { meta.append(trustDisplay) }
        if !category.isEmpty { meta.append(category) }
        lines.append(meta.joined(separator: " · "))
        if !detail.isEmpty {
            lines += ["", detail]
        }
        if !parameters.isEmpty {
            lines += ["", "Parameters:"]
            for p in parameters {
                var row = "• \(p.displayLabel)"
                if let ps = p.summary, !ps.isEmpty { row += " — \(ps)" }
                lines.append(row)
            }
        }
        if let returnType, !returnType.isEmpty {
            lines += ["", "Returns: \(returnType)"]
            if let returnShape, !returnShape.isEmpty {
                lines.append("Shape: \(returnShape)")
            }
        } else if let returnShape, !returnShape.isEmpty {
            lines += ["", "Shape: \(returnShape)"]
        }
        if let example, !example.isEmpty {
            lines += ["", "Example:"]
            lines.append(example)
        }
        return lines.joined(separator: "\n")
    }
}

public struct LoomSignatureHelp: Equatable {
    public let name, signature: String
    public let parameters: [LoomParameterDoc]
    public let activeParameter: Int
    public let summary: String
    public let doc: LoomDocEntry?
}

public struct LoomDocSection: Equatable {
    public var id, title: String
    public var kind, names: String
    public var keywords, text: String
    public var prior: Double

    public init(id: String, title: String, kind: String, names: String = "", keywords: String = "", text: String, prior: Double = 1) {
        self.id = id
        self.title = title
        self.kind = kind
        self.names = names
        self.keywords = keywords
        self.text = text
        self.prior = prior
    }
}

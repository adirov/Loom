import Foundation
import LoomCore

struct LoomSearchStyleKey<Color: Equatable>: Equatable {
    var background: Color
    var text: Color
    var placeholder: Color
    var icon: Color?
    var tint: Color?
    var isDark: Bool
    var title: String
}

enum LoomSearchEditorEvent: String {
    case pointer
    case accessibility
    case became
    case resigned
    case editingBegan
    case editingEnded
    case windowDetached
    case cancel

    func route(to policy: LoomRule, model: LoomSearchFieldModel, responder: Bool) -> LoomSearchEditorAction? {
        let event: [Value] = [.string(rawValue), .bool(model.state == .focus), .bool(model.hasText), .bool(model.hasTokens), .bool(responder)]
        return LoomSearchEditorAction(policy.run("searchEditorEvent", event, reading: "editorAction"))
    }
}

enum LoomSearchEditorAction: Equatable {
    case change(LoomSearchFieldState, animated: Bool)
    case refocus
    case clear

    init?(_ value: Value?) {
        guard case let .record(action)? = value else { return nil }
        let animated = action["animated"] == .bool(true)
        switch action["name"]?.asString {
        case "activate": self = .change(.focus, animated: animated)
        case "refocus": self = .refocus
        case "dismiss": self = .change(.none, animated: animated)
        case "clear": self = .clear
        default: return nil
        }
    }
}

struct LoomSearchChromeState {
    private var loomFacts: Value = .null

    static func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: CharacterSet(charactersIn: "\r"))
    }

    enum TypedText: Equatable {
        case editor(publish: Bool)
        case focused(hidePlaceholder: Bool)
        case unfocused(hidePlaceholder: Bool, shown: Bool)
    }

    static func typedText(_ model: LoomSearchFieldModel, editorOnly: Bool, changing: Bool) -> TypedText {
        if editorOnly { return .editor(publish: !changing) }
        if model.state == .none { return .unfocused(hidePlaceholder: model.hasText, shown: !model.isEmpty) }
        return .focused(hidePlaceholder: model.hasText)
    }

    mutating func update(model: LoomSearchFieldModel, layout: LoomSearchFieldLayout, isLeftOriented: Bool,
                         placeholder: String, icon: String, clear: String, background: String, radius: CGFloat, spinnerColor: String) -> Value? {
        let value: Value = .record([
            "focused": .bool(model.state == .focus), "leftOriented": .bool(isLeftOriented),
            "hasText": .bool(model.hasText), "hasTokens": .bool(model.hasTokens),
            "loading": .bool(model.isLoading), "clearHidden": .bool(model.isClearHidden),
            "tokensWidth": .double(layout.tokensWidth), "inset": .double(LoomSearchFieldLayout.inset), "leftInset": .double(LoomSearchFieldLayout.inset),
            "placeholder": .string(placeholder),
            "placeholderW": .double(layout.placeholderSize.width), "placeholderH": .double(layout.placeholderSize.height),
            "icon": .string(icon), "iconW": .double(layout.searchImageSize.width),
            "iconH": .double(layout.searchImageSize.height),
            "clear": .string(clear), "clearW": .double(layout.clearSize.width), "clearH": .double(layout.clearSize.height),
            "background": .string(background), "radius": .double(radius),
            "spinnerColor": .string(spinnerColor),
        ])
        guard value != loomFacts else { return nil }
        loomFacts = value
        return value
    }
}

final class LoomSearchImages: LoomImageSource {
    private var images: [String: LoomPixelImage] = [:]
    private var revision = 0
    private(set) var search = ""
    private(set) var clear = ""
    private(set) var placeholder = ""

    func update(search: LoomPixelImage, clear: LoomPixelImage, placeholder: LoomPixelImage?) {
        revision += 1
        self.search = "loom.search.icon.\(revision)"
        self.clear = "loom.search.clear.\(revision)"
        self.placeholder = placeholder == nil ? "" : "loom.search.placeholder.\(revision)"
        images = [self.search: search, self.clear: clear]
        images[self.placeholder] = placeholder
    }

    func handles(_ name: String) -> Bool { name.hasPrefix("loom.search.") }

    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
        update(images[name], false)
        return nil
    }
}

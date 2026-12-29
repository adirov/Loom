import CLoomBridge
import Foundation

public enum LoomSearchFieldState: Equatable, Sendable {
    case none
    case focus
}

public struct LoomSearchFieldSnapshot: Equatable, Sendable {
    public var state: LoomSearchFieldState
    public var query: String
    public var responder: Bool

    public init(state: LoomSearchFieldState, query: String, responder: Bool) {
        self.state = state
        self.query = query
        self.responder = responder
    }

    public static func reported(state: LoomSearchFieldState, text: String, responder: Bool) -> LoomSearchFieldSnapshot {
        LoomSearchFieldSnapshot(state: state, query: LoomSearchFieldText.trim(text, focused: state == .focus), responder: responder)
    }
}

public enum LoomSearchFieldText {
    public static func query(_ text: String) -> String { trim(text) }
    public static func singleLine(_ text: String) -> String { trim(text, single: true) }

    fileprivate static func trim(_ text: String, single: Bool = false, focused: Bool = true) -> String {
        let bytes = Array(text.utf8)
        let span = loom_search_trim(bytes, bytes.count, single, focused)
        if span.length == bytes.count { return text }
        return String(decoding: bytes[span.start..<(span.start + span.length)], as: UTF8.self)
    }
}

public struct LoomSearchFieldReplacement: Equatable {
    public let insertsAtStart: Bool
    public let isBlank: Bool
    public let isNewline: Bool
    public let fieldIsEmpty: Bool
    public let isAccepted: Bool

    public init(_ replacement: String?, range: NSRange, fieldIsEmpty: Bool) {
        let bytes = Array((replacement ?? "").utf8)
        let result = loom_search_replacement(bytes, bytes.count, replacement != nil, range.location, range.length, fieldIsEmpty)
        (insertsAtStart, isBlank, isNewline) = (result.atStart, result.blank, result.newline)
        (self.fieldIsEmpty, isAccepted) = (fieldIsEmpty, result.accepted)
    }
}

public struct LoomSearchFieldBinding: Equatable {
    public private(set) var text = ""

    public init() {}

    public mutating func edited(_ text: String) -> Bool {
        guard text != self.text else { return false }
        self.text = text
        return true
    }

    public mutating func received(_ text: String, fieldText: String, state: LoomSearchFieldState, isResponder: Bool) -> (replaces: Bool, closes: Bool) {
        guard edited(text) else { return (false, false) }
        let actions = loom_search_changes(LoomSearchFieldText.query(fieldText) == text, text.isEmpty, state == .focus, isResponder)
        return (actions.replaces, actions.closes)
    }
}

public struct LoomSearchFieldCaretMove: Equatable {
    public let selection: NSRange
    public let anchor: Int?
    public let head: Int

    package static func step(of command: String) -> (right: Bool, extending: Bool)? {
        let bytes = Array(command.utf8.prefix(32)), action = loom_search_step(bytes, bytes.count)
        return action == 0 ? nil : (action == 2 || action == 4, action >= 3)
    }

    public init(from selection: NSRange, anchor: Int?, forward: Bool, extending: Bool, neighbor: (Int) -> Int?) {
        func move(_ next: Int) -> LoomSearchMove {
            loom_search_move(selection.location, selection.length, anchor ?? -1, forward, extending, next)
        }
        var result = move(-1)
        if result.moving >= 0, let next = neighbor(result.moving) { result = move(next) }
        self.selection = NSRange(location: result.location, length: result.length)
        self.anchor = result.anchor < 0 ? nil : result.anchor
        head = result.head
    }
}

public struct LoomSearchFieldModel: Equatable, Sendable {
    public enum Cancellation: Equatable, Sendable {
        case clear
        case close
    }

    public enum Release: UInt8, Sendable {
        case ignore
        case cancel
        case focus
        case refocus
    }

    public var state: LoomSearchFieldState
    public var hasText: Bool
    public var hasTokens: Bool
    public var isLoading: Bool
    public var isClearHidden: Bool
    public var isBare: Bool

    public init(state: LoomSearchFieldState = .none, hasText: Bool = false, hasTokens: Bool = false, isLoading: Bool = false, isClearHidden: Bool = false, isBare: Bool = false) {
        self.state = state
        self.hasText = hasText
        self.hasTokens = hasTokens
        self.isLoading = isLoading
        self.isClearHidden = isClearHidden
        self.isBare = isBare
    }

    package var flags: LoomSearchFlags {
        .init(focused: state == .focus, text: hasText, tokens: hasTokens, loading: isLoading, hidden: isClearHidden, bare: isBare)
    }

    public var isEmpty: Bool { loom_search_visibility(flags).empty }
    public var showsText: Bool { loom_search_visibility(flags).text }
    public var showsSpinner: Bool { loom_search_visibility(flags).spinner }
    public var showsClear: Bool { loom_search_visibility(flags).clear }
    public var cancellation: Cancellation { loom_search_visibility(flags).clears ? .clear : .close }

    public func pressesClear(at point: CGPoint, in layout: LoomSearchFieldLayout, scale: CGFloat) -> Bool {
        loom_search_press(flags, point.x, point.y, layout.metrics, scale)
    }

    public func release(at point: CGPoint, pressedClear: Bool, isResponder: Bool, in layout: LoomSearchFieldLayout, scale: CGFloat) -> Release {
        Release(rawValue: loom_search_release(flags, point.x, point.y, pressedClear, isResponder, layout.metrics, scale)) ?? .ignore
    }
}

public struct LoomSearchFieldLayout: Equatable {
    public struct BareInsets: Equatable {
        public var left: CGFloat
        public var right: CGFloat

        public init(left: CGFloat, right: CGFloat) {
            self.left = left
            self.right = right
        }
    }

    public static let inset: CGFloat = 10
    public static let iconSize = CGSize(width: 20, height: 20)
    public static let spinnerSize = CGSize(width: 18, height: 18)

    public var size: CGSize { didSet { frames = loom_search_frames(metrics) } }
    public var placeholderSize: CGSize { didSet { frames = loom_search_frames(metrics) } }
    public var searchImageSize: CGSize { didSet { frames = loom_search_frames(metrics) } }
    public var clearSize: CGSize { didSet { frames = loom_search_frames(metrics) } }
    public var tokensWidth: CGFloat { didSet { frames = loom_search_frames(metrics) } }
    public var alignsLeft: Bool { didSet { frames = loom_search_frames(metrics) } }
    public var bareInsets: BareInsets? { didSet { frames = loom_search_frames(metrics) } }
    private var frames = LoomSearchFrames()

    public init(size: CGSize, placeholderSize: CGSize, searchImageSize: CGSize, clearSize: CGSize, tokensWidth: CGFloat = 0, alignsLeft: Bool = false, bareInsets: BareInsets? = nil) {
        self.size = size
        self.placeholderSize = placeholderSize
        self.searchImageSize = searchImageSize
        self.clearSize = clearSize
        self.tokensWidth = tokensWidth
        self.alignsLeft = alignsLeft
        self.bareInsets = bareInsets
        frames = loom_search_frames(metrics)
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.size == rhs.size && lhs.placeholderSize == rhs.placeholderSize && lhs.searchImageSize == rhs.searchImageSize
            && lhs.clearSize == rhs.clearSize && lhs.tokensWidth == rhs.tokensWidth && lhs.alignsLeft == rhs.alignsLeft && lhs.bareInsets == rhs.bareInsets
    }

    fileprivate var metrics: LoomSearchMetrics {
        .init(width: size.width, height: size.height, promptWidth: placeholderSize.width, promptHeight: placeholderSize.height,
              iconWidth: searchImageSize.width, iconHeight: searchImageSize.height, clearWidth: clearSize.width, clearHeight: clearSize.height,
              tokens: tokensWidth, leading: Double(bareInsets?.left ?? 0), trailing: Double(bareInsets?.right ?? 0), left: alignsLeft, bare: bareInsets != nil)
    }

    public var textInset: CGFloat { frames.inset }
    public var holderFrame: CGRect { frames.holder.searchRect }
    public var iconFrame: CGRect { frames.icon.searchRect }
    public var placeholderFrame: CGRect { frames.prompt.searchRect }
    public var inputFrame: CGRect { frames.input.searchRect }
    public var spinnerFrame: CGRect { frames.spinner.searchRect }
    public func clearFrame(scale: CGFloat) -> CGRect { loom_search_clear(metrics, scale, false).searchRect }
    public func clearZone(scale: CGFloat) -> CGRect { loom_search_clear(metrics, scale, true).searchRect }
}

private extension LoomControlRect {
    var searchRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

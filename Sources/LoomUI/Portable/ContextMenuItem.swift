import Foundation
import LoomCore
#if !LOOM_PORTABLE
import LoomCoreAnimationCA
#endif

public protocol ContextMenuSource: AnyObject {
    var items: [ContextMenuItem] { get set }
    var parentItem: ContextMenuItem? { get }
    func refresh()
}

open class ContextMenuItem: NSObject {
    public static var disposeContextObject: ((Any) -> Void)?

    public enum State { case on, off }

    public private(set) var entry: LoomMenuEntry
    public var title: String {
        get { entry.title }
        set { entry.title = newValue; redraw() }
    }
    public var isEnabled: Bool {
        get { entry.enabled }
        set { entry.enabled = newValue; redraw() }
    }
    public var isSeparatorItem: Bool { entry.separator }
    public static func separator() -> ContextMenuItem {
        let item = ContextMenuItem("")
        item.entry.separator = true
        item.entry.data = .record(["separator": .bool(true)])
        return item
    }
    public var isHidden = false { didSet { redraw() } }
    public var image: LoomImage? { didSet { redraw() } }
    public var state: State { didSet { redraw() } }
    public var keyEquivalent = "" { didSet { redraw() } }
    public var keyEquivalentModifierMask: LoomModifierFlags = .command { didSet { redraw() } }
    public var childMenu: ContextMenuSource?

    public weak var owningMenu: ContextMenuSource? {
        didSet { if owningMenu !== oldValue, owningMenu != nil { didAttachToMenu() } }
    }

    open func didAttachToMenu() {}

    open override func isEqual(_ object: Any?) -> Bool {
        guard let item = object as? ContextMenuItem else { return false }
        return LoomMenuVisibilityPolicy.equal(item.title, item.state, to: title, state)
    }

    public typealias KeyEquiavalent = LoomContextMenuKeyEquivalent

    open var rowFields: [String: Any] { [:] }

    open func rowEvent(_ name: String, value: Any?) -> Bool { false }

    public var handler: (() -> Void)?, hover: (() -> Void)?
    public var contextObject: Any?

    public var customImage: LoomViewSlot?
    public var itemImage: String? { didSet { redraw() } }
    public var templateImage: LoomImage? { didSet { redraw() } }

    public var destructive: Bool { didSet { redraw() } }

    public func redraw() { owningMenu?.refresh() }

    public var stateOnImage: LoomImage? { didSet { redraw() } }

    public var lockImage: LoomImage? { didSet { redraw() } }

    public let keyEquivalentValue: KeyEquiavalent, titleSpans: Value?, overrideWidth: CGFloat?
    public let removeTail: Bool, locked: Bool

    public init(_ title: String, handler: (() -> Void)? = nil, hover: (() -> Void)? = nil, image: LoomImage? = nil, state: State? = nil, destructive: Bool = false, itemImage: String? = nil, keyEquivalent: KeyEquiavalent = .none, removeTail: Bool = true, overrideWidth: CGFloat? = nil, titleSpans: Value? = nil, locked: Bool = false) {
        (self.handler, self.hover, self.destructive, self.itemImage) = (handler, hover, destructive, itemImage)
        (self.removeTail, self.overrideWidth, keyEquivalentValue) = (removeTail, overrideWidth, keyEquivalent)
        (self.titleSpans, self.locked, self.image, self.state) = (titleSpans, locked, image, state ?? .off)
        entry = LoomMenuEntry(title: LoomMenuVisibilityPolicy.title(title, removeTail: removeTail))
        super.init()
    }

    deinit { if let contextObject { Self.disposeContextObject?(contextObject) } }
}

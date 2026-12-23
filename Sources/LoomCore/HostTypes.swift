import LoomGeometry

public protocol LoomFocusTarget: AnyObject {}

public protocol LoomHost: AnyObject {
    var frame: CGRect { get set }
    var bounds: CGRect { get }
    var isHidden: Bool { get set }
    var childHosts: [LoomHost] { get }
    func removeFromSuperview()
}

public protocol LoomHostWindow: AnyObject {
    var frame: CGRect { get }
    var windowNumber: Int { get }
    var backingScaleFactor: CGFloat { get }
    var isKeyWindow: Bool { get }
    var focusTarget: LoomFocusTarget? { get }
    func convertPoint(toScreen point: CGPoint) -> CGPoint
    func convertPoint(fromScreen point: CGPoint) -> CGPoint
    func makeKeyAndOrderFront(_ sender: Any?)
}

public protocol LoomHostLayer: AnyObject {
    var frame: CGRect { get set }
    var bounds: CGRect { get set }
    var isHidden: Bool { get set }
    func removeFromSuperlayer()
}

public protocol LoomHostHolder: AnyObject {
    var nativeHost: LoomHost { get }
}

public protocol LoomFocusTargetHolder: AnyObject {
    var focusTarget: LoomFocusTarget? { get }
}

public protocol LoomHostLayerHolder: AnyObject {
    var nativeContent: LoomHostLayer { get }
    func attached(to host: LoomHost?)
}

public extension LoomHostLayerHolder {
    func attached(to host: LoomHost?) {}
}

package protocol LoomFocusHost: LoomHost, LoomFocusTarget {
    var frameWindow: LoomHostWindow? { get }
    var isHiddenOrHasHiddenAncestor: Bool { get }
    func isInside(_ host: LoomHost) -> Bool
}

package protocol LoomSecretTextHost: LoomHost, LoomFocusTarget {
    var stringValue: String { get set }
}

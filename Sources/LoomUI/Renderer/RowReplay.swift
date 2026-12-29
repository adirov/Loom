import LoomCore

final class PictureSlot {
    weak var pass: AnyObject?, host: AnyObject?
    static func generation(_ item: Element) -> ObjectIdentifier? {
        guard let slot = item.renderObject as? PictureSlot, slot.pass != nil else { return nil }
        return slot.host.map(ObjectIdentifier.init)
    }
}

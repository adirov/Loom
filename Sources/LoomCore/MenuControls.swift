import CLoomBridge
import Foundation

public struct LoomMenuSlider: Equatable {
    public let min: Double, max: Double, value: Double, mid: Double?
    public let icon: String, iconOff: String, onChange: String?

    public init(min: Double, max: Double, value: Double, mid: Double? = nil, icon: String = "", iconOff: String = "", onChange: String? = nil) {
        (self.min, self.max, self.value, self.mid, self.icon, self.iconOff, self.onChange) = (min, max, value, mid, icon, iconOff, onChange)
    }

    public var isSpeed: Bool { icon == "menu_speed" }
    public var middle: Double { loom_menu_slider(min, max, value, mid != nil, mid ?? 0).middle }

    public static func parse(_ value: Value) -> LoomMenuSlider? {
        guard case let .record(fields) = value else { return nil }
        let low = fields["min"]?.asFiniteDouble ?? 0, high = fields["max"]?.asFiniteDouble ?? 1
        let rawMid = fields["mid"]?.asFiniteDouble, rawValue = fields["value"]?.asFiniteDouble
        let b = loom_menu_slider(low, high, rawValue ?? .nan, rawMid != nil, rawMid ?? 0)
        guard b.valid else { return nil }
        let mid = rawMid == nil ? nil : b.middle
        let icon = fields["icon"]?.text ?? "", off = fields["iconOff"]?.text ?? fields["mutedIcon"]?.text ?? ""
        return LoomMenuSlider(min: low, max: high, value: b.value, mid: mid, icon: icon, iconOff: off.isEmpty ? icon : off, onChange: fields["onChange"]?.asString.flatMap { $0.isEmpty ? nil : $0 })
    }
}

public struct LoomMenuTile: Equatable {
    public enum Kind: Equatable { case media, image, icon }
    public let id: Value, label: String, source: String, kind: Kind, size: Double

    public init(id: Value, label: String, source: String, kind: Kind, size: Double) {
        (self.id, self.label, self.source, self.kind, self.size) = (id, label, source, kind, size)
    }

    public static func parseStrip(_ value: Value?) -> [LoomMenuTile] {
        guard let list = value?.asList else { return [] }
        let sources: [(String, Kind)] = [("media", .media), ("image", .image), ("icon", .icon)]
        return list.compactMap { entry -> LoomMenuTile? in
            guard case let .record(fields) = entry else { return nil }
            let id = fields["id"] ?? .null
            let found = sources.compactMap { k, kind -> (Kind, String)? in guard let t = fields[k]?.text, !t.isEmpty else { return nil }; return (kind, t) }.first ?? (.media, "")
            guard id != .null || !found.1.isEmpty else { return nil }
            let raw = fields["size"]?.asFiniteDouble
            let size = loom_menu_tile_size(raw ?? .nan)
            return LoomMenuTile(id: id, label: fields["label"]?.text ?? "", source: found.1, kind: found.0, size: size)
        }
    }
}

public struct LoomMenuAnchorPlacement: Equatable {
    public let trailingAnchor: String, anchorX: Double, anchorY: Double
    public init(trailingAnchor: String, anchorX: Double, anchorY: Double) { (self.trailingAnchor, self.anchorX, self.anchorY) = (trailingAnchor, anchorX, anchorY) }
    public static func parse(_ fields: [String: Value]) -> LoomMenuAnchorPlacement? {
        guard let id = fields["trailingAnchor"]?.asString, !id.isEmpty else { return nil }
        return LoomMenuAnchorPlacement(trailingAnchor: id, anchorX: fields["anchorX"]?.asFiniteDouble ?? 0, anchorY: fields["anchorY"]?.asFiniteDouble ?? 0)
    }
}

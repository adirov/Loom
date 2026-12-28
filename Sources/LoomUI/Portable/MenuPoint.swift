import CLoomBridge
import Foundation
import LoomCore

protocol LoomMenuPointHost {
    func absoluteFrame(_ e: Element) -> CGRect
    func menuSegments(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])?
    func tapModifiers(onPress: Bool) -> Value
}

extension LoomMenuPointHost {
    func menuPointArguments(_ e: Element, at point: CGPoint) -> [Value] {
        let frame = absoluteFrame(e)
        return [.double(Double(point.x - frame.minX)), .double(Double(point.y - frame.minY)), .double(Double(point.x)), .double(Double(point.y)), .int(segmentIndex(e, at: point))]
    }
    func segmentIndex(_ e: Element, at point: CGPoint) -> Int {
        guard e.kind == .segments, let segments = menuSegments(e, at: point) else { return -1 }
        return loom_menu_segment(segments.x, segments.slots.map(LoomControlRect.init), segments.slots.count)
    }
    func tapPointArguments(_ e: Element, _ local: CGPoint?) -> [Value] {
        guard e.style.tapPoint else { return [] }
        let frame = absoluteFrame(e), mod = tapModifiers(onPress: e.style.tapOnPress)
        let p = loom_menu_point(.init(frame), local != nil, Double(local?.x ?? 0), Double(local?.y ?? 0))
        return [.double(p.x), .double(p.y), .double(p.width), .double(p.height), mod]
    }
    func menuPoint(_ element: Element, at local: CGPoint?) -> CGPoint {
        let frame = absoluteFrame(element)
        let p = loom_menu_point(.init(frame), local != nil, Double(local?.x ?? 0), Double(local?.y ?? 0))
        return CGPoint(x: p.width, y: p.height)
    }
}

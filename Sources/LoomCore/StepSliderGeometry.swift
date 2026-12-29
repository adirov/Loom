import CLoomBridge
import Foundation

public struct LoomStepOption: Equatable {
    public let title: String
    public let image: String
    public let label: String

    public static func read(_ steps: Value) -> [LoomStepOption] {
        (steps.asList ?? []).map { step in
            guard case let .record(fields) = step else { return LoomStepOption(title: step.text, image: "", label: step.text) }
            let title = fields["title"]?.text ?? ""
            return LoomStepOption(title: title, image: fields["image"]?.text ?? "", label: fields["label"]?.text ?? title)
        }
    }

    public static func markers(_ value: Value) -> [CGFloat] {
        guard let list = value.asList, list.count == 2, let low = list[0].asDouble, let high = list[1].asDouble else { return [] }
        return [CGFloat(low), CGFloat(high)]
    }
}

public struct LoomStepSliderPalette<Color: Equatable>: Equatable {
    public let accent, gray, text, secondary, card, border: Color

    public init(_ style: ElementStyle, resolve: (ColorRef?, String) -> Color) {
        accent = resolve(style.tint, "accent")
        gray = resolve(style.offTint, "secondary")
        text = resolve(.token("text"), "text")
        secondary = resolve(.token("secondary"), "secondary")
        card = resolve(.token("card"), "card")
        border = resolve(.token("separator"), "separator")
    }
}

public struct LoomStepSliderGeometry: Equatable {
    public static let thumbSize = CGSize(width: 32, height: 20)
    public static let liftedThumbSize = CGSize(width: 46, height: 28)
    public static let dot: CGFloat = 4

    public let size: CGSize
    public let count: Int
    package let markerWidths: [CGFloat]
    let track: LoomStepTrack

    public init(size: CGSize, count: Int, insets: Insets, titled: Bool, markerWidths: [CGFloat], scale: CGFloat) {
        self.size = size
        self.count = count
        self.markerWidths = markerWidths
        let edges = LoomStepEdges(leading: insets.leading, trailing: insets.trailing, top: insets.top, bottom: insets.bottom)
        let markers = markerWidths.map { Double($0) }
        track = loom_step_track(Self.point(size), count, edges, titled, markers, markers.count, scale)
    }

    public static func == (a: LoomStepSliderGeometry, b: LoomStepSliderGeometry) -> Bool {
        a.size == b.size && a.count == b.count && a.markerWidths == b.markerWidths && loom_step_same(a.track, b.track)
    }

    private static func point(_ size: CGSize) -> LoomVectorPoint { LoomVectorPoint(x: size.width, y: size.height) }
    static func rect(_ r: LoomControlRect) -> CGRect { CGRect(x: r.x, y: r.y, width: r.width, height: r.height) }

    public var minX: CGFloat { track.minX }
    package var lineWidth: CGFloat { track.lineWidth }
    public var per: CGFloat { track.per }
    package var lineEnd: CGFloat { minX + lineWidth }

    public var marks: Range<Int> { 0..<loom_step_marks(track) }

    public var titleStride: Int { loom_step_stride(track) }

    public func center(_ index: Int) -> CGFloat { loom_step_center(track, index) }

    public static func index(of value: Double, count: Int) -> Int { loom_step_index(value, count) }

    package func centerX(at position: CGFloat) -> CGFloat { loom_step_center_at(track, position) }

    public static func isPassed(_ index: Int, at position: CGFloat) -> Bool { loom_step_passed(index, position) }

    package func remainder(after position: CGFloat) -> CGFloat { loom_step_remainder(track, position) }

    public func position(atX x: CGFloat) -> CGFloat { loom_step_position(track, x) }

    public var lineRect: CGRect { Self.rect(loom_step_line(track)) }

    public func squareRect(_ index: Int) -> CGRect { Self.rect(loom_step_square(track, index)) }

    public func dotRect(_ index: Int) -> CGRect { Self.rect(loom_step_dot(track, index)) }

    public func markerRect(_ index: Int, size marker: CGSize) -> CGRect { Self.rect(loom_step_marker(track, index, Self.point(marker))) }

    public func captionRect(size caption: CGSize) -> CGRect { Self.rect(loom_step_caption(track, Self.point(caption))) }

    /// The room for the title beside the end title: after the title before it and before the end title, which stays.
    package static func titleRoom(after previous: CGRect, before end: (title: CGRect, image: CGRect?)) -> (min: CGFloat, max: CGFloat) {
        let room = loom_step_title_room(LoomControlRect(previous), LoomControlRect(end.title), LoomControlRect(end.image ?? .zero), end.image != nil)
        return (room.x, room.y)
    }

    /// A title that does not fit in `room` moves towards the start, and gets no width when the room is too small.
    public func titleRects(_ index: Int, title: CGSize, image: CGSize?, room: (min: CGFloat, max: CGFloat)? = nil) -> (title: CGRect, image: CGRect?) {
        let span = room ?? (0, 0)
        let frames = loom_step_title(track, index, Self.point(title), Self.point(image ?? .zero), image != nil, LoomVectorPoint(x: span.min, y: span.max), room != nil)
        return (Self.rect(frames.title), image.map { _ in Self.rect(frames.image) })
    }

    public func thumbRect(at position: CGFloat) -> CGRect { Self.rect(loom_step_thumb(track, position)) }

    package func liftedRect(around rest: CGRect) -> CGRect { Self.rect(loom_step_lifted(LoomControlRect(rest))) }

    public var pressArea: CGRect { Self.rect(loom_step_press_area(track)) }

    public var stepRects: [CGRect] { (0..<track.count).map { Self.rect(loom_step_rect(track, $0)) } }
}

import LoomCore
import LoomGeometry

final class ScrollPaths {
    struct Shift {
        let scaled: Affine
        let move: Affine
        let opacity: Double?
    }

    private weak var scroll: Element?
    private var seen: CGFloat?
    private(set) var moved = false
    var offset: Double? { (scroll?.scrollOffset.y).map(Double.init) }

    func follow(_ screen: Screen) {
        let page = screen.scrollPathPage()
        page?.wakeForReading()
        scroll = page?.runtime.root.firstScrollDescendant
        moved = scroll?.scrollOffset.y != seen
        seen = scroll?.scrollOffset.y
    }

    func shift(of e: Element, _ known: LoomScrollPath?, on layer: CGRect) -> Shift? {
        guard let known, let scroll, let path = known.isMirrored == e.mirroredInParent ? known : LoomScrollPath(e),
              let change = path.change(at: scroll.scrollOffset.y) else { return nil }
        let corner = path.corner(of: layer.size), x = Double(layer.minX + corner.x), y = Double(layer.minY + corner.y), scale = Double(change.scale)
        return Shift(scaled: .translation(-x, -y).then(.scale(scale, scale)).then(.translation(x, y)),
                     move: .translation(Double(change.move.x), Double(change.move.y)), opacity: change.opacity.map { Double($0) })
    }

    func placed(_ e: Element, _ pose: Affine, by known: LoomScrollPath?, in frame: CGRect) -> Affine {
        guard let shift = shift(of: e, known, on: e.layerFrame.offsetBy(dx: -frame.minX, dy: -frame.minY)) else { return pose }
        return shift.scaled.then(pose).then(shift.move)
    }
}

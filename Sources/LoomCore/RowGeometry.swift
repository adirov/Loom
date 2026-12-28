import LoomGeometry

package enum LoomRowGeometry {
    @inline(__always)
    static func stored(_ height: CGFloat) -> CGFloat { height == 0 ? -0.0 : height }

    @inline(__always)
    package static func measured(_ height: CGFloat) -> Bool { height.bitPattern != 0 }

    static func mirrorWidth(_ parent: Element) -> CGFloat {
        parent.kind == .hscroll ? max(parent.contentSize.width, parent.frame.width) : parent.frame.width
    }
}

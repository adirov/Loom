import Foundation
import LoomGeometry

public enum LoomCubeGeometry {
    public static let settleDuration = 0.25

    public static let perspective: LoomTransform3D = {
        var t = LoomTransform3D.identity
        t.m34 = 1.0 / -3500
        return t
    }()

    public static func faceTransform(index: Int, width: CGFloat, direction: CGFloat) -> LoomTransform3D {
        guard index == 1 else { return .identity }
        var t = LoomTransform3D.identity
        if direction > 0 {
            t = t.translatedBy(x: -width, y: 0, z: 0)
            t = t.rotatedBy(angle: -.pi / 2, x: 0, y: 1, z: 0)
        } else {
            t = t.rotatedBy(angle: .pi / 2, x: 0, y: 1, z: 0)
            t = t.translatedBy(x: width, y: 0, z: 0)
        }
        let d = width / 2
        return LoomTransform3D.identity
            .translatedBy(x: -d, y: 0, z: 0)
            .concatenating(t)
            .concatenating(LoomTransform3D.identity.translatedBy(x: d, y: 0, z: 0))
    }

    public static func sublayerTransform(progress: CGFloat, direction: CGFloat, half: CGFloat) -> LoomTransform3D {
        let rotation = LoomTransform3D(rotationAngle: direction * (.pi / 2) * progress, x: 0, y: 1, z: 0)
        let translation = LoomTransform3D.identity.translatedBy(x: direction * half * progress, y: 0, z: -half * progress)
        return rotation.concatenating(translation).concatenating(perspective)
    }

    public static func pivoted(_ t: LoomTransform3D, dx: CGFloat, dy: CGFloat) -> LoomTransform3D {
        guard dx != 0 || dy != 0 else { return t }
        return LoomTransform3D.identity
            .translatedBy(x: -dx, y: -dy, z: 0)
            .concatenating(t)
            .concatenating(LoomTransform3D.identity.translatedBy(x: dx, y: dy, z: 0))
    }

    public static func transform(state: LoomCubeState, face index: Int, at progress: CGFloat, in box: CGRect) -> LoomTransform3D {
        transform(state: state, face: index, at: progress, around: box, in: box)
    }

    public static func transform(state: LoomCubeState, face index: Int, at progress: CGFloat, around face: CGRect, in cube: CGRect) -> LoomTransform3D {
        pivoted(faceTransform(index: index, width: face.width, direction: state.direction), dx: face.midX, dy: face.midY)
            .concatenating(pivoted(sublayerTransform(progress: progress, direction: state.direction, half: cube.width / 2), dx: cube.midX, dy: cube.midY))
    }

    public struct FacePose: Equatable, Sendable {
        public let transform: LoomTransform
        public let opacity: Float
        public let isVisible: Bool

        public init(transform: LoomTransform, opacity: Float, isVisible: Bool) {
            (self.transform, self.opacity, self.isVisible) = (transform, opacity, isVisible)
        }
    }

    public static func container(of e: Element) -> Element? {
        guard !e.kind.isTransparent, let parent = e.layoutParent, parent.style.cube != .null else { return nil }
        return parent
    }

    public static func faces(of container: Element) -> [Element] {
        var faces: [Element] = []
        func collect(_ e: Element) {
            for child in e.children where faces.count < 2 {
                if child.kind.isTransparent { collect(child) } else { faces.append(child) }
            }
        }
        collect(container)
        return faces
    }

    public static func face(of e: Element) -> (container: Element, index: Int)? {
        guard let container = container(of: e), let index = faces(of: container).firstIndex(where: { $0 === e }) else { return nil }
        return (container, index)
    }

    public static func faceState(of e: Element) -> (container: Element, index: Int, state: LoomCubeState)? {
        guard let (container, index) = face(of: e), let state = LoomCubeState(container.style.cube) else { return nil }
        return (container, index, state)
    }

    public static func isFrontFacing(_ transform: LoomTransform) -> Bool {
        transform.a * transform.d - transform.b * transform.c > 1e-12
    }

    public static func facePose(state: LoomCubeState, face index: Int, at progress: CGFloat, around face: CGRect, in cube: CGRect, anchor: CGPoint) -> FacePose {
        let flat = transform(state: state, face: index, at: progress, around: face, in: cube).flattened(around: CGPoint(x: face.midX, y: face.midY))
        var local = LoomTransform(
            a: flat.a, b: flat.b, c: flat.c, d: flat.d,
            tx: flat.a * anchor.x + flat.c * anchor.y + flat.tx - anchor.x,
            ty: flat.b * anchor.x + flat.d * anchor.y + flat.ty - anchor.y
        )
        if abs(local.a - 1) < 1e-9, abs(local.b) < 1e-9, abs(local.c) < 1e-9, abs(local.d - 1) < 1e-9, abs(local.tx) < 1e-9, abs(local.ty) < 1e-9 {
            local = .identity
        }
        let opacity = state.faceOpacity(index, at: progress)
        return FacePose(transform: local, opacity: opacity, isVisible: opacity > 0 && isFrontFacing(flat))
    }
}

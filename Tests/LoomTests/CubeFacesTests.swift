import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class CubeFacesTests: XCTestCase {
    private let frame = CGRect(x: 30, y: 10, width: 200, height: 80)

    private func cube(_ fields: [String: Value]) throws -> LoomCubeState { try XCTUnwrap(LoomCubeState(.record(LoomRecord(fields)))) }

    private func place(_ p: CGPoint, _ t: LoomTransform3D) -> CGPoint {
        let w = t.m14 * p.x + t.m24 * p.y + t.m44
        return CGPoint(x: (t.m11 * p.x + t.m21 * p.y + t.m41) / w, y: (t.m12 * p.x + t.m22 * p.y + t.m42) / w)
    }

    private func assertEqual(_ a: CGPoint, _ b: CGPoint, _ message: String, line: UInt = #line) {
        XCTAssertEqual(a.x, b.x, accuracy: 1e-6, message, line: line)
        XCTAssertEqual(a.y, b.y, accuracy: 1e-6, message, line: line)
    }

    func testTheShownFaceLiesFlatAtBothEnds() throws {
        for direction in ["left", "right"] {
            let state = try cube(["direction": .string(direction)])
            for face in 0...1 {
                let t = LoomCubeGeometry.transform(state: state, face: face, at: CGFloat(face), in: frame)
                for p in [frame.origin, CGPoint(x: frame.maxX, y: frame.maxY)] { assertEqual(place(p, t), p, "\(direction) \(face)") }
            }
        }
    }

    func testTheFacesShareAnEdgeAllTheWay() throws {
        for (direction, first, second) in [("right", frame.minX, frame.maxX), ("left", frame.maxX, frame.minX)] {
            let state = try cube(["direction": .string(direction)])
            for progress in [0.1, 0.5, 0.9] {
                let turns = (0...1).map { LoomCubeGeometry.transform(state: state, face: $0, at: CGFloat(progress), in: frame) }
                for y in [frame.minY, frame.maxY] {
                    assertEqual(place(CGPoint(x: first, y: y), turns[0]), place(CGPoint(x: second, y: y), turns[1]), "\(direction) \(progress)")
                }
            }
        }
    }

    func testLargerFacesTurnAboutTheBox() throws {
        let state = try cube(["direction": .string("right")]), box = CGRect(x: 80, y: 30, width: 100, height: 40)
        for face in 0...1 {
            let small = LoomCubeGeometry.transform(state: state, face: face, at: 0.4, in: box)
            XCTAssertEqual(LoomCubeGeometry.transform(state: state, face: face, at: 0.4, around: box, in: box), small)
            XCTAssertNotEqual(LoomCubeGeometry.transform(state: state, face: face, at: 0.4, around: frame, in: frame), small)
        }
    }

    func testContainerAndFacesHandleDirectLoopGroupAndConditionalWrappers() throws {
        let source = """
        state on = true
        state show = true
        VStack {
            ZStack {
                for name in ["a", "b", "c"] key name {
                    Rect().id(name)
                }
            }.cube(on ? ["progress": 0.4, "direction": "left"] : nil).id("loopCube")
            ZStack {
                Group {
                    Rect().id("g0")
                }
                if show {
                    VStack {
                        Rect().id("nested")
                    }.id("g1")
                }
            }.cube(["progress": 0.5, "direction": "right"]).id("wrappedCube")
        }
        """
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        let loopCube = try XCTUnwrap(runtime.element("loopCube"))
        let a = try XCTUnwrap(runtime.element("a"))
        let b = try XCTUnwrap(runtime.element("b"))
        let c = try XCTUnwrap(runtime.element("c"))
        XCTAssertTrue(LoomCubeGeometry.container(of: a) === loopCube)
        XCTAssertTrue(LoomCubeGeometry.container(of: b) === loopCube)
        XCTAssertEqual(LoomCubeGeometry.faces(of: loopCube).map(ObjectIdentifier.init), [ObjectIdentifier(a), ObjectIdentifier(b)])
        XCTAssertEqual(LoomCubeGeometry.face(of: a)?.index, 0)
        XCTAssertEqual(LoomCubeGeometry.face(of: b)?.index, 1)
        XCTAssertNil(LoomCubeGeometry.face(of: c))
        XCTAssertEqual(LoomCubeGeometry.faceState(of: a)?.state.direction, -1)
        let forEach = try XCTUnwrap(loopCube.children.first)
        XCTAssertNil(LoomCubeGeometry.container(of: forEach))
        XCTAssertNil(LoomCubeGeometry.face(of: forEach))

        let wrappedCube = try XCTUnwrap(runtime.element("wrappedCube"))
        let g0 = try XCTUnwrap(runtime.element("g0"))
        let g1 = try XCTUnwrap(runtime.element("g1"))
        let nested = try XCTUnwrap(runtime.element("nested"))
        XCTAssertEqual(LoomCubeGeometry.faces(of: wrappedCube).map(ObjectIdentifier.init), [ObjectIdentifier(g0), ObjectIdentifier(g1)])
        XCTAssertEqual(LoomCubeGeometry.face(of: g0)?.index, 0)
        XCTAssertEqual(LoomCubeGeometry.face(of: g1)?.index, 1)
        XCTAssertNil(LoomCubeGeometry.container(of: nested))
        XCTAssertNil(LoomCubeGeometry.face(of: nested))

        runtime.set("on", .bool(false))
        runtime.flush()
        XCTAssertNil(LoomCubeGeometry.container(of: a))
        XCTAssertNil(LoomCubeGeometry.face(of: a))
        XCTAssertNil(LoomCubeGeometry.faceState(of: a))
        XCTAssertEqual(LoomCubeGeometry.faces(of: loopCube).map(ObjectIdentifier.init), [ObjectIdentifier(a), ObjectIdentifier(b)])
    }

    func testFacePoseReturnsFlatIdentityAtEndsAndHidesBackfaces() throws {
        let state = try cube(["direction": .string("left")])
        let box = CGRect(x: 270, y: 20, width: 360, height: 640)
        let anchor = CGPoint(x: 450, y: 350)
        let start0 = LoomCubeGeometry.facePose(state: state, face: 0, at: 0, around: box, in: box, anchor: anchor)
        XCTAssertEqual(start0.transform, .identity)
        XCTAssertEqual(start0.opacity, 1, accuracy: 1e-6)
        XCTAssertTrue(start0.isVisible)

        let start1 = LoomCubeGeometry.facePose(state: state, face: 1, at: 0, around: box, in: box, anchor: anchor)
        XCTAssertEqual(start1.opacity, 0, accuracy: 1e-6)
        XCTAssertFalse(start1.isVisible)

        let edge1 = LoomCubeGeometry.facePose(state: state, face: 1, at: 0.01, around: box, in: box, anchor: anchor)
        XCTAssertGreaterThan(edge1.opacity, 0)
        XCTAssertFalse(edge1.isVisible)

        let end1 = LoomCubeGeometry.facePose(state: state, face: 1, at: 1, around: box, in: box, anchor: anchor)
        XCTAssertEqual(end1.transform, .identity)
        XCTAssertEqual(end1.opacity, 1, accuracy: 1e-6)
        XCTAssertTrue(end1.isVisible)

        let end0 = LoomCubeGeometry.facePose(state: state, face: 0, at: 1, around: box, in: box, anchor: anchor)
        XCTAssertEqual(end0.opacity, 0, accuracy: 1e-6)
        XCTAssertFalse(end0.isVisible)
    }
}

import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class StackFramesTests: XCTestCase {
    func testStackFramesStayTheSame() throws {
        let rt = try loomRuntime(StackFramesFixture.source)
        let le = LoomHostLayout(measurer: ShrinkOrderFixture.Measurer())
        le.placePage(rt, in: CGSize(width: 233, height: 517))
        var out: [String] = []
        func walk(_ e: Element) {
            if !e.kind.isTransparent { out.append("\(e.frame.minX),\(e.frame.minY),\(e.frame.width),\(e.frame.height)") }
            e.children.forEach(walk)
        }
        walk(rt.root)
        XCTAssertEqual(out.joined(separator: ";"), "0.0,0.0,233.0,517.0;0.0,0.0,233.0,3230.0;0.0,1598.0,193.0,34.0;198.0,0.0,0.0,3230.0;203.0,1300.0,0.0,629.0;208.0,1605.0,20.0,20.0;233.0,1615.0,0.0,0.0;0.0,3233.0,232.2,17.0;0.0,0.0,29.2,17.0;33.2,8.0,47.0,0.0;84.2,0.0,96.0,17.0;184.2,0.0,48.0,17.0;0.0,3253.0,232.1,153.0;0.0,0.0,28.0,153.0;36.0,25.0,28.0,102.0;72.0,68.0,124.1,17.0;204.1,59.0,28.0,34.0;0.0,3409.0,233.0,160.0;105.0,0.0,21.9,17.0;116.0,19.0,0.0,27.0;116.0,48.0,0.0,7.0;0.0,57.0,233.0,84.0;0.0,143.0,233.0,17.0;94.0,3572.0,44.5,42.0;0.0,25.0,29.2,17.0;37.2,0.0,7.3,42.0;0.0,0.0,7.3,17.0;0.0,25.0,7.3,17.0;101.0,3617.0,30.0,25.0;7.0,0.0,15.3,25.0;0.0,8.0,30.0,9.0")
    }
}

enum StackFramesFixture {
    static let source = """
    VStack(spacing: 3) {
        HStack(spacing: 5) {
            Text("a long title that will need to shrink a lot").priority(1)
            Text("subtitle that also shrinks")
            Text("third")
            Image("x")
            Spacer()
        }
        HStack(spacing: 4) {
            Text("left")
            Spacer()
            Text("right side").grow(2)
            Rect().fill(.accent).grow()
        }
        HStack {
            Text("one one one one one one one one")
            Text("two two two two two two")
            Text("three three three").priority(2)
            Text("four")
        }
        VStack(spacing: 2) {
            Text("top")
            Spacer()
            Spacer().frame(height: 7)
            Rect().fill(.accent).grow(3)
            Text("bottom").frame(maxWidth: .infinity)
        }.frame(height: 160)
        HStack(alignment: .firstBaseline) {
            Text("base")
            VStack { Text("a") Text("b") }
        }
        ZStack { Text("z").padding(4) Rect().fill(.accent).frame(width: 30, height: 9) }
    }
    """
}

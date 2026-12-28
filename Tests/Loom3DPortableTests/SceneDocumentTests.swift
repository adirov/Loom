import Loom3D
import LoomCompiler
import XCTest

final class SceneDocumentTests: XCTestCase {
    func testADocumentWithARepeatedSceneHostsSeveral() throws {
        XCTAssertFalse(LoomSceneDocument.hostsSeveralScenes(try LoomCompiler.compile("Scene3D(shadows: false) { Mesh(.box) }.frame(height: 100)")))
        XCTAssertTrue(LoomSceneDocument.hostsSeveralScenes(try LoomCompiler.compile("VStack { for i in range(3) key i { Scene3D(shadows: false) { Mesh(.box) }.frame(height: 100) } }")))
    }

    func testAPlainSceneRoutesToNativeMetalWhenAvailable() throws {
        let document = try LoomCompiler.compile("Scene3D(background: \"#000\") { Mesh(.box) }.frame(height: 100)")
        XCTAssertTrue(LoomSceneDocument.routesToNativeMetal(document, nativeSceneAvailable: true))
        XCTAssertFalse(LoomSceneDocument.routesToNativeMetal(document, nativeSceneAvailable: false))
    }

    func testAFileBackedSceneKeepsTheExistingRouting() throws {
        let document = try LoomCompiler.compile("Scene3D(background: \"#000\") { Model(\"star.glb\") }.frame(height: 100)")
        XCTAssertFalse(LoomSceneDocument.routesToNativeMetal(document, nativeSceneAvailable: true))
    }

    func testAPlainSceneNeedsNoNewerPluginEngine() throws {
        XCTAssertNil(LoomSceneDocument.pluginEngine190Feature(try LoomCompiler.compile("Scene3D(background: \"#000\") { Mesh(.box) }.frame(height: 100)")))
    }
}

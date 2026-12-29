import LoomCore
@testable import LoomUI
import XCTest

final class LoomPipelinePolicyTests: XCTestCase {
    func testPixelSnapIsAPresenceCheck() {
        XCTAssertFalse(LoomPipelinePolicy.usesFractionalFrames(requested: false, document: Document()))
        XCTAssertTrue(LoomPipelinePolicy.usesFractionalFrames(requested: true, document: Document()))
        XCTAssertTrue(LoomPipelinePolicy.usesFractionalFrames(requested: false, document: Document(meta: ["pixelSnap": .bool(false)])))
    }

    func testPreparationRequiresTextAndChecksOnlyTextFonts() {
        let font = Prop(.font, .constant(.string("body")))
        var document = Document(nodes: [Node(kind: .rect, props: [font])])
        XCTAssertNil(LoomPipelinePolicy.textPreparationPlan(alreadyStarted: false, document: document))
        document.nodes.append(Node(kind: .text))
        XCTAssertEqual(LoomPipelinePolicy.textPreparationPlan(alreadyStarted: false, document: document), false)
        document.nodes.append(Node(kind: .text, props: [font]))
        XCTAssertEqual(LoomPipelinePolicy.textPreparationPlan(alreadyStarted: false, document: document), true)
        XCTAssertNil(LoomPipelinePolicy.textPreparationPlan(alreadyStarted: true, document: document))
    }

    func testTheScaleIsSetOnlyWhenItChanges() {
        XCTAssertFalse(LoomPipelinePolicy.shouldUpdateScale(current: 2, next: 2))
        XCTAssertTrue(LoomPipelinePolicy.shouldUpdateScale(current: 2, next: 3))
    }

    func testMediaRequiresHostedLayersAndAString() {
        XCTAssertNil(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: false, userInfoValue: "id"))
        XCTAssertNil(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: true, userInfoValue: 1))
        XCTAssertEqual(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: true, userInfoValue: "id"), "id")
    }
}

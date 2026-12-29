import Foundation
@testable import LoomTools
import XCTest

final class PreviewStageLayoutTests: XCTestCase {
    private let bounds = CGSize(width: 900, height: 600)

    func testFitFillsThePaneAtEveryZoom() {
        for zoom: CGFloat in [0.5, 1, 2] {
            let layout = PreviewStageLayout(bounds: bounds, preset: .fit, previewWidth: nil, zoom: zoom)
            XCTAssertEqual(layout.stage, CGRect(origin: .zero, size: bounds))
            XCTAssertEqual(layout.header.height, 0)
            XCTAssertEqual(layout.body, CGRect(origin: .zero, size: bounds))
            XCTAssertEqual(layout.preview.size, CGSize(width: 900 / zoom, height: 600 / zoom))
            XCTAssertEqual(layout.bodyBounds.size, layout.preview.size)
            XCTAssertEqual(layout.corner, 0)
        }
    }

    func testPanelKeepsItsHeaderAboveTheDocument() {
        let layout = PreviewStageLayout(bounds: bounds, preset: .floatingPanel, previewWidth: nil, zoom: 0.5)
        XCTAssertEqual(layout.stage, CGRect(x: 360, y: 173, width: 180, height: 254))
        XCTAssertEqual(layout.header, CGRect(x: 0, y: 0, width: 180, height: 14))
        XCTAssertEqual(layout.body, CGRect(x: 0, y: 14, width: 180, height: 240))
        XCTAssertEqual(layout.preview, CGRect(x: 0, y: 0, width: 360, height: 480))
        XCTAssertEqual(layout.bodyBounds, layout.preview)
        XCTAssertEqual(layout.corner, 14)
        XCTAssertEqual(layout.bodyCorner, 0)
    }

    func testStageLargerThanThePaneStartsAtThePadding() {
        let layout = PreviewStageLayout(bounds: CGSize(width: 300, height: 200), preset: .widgetLarge, previewWidth: nil, zoom: 2)
        XCTAssertEqual(layout.stage, CGRect(x: 18, y: 18, width: 580, height: 640))
        XCTAssertEqual(layout.corner, 18)
        XCTAssertEqual(layout.bodyCorner, 9)
    }

    func testSheetWidthIsLimitedByThePaneOnlyWhenItWasChosen() {
        let narrow = CGSize(width: 336, height: 400)
        let chosen = PreviewStageLayout(bounds: narrow, preset: .wide640, previewWidth: 640, zoom: 2)
        XCTAssertEqual(chosen.preview.size, CGSize(width: 150, height: 182))
        XCTAssertEqual(chosen.stage, CGRect(x: 18, y: 18, width: 300, height: 364))
        XCTAssertEqual(PreviewStageLayout(bounds: narrow, preset: .wide640, previewWidth: nil, zoom: 2).preview.width, 640)
        XCTAssertEqual(PreviewStageLayout(bounds: narrow, preset: .widgetCompact, previewWidth: 640, zoom: 2).preview.width, 290)
    }

    func testTinyPaneStillLaysOutAUsableDocument() {
        for preset in LoomPreviewDevicePreset.allCases {
            let layout = PreviewStageLayout(bounds: .zero, preset: preset, previewWidth: preset.size?.width, zoom: 1)
            XCTAssertGreaterThanOrEqual(layout.preview.width, 120, preset.rawValue)
            XCTAssertGreaterThanOrEqual(layout.preview.height, 120, preset.rawValue)
        }
    }

    func testWidthPicksThePreset() {
        let widths: [(CGFloat, LoomPreviewDevicePreset)] = [(320, .compact320), (380.9, .sheet380), (479.1, .panel480), (640, .wide640), (500, .sheet380), (321, .sheet380)]
        for (width, preset) in widths {
            XCTAssertEqual(PreviewStageLayout.preset(forWidth: width, current: .floatingPanel), preset, "\(width)")
        }
        XCTAssertEqual(PreviewStageLayout.preset(forWidth: nil, current: .panel480), .fit)
        XCTAssertNil(PreviewStageLayout.preset(forWidth: nil, current: .sidePanel), "a device keeps its preset")
    }

    func testZoomIsLimited() {
        XCTAssertEqual([0, 0.5, 1.15, 9].map(PreviewStageLayout.zoom), [0.5, 0.5, 1.15, 2])
    }

    func testInspectorUsesBothEdgesOfAnInvertedTargetAndRoundsHalfPoints() {
        let target = CGRect(x: 125.5, y: 40.5, width: -25, height: -19)
        let size = CGSize(width: 80.5, height: 16)
        XCTAssertEqual(PreviewStageLayout.inspectorLabel(size: size, target: target, in: bounds),
                       CGRect(x: 101, y: 47, width: 81, height: 20))
    }

    func testInspectorLabelStaysInThePane() {
        let label = CGSize(width: 120, height: 16)
        XCTAssertEqual(PreviewStageLayout.inspectorLabel(size: label, target: CGRect(x: 100, y: 200, width: 50, height: 30), in: bounds), CGRect(x: 100, y: 174, width: 120, height: 20))
        XCTAssertEqual(PreviewStageLayout.inspectorLabel(size: label, target: CGRect(x: 100, y: 10, width: 50, height: 30), in: bounds), CGRect(x: 100, y: 46, width: 120, height: 20), "no room above")
        XCTAssertEqual(PreviewStageLayout.inspectorLabel(size: label, target: CGRect(x: 880, y: 0, width: 50, height: 600), in: bounds), CGRect(x: 772, y: 572, width: 120, height: 20))
        XCTAssertEqual(PreviewStageLayout.inspectorLabel(size: CGSize(width: 400, height: 16), target: CGRect(x: -40, y: 200, width: 50, height: 30), in: CGSize(width: 200, height: 600)), CGRect(x: 8, y: 174, width: 184, height: 20))
    }

    func testPerformanceLabelSitsInTheTopRightCorner() {
        XCTAssertEqual(PreviewStageLayout.performanceLabel(width: 100, in: bounds), CGRect(x: 774, y: 8, width: 116, height: 22))
        XCTAssertEqual(PreviewStageLayout.performanceLabel(width: 400, in: CGSize(width: 200, height: 100)), CGRect(x: 8, y: 8, width: 184, height: 22))
    }
}

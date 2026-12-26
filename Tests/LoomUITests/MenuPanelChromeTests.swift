import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MenuPanelChromeTests: XCTestCase {
    private let fill = CGColor(gray: 1, alpha: 1)

    private func panel(_ backdrop: LoomMenuPanel.Backdrop, size: NSSize = NSSize(width: 200, height: 100), configure: (inout Options) -> Void = { _ in }) -> LoomMenuPanel {
        var options = Options()
        configure(&options)
        let content = NSView(frame: .zero)
        content.wantsLayer = true
        let panel = LoomMenuPanel(content: content, backdrop: backdrop, dark: false, fill: fill, scale: 2, cornerRadius: options.cornerRadius, rim: options.rim, shadow: options.shadow, glassHostsContent: options.glassHostsContent, rasterizesVeil: options.rasterizesVeil)
        panel.frame = NSRect(origin: .zero, size: size)
        return panel
    }

    private struct Options {
        var cornerRadius = LoomMenuPanel.cornerRadius
        var rim = true
        var shadow: LoomMenuPanel.Shadow? = .menu
        var glassHostsContent = true
        var rasterizesVeil = true
    }

    private func borderedLayers(_ panel: LoomMenuPanel) -> [CALayer] {
        (panel.layer?.sublayers ?? []).filter { $0.borderWidth > 0 }
    }

    private func shadowLayers(_ panel: LoomMenuPanel) -> [LoomMenuShadowLayer] {
        (panel.layer?.sublayers ?? []).compactMap { $0 as? LoomMenuShadowLayer }
    }

    func testDefaultsKeepTheMenuChrome() {
        for backdrop in [LoomMenuPanel.Backdrop.veil, .blur] {
            let panel = panel(backdrop)
            XCTAssertEqual(panel.radius, 12)
            XCTAssertEqual(panel.layer?.cornerRadius, 12)
            XCTAssertEqual(panel.content.layer?.cornerRadius, 12)
            XCTAssertEqual(borderedLayers(panel).map(\.borderWidth).sorted(), [0.5, 1])
            XCTAssertEqual(shadowLayers(panel).count, 1)
            XCTAssertEqual(panel.layer?.shouldRasterize, backdrop == .veil)
            XCTAssertEqual(panel.content.frame, panel.bounds)
            XCTAssertEqual(panel.content.layer?.masksToBounds, true)
        }
    }

    func testCornerRadiusAppliesToEveryChromeLayer() {
        let panel = panel(.veil) { $0.cornerRadius = 20 }
        XCTAssertEqual(panel.radius, 20)
        XCTAssertEqual(panel.layer?.cornerRadius, 20)
        XCTAssertEqual(panel.content.layer?.cornerRadius, 20)
        XCTAssertEqual(borderedLayers(panel).map(\.cornerRadius).sorted(), [20, 20.5])
    }

    func testRimAndShadowAreOptional() {
        let panel = panel(.blur) { $0.rim = false; $0.shadow = nil }
        XCTAssertTrue(borderedLayers(panel).isEmpty)
        XCTAssertTrue(shadowLayers(panel).isEmpty)
    }

    func testVeilRasterisationCanBeDisabled() {
        XCTAssertEqual(panel(.veil).layer?.shouldRasterize, true)
        XCTAssertEqual(panel(.veil) { $0.rasterizesVeil = false }.layer?.shouldRasterize, false)
    }

    func testBodyRectCollapsesMaterialFillAndContent() throws {
        let panel = panel(.blur)
        let material = try XCTUnwrap(panel.materialView)
        let bar = NSRect(x: 10, y: 5, width: 180, height: 40)
        panel.bodyRect = bar
        XCTAssertEqual(material.frame, bar)
        XCTAssertEqual(panel.content.frame, bar)
        panel.frame = NSRect(x: 0, y: 0, width: 220, height: 120)
        XCTAssertEqual(material.frame, bar)
        XCTAssertEqual(panel.content.frame, bar)
        panel.bodyRect = nil
        XCTAssertEqual(material.frame, panel.bounds)
        XCTAssertEqual(panel.content.frame, panel.bounds)
    }

    func testGlassHostedContentStaysInPanelCoordinatesWhenTheBackdropMoves() throws {
        try XCTSkipUnless(LoomMenuPanel.supportsGlass)
        let panel = panel(.glass)
        let body = NSRect(x: 20, y: 12, width: 150, height: 60)
        panel.bodyRect = body
        for backdrop in [NSRect(x: 5, y: 7, width: 180, height: 85), body, nil] {
            panel.backdropRect = backdrop
            panel.view.layoutSubtreeIfNeeded()
            XCTAssertEqual(panel.content.convert(panel.content.bounds, to: panel.view), body)
            let material = try XCTUnwrap(panel.materialView)
            XCTAssertEqual(material.convert(material.bounds, to: panel.view), backdrop ?? body)
        }
    }

    func testMenuNeverOpensBeneathItsParentWindow() {
        let parent = makeWindow()
        for (level, expected) in [(NSWindow.Level.normal, NSWindow.Level.popUpMenu), (.popUpMenu, .popUpMenu), (.screenSaver, .screenSaver)] {
            parent.level = level
            XCTAssertEqual(LoomMenuWindow(over: parent, dark: false).level, expected)
        }
    }

    func testGlassDismissalRestoresThePreviousMainOrTheEligibleKeyWindow() {
        final class MainWindow: NSWindow {
            var restorations = 0
            override func makeMain() { restorations += 1 }
        }
        let rect = NSRect(x: 200, y: 200, width: 150, height: 90)
        let previous = MainWindow(contentRect: rect, styleMask: .titled, backing: .buffered, defer: false)
        let key = MainWindow(contentRect: rect, styleMask: .titled, backing: .buffered, defer: false)
        let modal = NSPanel(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
        modal.orderFront(nil)
        XCTAssertFalse(modal.canBecomeMain)
        func showMenu() -> LoomMenuWindow {
            let menu = LoomMenuWindow(contentRect: rect, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            menu.show(asMain: true, currentMain: previous)
            return menu
        }
        previous.orderFront(nil)
        key.orderFront(nil)
        defer {
            modal.orderOut(nil)
            previous.orderOut(nil)
            key.orderOut(nil)
        }
        let overModal = showMenu()
        previous.restorations = 0
        key.restorations = 0
        overModal.finishDismissal(active: true, currentMain: overModal, key: modal)
        XCTAssertFalse(overModal.isVisible)
        XCTAssertEqual(previous.restorations, 1)

        let replaced = showMenu()
        replaced.finishDismissal(active: true, currentMain: key, key: key)
        XCTAssertEqual(previous.restorations, 1)
        XCTAssertEqual(key.restorations, 0)

        let overClosingWindow = showMenu()
        previous.orderOut(nil)
        overClosingWindow.finishDismissal(active: true, currentMain: nil, key: key)
        XCTAssertFalse(overClosingWindow.isVisible)
        XCTAssertEqual(key.restorations, 1)
    }

    func testVeilHasNoMaterialView() {
        XCTAssertNil(panel(.veil).materialView)
    }

    func testGlassKeepsContentAsSiblingWhenNotHosted() throws {
        try XCTSkipUnless(LoomMenuPanel.supportsGlass)
        let hosted = panel(.glass)
        XCTAssertEqual(hosted.backdrop, .glass)
        XCTAssertFalse(hosted.content.superview === hosted.view)
        let sibling = panel(.glass) { $0.glassHostsContent = false }
        XCTAssertEqual(sibling.backdrop, .glass)
        XCTAssertTrue(sibling.content.superview === sibling.view)
        XCTAssertEqual(sibling.content.layer?.masksToBounds, true)
    }

    func testTopPanelFrameAccountsForSurfaceInset() {
        let menuFrame = NSRect(x: 100, y: 200, width: 240, height: 300)
        let visibleMenuMaxX = menuFrame.maxX - LoomMenuSurface.inset
        let topSize = NSSize(width: 260, height: 70)
        let frame = LoomMenuPresenter.topPanelFrame(menu: menuFrame, size: topSize, extra: 40)
        XCTAssertEqual(frame.maxX, visibleMenuMaxX + LoomMenuPresenter.topPanelOverlap)
        let outer = LoomMenuPresenter.topPanelFrame(menu: menuFrame, size: topSize, extra: 40, alignsToOuterFrame: true)
        XCTAssertEqual(outer, frame.offsetBy(dx: LoomMenuSurface.inset, dy: 0))
        XCTAssertEqual(frame.minY, menuFrame.maxY - LoomMenuPresenter.topPanelDrop - 40)
        XCTAssertEqual(frame.size, NSSize(width: 260, height: 110))
    }

    @MainActor func testTopPanelExtraStripIsNotTopPanelEventAndClearsKeepOpen() async throws {
        let doc = try LoomCompiler.compile("state items = []\nText(\"Row\")")
        let window = makeWindow(frame: NSRect(x: 200, y: 200, width: 500, height: 400), style: [.titled])
        let anchor = NSView(frame: NSRect(x: 0, y: 0, width: 500, height: 400))
        window.contentView = anchor
        window.orderFront(nil)
        defer { window.orderOut(nil) }

        let topView = NSView(frame: NSRect(x: 0, y: 0, width: 260, height: 60))
        let entry = LoomMenuEntry(title: "Reply", data: .record(LoomRecord(["title": .string("Reply")])))
        let presenter = LoomMenuPresenter(entries: [entry], style: .init(backdrop: .veil, dark: false, fill: fill, rim: false)) { _ in
            LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 200, height: 40))
        }
        presenter.topPanel = LoomMenuPresenter.TopPanel(view: topView, size: topView.frame.size, extra: 40)
        let showEvent = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: NSPoint(x: 200, y: 260), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        presenter.show(event: showEvent, from: anchor)
        defer { presenter.close() }
        let panel = try XCTUnwrap(presenter.levels.first?.surface.panel)
        XCTAssertTrue(borderedLayers(panel).isEmpty)
        XCTAssertEqual(shadowLayers(panel).count, 1)
        let host = try XCTUnwrap(presenter.topPanelWindow)
        let topSuperview = try XCTUnwrap(topView.superview)
        let extraPointInHost = topSuperview.convert(NSPoint(x: 130, y: 10), to: nil)
        LoomMenuPresenter.keepOpenOnNextMouseUp(for: topView)
        let dragOffUp = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: extraPointInHost, modifierFlags: [], timestamp: 0, windowNumber: host.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0))
        _ = presenter.handle(dragOffUp)
        XCTAssertFalse(presenter.isClosed)
        let topPointInHost = topView.convert(NSPoint(x: 130, y: 30), to: nil)
        let clickOnTopUp = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: topPointInHost, modifierFlags: [], timestamp: 0, windowNumber: host.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0))
        let closed = expectation(description: "The top panel closes on the next click")
        presenter.onClose = { closed.fulfill() }
        _ = presenter.handle(clickOnTopUp)
        await fulfillment(of: [closed], timeout: 2)
        XCTAssertTrue(presenter.isClosed)
    }

    private func captureView(_ view: NSView) throws -> NSBitmapImageRep {
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        return rep
    }

    private func saveShot(_ rep: NSBitmapImageRep, named name: String) {
        guard let dir = ProcessInfo.processInfo.environment["LOOM_MENU_SHOT_DIR"] else { return }
        let url = URL(fileURLWithPath: dir).appendingPathComponent(name + ".png")
        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        if let data = rep.representation(using: .png, properties: [:]) {
            try? data.write(to: url)
        }
    }

    func testAppearAndUnfoldGrowFromPointerCornerAcrossAllPlacementsAndButtonAnchor() throws {
        let previousMotion = LoomMenuPanel.motion
        defer { LoomMenuPanel.motion = previousMotion }
        let visible = NSRect(x: 0, y: 0, width: 800, height: 600)
        let menuSize = NSSize(width: 200, height: 100)
        let inset = LoomMenuSurface.inset
        let surfaceSize = NSSize(width: menuSize.width + inset * 2, height: menuSize.height + inset * 2)
        struct Placement {
            let name: String
            let cursor: NSPoint
            let button: NSRect?
            let trailing: Bool
            let bottomAnchor: Bool
            let expectTop: Bool
            let expectLeft: Bool
        }
        let cases: [Placement] = [
            Placement(name: "normal", cursor: NSPoint(x: 200, y: 400), button: nil, trailing: false, bottomAnchor: false, expectTop: true, expectLeft: true),
            Placement(name: "flip-x", cursor: NSPoint(x: 780, y: 400), button: nil, trailing: false, bottomAnchor: false, expectTop: true, expectLeft: false),
            Placement(name: "flip-y", cursor: NSPoint(x: 200, y: 30), button: nil, trailing: false, bottomAnchor: false, expectTop: false, expectLeft: true),
            Placement(name: "flip-both", cursor: NSPoint(x: 780, y: 30), button: nil, trailing: false, bottomAnchor: false, expectTop: false, expectLeft: false),
            Placement(name: "button-below", cursor: NSPoint(x: 10, y: 10), button: NSRect(x: 200, y: 400, width: 40, height: 30), trailing: false, bottomAnchor: false, expectTop: true, expectLeft: true),
            Placement(name: "button-above", cursor: NSPoint(x: 10, y: 10), button: NSRect(x: 200, y: 30, width: 40, height: 30), trailing: false, bottomAnchor: true, expectTop: false, expectLeft: true),
            Placement(name: "button-trailing", cursor: NSPoint(x: 10, y: 10), button: NSRect(x: 350, y: 400, width: 38, height: 30), trailing: true, bottomAnchor: false, expectTop: true, expectLeft: false),
        ]
        func alpha(_ image: NSBitmapImageRep, x: CGFloat, y: CGFloat) -> CGFloat {
            let column = Int(x * CGFloat(image.pixelsWide) / image.size.width)
            let row = Int(y * CGFloat(image.pixelsHigh) / image.size.height)
            return image.colorAt(x: column, y: row)?.usingColorSpace(.sRGB)?.alphaComponent ?? 0
        }
        let x = inset + 20, y = inset + 15
        let right = surfaceSize.width - x, bottom = surfaceSize.height - y
        let samplePoints = [(true, true, x, y), (true, false, right, y), (false, true, x, bottom), (false, false, right, bottom)]
        func checkCorner(_ surface: LoomMenuSurface, _ style: String, _ item: Placement) throws {
            let rep = try captureView(surface.slot.view)
            saveShot(rep, named: "\(style)-\(item.name)")
            for (isTop, isLeft, x, y) in samplePoints {
                let alpha = alpha(rep, x: x, y: y)
                if isTop == item.expectTop && isLeft == item.expectLeft {
                    XCTAssertGreaterThan(alpha, 0.5, "\(style) \(item.name) should grow from expected corner")
                } else {
                    XCTAssertLessThan(alpha, 0.1, "\(style) \(item.name) should not cover opposite corner (\(isTop),\(isLeft))")
                }
            }
            surface.slot.view.removeFromSuperview()
        }
        let solidFill = CGColor(red: 0.1, green: 0.5, blue: 0.9, alpha: 1)
        let window = makeWindow(frame: NSRect(origin: .zero, size: NSSize(width: 300, height: 200)))
        let root = NSView(frame: NSRect(origin: .zero, size: NSSize(width: 300, height: 200)))
        root.wantsLayer = true
        window.contentView = root

        for item in cases {
            let origin: NSPoint
            if let button = item.button {
                if item.trailing {
                    origin = NSPoint(x: button.maxX - menuSize.width - inset, y: button.minY - surfaceSize.height + inset)
                } else if item.bottomAnchor {
                    origin = NSPoint(x: button.minX - 18, y: button.maxY - inset)
                } else {
                    origin = NSPoint(x: button.minX - 18, y: button.minY - 5 - surfaceSize.height + 20)
                }
            } else {
                origin = NSPoint(x: item.cursor.x - 18, y: item.cursor.y - surfaceSize.height + 20)
            }
            let placed = LoomMenuPlacement.adjusted(NSRect(origin: origin, size: surfaceSize), visible: visible, fullScreen: false, parent: nil, rtl: false)
            let anchor = LoomMenuPlacement.anchor(rect: placed, cursor: item.cursor, button: item.button)

            LoomMenuPanel.motion = nil
            let bubblePanel = LoomMenuPanel(content: NSView(frame: .zero), backdrop: .veil, dark: false, fill: solidFill, scale: 1, cornerRadius: 12, rim: false, shadow: nil, rasterizesVeil: false)
            let bubbleSurface = LoomMenuSurface(panel: bubblePanel)
            bubbleSurface.frame = NSRect(origin: .zero, size: surfaceSize)
            root.addSubview(bubbleSurface.slot.view)
            window.displayIfNeeded()
            bubblePanel.animateShow(anchor: anchor, fromScale: 0.42)
            let bubbleAnim = try XCTUnwrap(bubblePanel.layer?.animation(forKey: "bubbleScale") as? CAKeyframeAnimation)
            let firstTransform = try XCTUnwrap((bubbleAnim.values?.first as? NSValue)?.caTransform3DValue)
            bubblePanel.layer?.removeAllAnimations()
            bubblePanel.layer?.transform = firstTransform
            try checkCorner(bubbleSurface, "builtin", item)

            LoomMenuPanel.motion = LoomMenuMotion(show: 0.2, hide: 0.15, reveal: .record([
                "band": .double(0.2),
                "frames": .list([
                    .list([.double(0.5), .double(0.3), .double(0.2), .double(0)]),
                    .list([.double(1), .double(1), .double(1), .double(1)])
                ])
            ]))
            let unfoldPanel = LoomMenuPanel(content: NSView(frame: .zero), backdrop: .veil, dark: false, fill: solidFill, scale: 1, cornerRadius: 9, rim: true, shadow: nil, rasterizesVeil: false)
            let unfoldSurface = LoomMenuSurface(panel: unfoldPanel)
            unfoldSurface.frame = NSRect(origin: .zero, size: surfaceSize)
            root.addSubview(unfoldSurface.slot.view)
            window.displayIfNeeded()
            unfoldPanel.animateShow(anchor: anchor)
            let fillLayer = try XCTUnwrap(unfoldPanel.view.subviews.first?.layer)
            let mask = try XCTUnwrap(fillLayer.mask as? CAShapeLayer)
            let maskAnim = try XCTUnwrap(mask.animation(forKey: "unfold") as? CAKeyframeAnimation)
            let firstPath = try XCTUnwrap(maskAnim.values?.first)
            mask.removeAllAnimations()
            mask.path = (firstPath as! CGPath)
            for sub in unfoldPanel.layer?.sublayers ?? [] {
                if let m = sub.mask as? CAShapeLayer, let anim = m.animation(forKey: "unfold") as? CAKeyframeAnimation, let p = anim.values?.first {
                    m.removeAllAnimations()
                    m.path = (p as! CGPath)
                }
                sub.removeAllAnimations()
            }
            unfoldPanel.layer?.removeAllAnimations()
            try checkCorner(unfoldSurface, "tdesktop", item)
        }

        LoomMenuPanel.motion = nil
        let standalone = LoomMenuPanel(content: NSView(frame: .zero), backdrop: .veil, dark: false, fill: solidFill, scale: 1, cornerRadius: 12, rim: false, shadow: nil, rasterizesVeil: false)
        standalone.frame = NSRect(x: inset, y: inset, width: menuSize.width, height: menuSize.height)
        root.addSubview(standalone.view)
        window.displayIfNeeded()
        standalone.animateAppearance(anchor: NSPoint(x: 0, y: menuSize.height), fromScale: 0.42)
        let anim = try XCTUnwrap(standalone.layer?.animation(forKey: "bubbleScale") as? CAKeyframeAnimation)
        standalone.layer?.removeAllAnimations()
        standalone.layer?.transform = try XCTUnwrap((anim.values?.first as? NSValue)?.caTransform3DValue)
        let standaloneRep = try captureView(root)
        let topLeftAlpha = alpha(standaloneRep, x: x, y: root.bounds.height - inset - menuSize.height + 15)
        let bottomLeftAlpha = alpha(standaloneRep, x: x, y: root.bounds.height - y)
        XCTAssertGreaterThan(topLeftAlpha, 0.5)
        XCTAssertLessThan(bottomLeftAlpha, 0.1)
    }
}

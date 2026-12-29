@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
@testable import LoomCore
import XCTest

final class ChildSwapTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 200, height: 120) }

    private func open(_ transition: String, old: String = "Rect().fill(.accent)", new: String = "Rect().fill(.card)") throws -> Screen {
        return try super.open("""
        state page = 0
        state first = ""
        state second = ""
        ZStack {
            ZStack { if page == 0 { \(old).frame(width: 80, height: 40).id("old") } else { \(new).frame(width: 80, height: 40).id("new") } }.contentTransition(\"\(transition)\").id("host")
        }
        """)
    }

    private func turn(_ screen: Screen, to page: Int, at time: Double) {
        screen.runtime.set("page", .int(page))
        screen.frame(size, scale: 1, time: time)
    }

    private func children(_ screen: Screen) throws -> SwappedChildren { try XCTUnwrap((XCTUnwrap(screen.element(withId: "host")).renderObject as? Look)?.children) }

    private func picture(_ screen: Screen, remember: Bool = false) throws -> LoomSwapPicture {
        let shot = loom_host_page_swap_picture(try XCTUnwrap(screen.hostedPage?.handle), remember)
        XCTAssertTrue(shot.available && screen.drawsRustPage)
        return shot
    }

    func testTheOldPictureStaysUntilTheSwapEnds() throws {
        let screen = try open("fade")
        XCTAssertFalse(try picture(screen).departing)
        turn(screen, to: 1, at: 1)
        XCTAssertTrue(try picture(screen, remember: true).visible)
        XCTAssertNotNil(screen.hostedPage?.nextWake)
        screen.repaint(dark: true)
        screen.frame(size, scale: 2, time: 1.1)
        XCTAssertTrue(try picture(screen).departing)
        XCTAssertTrue(try picture(screen).same)
        screen.frame(size, scale: 2, time: 1.2)
        XCTAssertFalse(try picture(screen).departing)
        XCTAssertFalse(try picture(screen).alive)
        XCTAssertNil(screen.hostedPage?.nextWake)
        turn(screen, to: 0, at: 2)
        XCTAssertTrue(try picture(screen, remember: true).departing)
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        screen.frame(size, scale: 1, time: 2.05)
        XCTAssertFalse(try picture(screen).alive)
    }

    func testAChildThatOnlyAppearsOrChangesDoesNotSwap() throws {
        let screen = try open("pushFromRight", old: "Spacer()")
        screen.runtime.invalidateAllLayout()
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNil(try children(screen).old)
    }

    func testASwapStartsOnlyFromChildrenOfTheFrameBefore() throws {
        let screen = try open("fade", new: "Rect().fill(\"#00000000\")"), swapped = try children(screen)
        turn(screen, to: 1, at: 1)
        weak var first = try XCTUnwrap(swapped.old?.picture)
        turn(screen, to: 0, at: 1.05)
        XCTAssertNil(first)
        let old = try XCTUnwrap(swapped.old)
        XCTAssertFalse(loom_image_visible(old.picture.id))
        XCTAssertTrue(old.swap.isRunning(at: 1.22))
        XCTAssertFalse(old.swap.isRunning(at: 1.24))
    }

    func testTheSwapUsesTheLastMediaFrameWithoutAskingAgain() throws {
        let screen = try open("fade", old: #"Media("old")"#), id = loom_image_create()
        defer { loom_image_close(id) }
        XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
        screen.images.host = { name, _ in name == "old" ? HostPicture(id: id) : nil }
        let shot = try film(screen, size, 1, steps: 1) { _ in
            screen.images.host = { _, _ in XCTFail("The removed player was queried"); return nil }
            screen.runtime.set("page", .int(1))
        }
        let pixel = try XCTUnwrap(TestPNG.decode(shot)).rgb(80, 60)
        XCTAssertEqual([pixel.r, pixel.g, pixel.b], [0, 0, 255])
    }

    func testLiveContentLeavesWithItsPage() throws {
        let transition = LoomContentTransition.container("pushFromRight", animation: 0, rightToLeft: false)
        for part in [#"Media("old")"#, #"TextField("")"#, #"Rect().backdrop(material: "window")"#] {
            let view = """
            ZStack {
                if on { Rect().fill("#ff3b30") }
                else { ZStack { Rect().fill("#3478f6"); \(part).frame(width: 16, height: 10) } }
            }.frame(width: 80, height: 40).contentTransition("pushFromRight")
            """
            for progress in [0.0, 0.5] {
                try SwapPicture.assertMoves(view, transition, by: CGSize(width: 80, height: 40), at: progress)
            }
        }
    }

    func testAPushedContainerTakesItsWholeViewAlong() throws {
        let pages = ##"ZStack { if on { Rect().fill("#ff3b30").frame(width: 30, height: 20) } else { Rect().fill("#3478f6").frame(width: 40, height: 10) } }.frame(width: 40, height: 20)"##
        for modifiers in ["", ".clip()", ##".background("#c8e6c9").cornerRadius(6).border("#2e7d32", 2)"##, ##".shadow(color: "#000000", radius: 6, x: 0, y: 3, opacity: 0.6)"##, ".opacity(0.5)", ".rotation(20)", ".glass().cornerRadius(8)"] {
            for (name, progress) in [("pushFromLeft", 0.25), ("pushFromRight", 0.75), ("moveInFromTop", 0.25)] {
                let transition = LoomContentTransition.container(name, animation: 0, rightToLeft: false)
                try SwapPicture.assertMoves("\(pages)\(modifiers).contentTransition(\"\(name)\")", transition, by: CGSize(width: 40, height: 20), at: progress)
            }
        }
    }

    func testAPushedPageLeavesFromItsOldPlaceInARowThatGrows() throws {
        for name in ["pushFromLeft", "moveInFromTop"] {
            let page = "ZStack { if on { Rect().fill(\"#ff3b30\") } else { Rect().fill(\"#3478f6\") } }.frame(width: 40, height: 20).contentTransition(\"\(name)\")"
            let row = "HStack(spacing: 0) { \(page) Rect().fill(\"#ffffff00\").frame(width: on ? 50 : 10, height: 10) }"
            try SwapPicture.assertMoves(row, .container(name, animation: 0, rightToLeft: false), by: CGSize(width: 40, height: 20), at: 0.75)
        }
    }

    func testAPushTravelsTheWidthOfThatMoment() throws {
        let transition = LoomContentTransition.container("pushFromRight", animation: 0.4, rightToLeft: false), square = ".frame(width: 20, height: 20)"
        let page = "ZStack(alignment: .leading) { if on { Rect().fill(\"#ff3b30\")\(square) } else { Rect().fill(\"#3478f6\")\(square) } }.frame(width: on ? 80 : 40, height: 20)"
        try SwapPicture.assertMoves("HStack(spacing: 0) { \(page).contentTransition(\"pushFromRight\").animation(\"linear\", duration: 0.4) Spacer() }", transition, by: CGSize(width: 50, height: 20), at: transition.progress(at: 0.1))
    }

    func testAFadedContainerMixesBothPictures() throws {
        for (name, old, new, modifiers) in [
            ("fade", "#3478f6", "#ff3b30", ""), ("fadeWithDefaultTiming", "#3478f680", "#ff3b3080", ##".padding(10).background("#c8e6c9").cornerRadius(10).clip()"##),
            ("fade", "#3478f6", "#ff3b30", ##".opacity(0.5).shadow(color: "#000000", radius: 6, x: 0, y: 3, opacity: 0.6)"##),
        ] {
            let pages = "if on { Rect().fill(\"\(new)\").frame(width: 60, height: 40) } else { Rect().fill(\"\(old)\").frame(width: 40, height: 50) }"
            try SwapPicture.assertMixes("ZStack { Rect().fill(\"#c8e6c9\").frame(width: 80, height: 30); \(pages) }\(modifiers).contentTransition(\"\(name)\")", .container(name, animation: 0, rightToLeft: false))
        }
    }

    func testAContainerLeavesWithTheLookItHad() throws {
        let pages = ##"Rect().fill("#ffffff").frame(width: 8, height: 8); if on { Rect().fill("#ff3b30").frame(width: 30, height: 20) } else { Rect().fill("#3478f6").frame(width: 50, height: 10) }"##
        for (look, size) in [
            (##".frame(width: on ? 60 : 90, height: 50).background(on ? "#c8e6c9" : "#ffcc80").cornerRadius(on ? 4 : 14).clip()"##, CGSize(width: 60, height: 50)),
            (##".padding(on ? 4 : 12).background("#c8e6c9").border(on ? "#2e7d32" : "#1565c0", on ? 1 : 4).cornerRadius(8).clip()"##, CGSize(width: 38, height: 28)),
            (##".padding(8).background(on ? "#c8e6c9" : "#ffcc80").opacity(on ? 1 : 0.5)"##, CGSize(width: 46, height: 36)),
            (##".padding(8).background("#ffcc80").shadow(color: "#000000", radius: on ? 2 : 8, x: 0, y: 3, opacity: 0.6).opacity(0.8)"##, CGSize(width: 46, height: 36)),
            (##".padding(8).background(on ? "#c8e6c9" : "#ffcc80")"##, CGSize(width: 46, height: 36)),
        ] {
            try SwapPicture.assertMixes("ZStack { \(pages) }\(look).contentTransition(\"fade\")", .container("fade", animation: 0, rightToLeft: false))
            try SwapPicture.assertMoves("ZStack { \(pages) }\(look).contentTransition(\"moveInFromTop\")", .container("moveInFromTop", animation: 0, rightToLeft: false), by: size, at: 0.75)
        }
    }

    func testAnEmptyNameOrReducedMotionSwapsAtOnce() throws {
        for name in ["", "flip"] {
            let screen = try open(name)
            hold(LoomStandardLibrary.reduceMotionOverride, !name.isEmpty) { LoomStandardLibrary.reduceMotionOverride = $0 }
            turn(screen, to: 1, at: 1)
            XCTAssertFalse(try picture(screen).departing)
        }
    }

    func testRemovingANestedSwapReleasesItsPicture() throws {
        let inner = #"ZStack { if first == "" { Rect().fill(.red) } else { Rect().fill(.blue) } }.contentTransition("fade")"#
        let screen = try open("push", old: inner)
        screen.runtime.set("first", .string("next"))
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNotNil(try element(screen, "old"))
        XCTAssertTrue(try picture(screen, remember: true).departing)
        turn(screen, to: 1, at: 1.05)
        XCTAssertFalse(try picture(screen).alive)
        XCTAssertTrue(try picture(screen).departing)
    }

    func testOnlyTheNewFieldReceivesInputDuringTheSwap() throws {
        let screen = try open("fade", old: #"TextField("Name", text: $first)"#, new: #"TextField("City", text: $second)"#)
        XCTAssertTrue(screen.focus(on: "old"))
        weak var field = screen.painter.field
        XCTAssertNotNil(field)
        turn(screen, to: 1, at: 1)
        XCTAssertTrue(screen.drawsRustPage ? screen.hostedPage?.observe([.string("swappingChildren"), .string("host")])?.firstFlag == true : try children(screen).old != nil)
        XCTAssertNil(field)
        XCTAssertNil(screen.painter.field)
        screen.type("x")
        XCTAssertTrue(screen.focus(on: "new"))
        screen.type("y")
        XCTAssertEqual(screen.runtime.value(of: "first")?.text, "")
        XCTAssertEqual(screen.runtime.value(of: "second")?.text, "y")
    }

    func testAChildThatStaysIsPushedWithTheOldPageFromItsOldPlace() throws {
        let view = ##"ZStack { Rect().fill(.red).frame(width: 10, height: 10).offset(x: 32).id("stays"); if !on { Rect().fill("#3478f6").frame(width: 40, height: 20) } }.frame(width: 80, height: 40).contentTransition("pushFromRight")"##
        try SwapPicture.assertMoves(view, .container("pushFromRight", animation: 0, rightToLeft: false), by: CGSize(width: 80, height: 40), at: 0.5)
    }

    func testAMovingChildLeavesWithTheOldPageFromItsOldPlace() throws {
        for (stays, turns) in [(".animation(duration: 1)", "page = 1"), ("", "withAnimation(1) { page = 1 }")] {
            for transition in ["pushFromRight", "moveInFromTop", "flip"] {
                let screen = try make("""
                state page = 0
                on turn() { \(turns) }
                ZStack(alignment: .topLeading) {
                    ZStack(alignment: .topLeading) {
                        Image("old").frame(width: 10, height: 10).margin(leading: page == 0 ? 10 : 50)\(stays)
                        if page == 0 { Rect().fill("#00000000").frame(width: 80, height: 40) }
                    }.frame(width: 100, height: 100).id("host").contentTransition("\(transition)").animation(duration: 1)
                }.fillWidth().fillHeight()
                """)
                screen.painter.art = SwapPicture.art
                screen.frame(size, scale: 1, time: 0)
                _ = screen.runtime.handle("turn", [])
                for time in transition == "moveInFromTop" ? [1.0, 1.5] : [1.0] {
                    screen.frame(size, scale: 1, time: time)
                    let old = try children(screen).old?.picture
                    XCTAssertEqual(try picturePixel(old, 9, 0), [0, 0, 0, 0], transition + stays)
                    XCTAssertEqual(try picturePixel(old, 10, 0), [255, 0, 0, 255], transition + stays)
                }
            }
        }
    }

    func testAViewOnTheNewPageFliesFromItsMatchOnTheOldPage() throws {
        for transition in ["fade", "pushFromRight", "moveInFromTop"] {
            let screen = try make("""
            state page = 0
            on turn() { page += 1 }
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    if page == 0 { VStack { Image("old").frame(width: 10, height: 10).matchedGeometry("dot") } }
                    else { Rect().frame(width: 100, height: 10); if page == 1 { VStack { Image("new").frame(width: 10, height: 10).matchedGeometry("dot").animation("linear", duration: 1) }.margin(leading: 60) } }
                    if page < 2 { Image("stays").frame(width: 10, height: 10).matchedGeometry("side") }
                }.frame(width: 100, height: 40).id("host").contentTransition("\(transition)")
                if page == 2 { for name in ["dot", "side"] key name { Image(name).frame(width: 10, height: 10).matchedGeometry(name).animation("linear", duration: 1) } }
            }.fillWidth().fillHeight()
            """)
            var drawn: [String: CGFloat] = [:]
            screen.painter.art = { name, canvas, rect in
                drawn[name] = canvas.t.bounds(rect).minX
                canvas.fill(rect, Radii(), Ink(1, 0, 0, 1))
                return true
            }
            func paint(at time: Double) {
                drawn = [:]
                screen.frame(size, scale: 1, time: time)
            }
            paint(at: 0)
            _ = screen.runtime.handle("turn", [])
            paint(at: 1)
            XCTAssertEqual(drawn["old"], 0, transition)
            paint(at: 1.01)
            XCTAssertNil(drawn["old"], transition)
            XCTAssertEqual(try picturePixel(children(screen).old?.picture, 0, 0), [0, 0, 255, 255], transition)
            paint(at: 1.17)
            XCTAssertEqual(try XCTUnwrap(drawn["new"]), 10.2, accuracy: 1.5, transition)
            _ = screen.runtime.handle("turn", [])
            paint(at: 1.17)
            paint(at: 1.67)
            XCTAssertEqual(try XCTUnwrap(drawn["dot"]), 5.1, accuracy: 1, transition)
            XCTAssertEqual(try XCTUnwrap(drawn["side"]), 0, accuracy: 1, transition)
        }
    }

    func testAFlippingCardIsDrawnWithDepth() throws {
        guard loom_glass_supported() else { return }
        let screen = try open("flip", new: "Image(\"new\")")
        func deep() throws -> Bool {
            let images = try XCTUnwrap(screen.hostedPage?.presentedArt())
            return images.last { $0.name == "new" }?.projected == true
        }
        turn(screen, to: 1, at: 1)
        XCTAssertFalse(try deep())
        let view = ##"ZStack { if on { Rect().fill("#0000ff") } else { Rect().fill("#ff0000") } }.frame(width: 80, height: 40).contentTransition("flip")"##
        var width = 81
        for step in 1...3 {
            let face = try SwapPicture.taken(of: view, .handle("turn", []), .wait(Double(step) * 0.04))
            let red = stride(from: 40 * face.width * 4, to: 41 * face.width * 4, by: 4).filter { face.rgba[$0] > face.rgba[$0 + 2] }.count
            XCTAssertTrue(red > 0 && red < width, "\(step) \(red)")
            width = red
            screen.frame(size, scale: 1, time: 1.2 + Double(step) * 0.05)
            XCTAssertTrue(try deep(), "\(step)")
        }
    }

    func testAClickReachesTheNewChildDuringTheSwap() throws {
        let screen = try open("pushFromRight")
        turn(screen, to: 1, at: 1)
        let hit = screen.hit(CGPoint(x: 100, y: 60)) { !$0.style.id.isEmpty }
        XCTAssertEqual(hit?.element.style.id, "new")
    }

    func testASwapInACalmFrameStartsFromTheOldPicture() throws {
        let pages = ##"ZStack { if on { Rect().fill("#0000ff") } else { Rect().fill("#ff0000") } }.frame(width: 80, height: 40)"##
        let turn = Options.Step.handle("turn", []), old = try SwapPicture.taken(of: pages).rgba, new = try SwapPicture.taken(of: pages, turn).rgba
        XCTAssertNotEqual(old, new)
        for transition in ["fade", "pushFromRight", "moveInFromTop"] {
            let view = "\(pages).contentTransition(\"\(transition)\").animation(duration: 10)"
            let start = try SwapPicture.taken(of: view, turn).rgba, half = try SwapPicture.taken(of: view, turn, .wait(5)).rgba
            XCTAssertEqual(start, old, transition)
            XCTAssertEqual(Set([start, half, new]).count, 3, transition)
            XCTAssertEqual(try SwapPicture.taken(of: view, turn, .wait(11)).rgba, new, transition)
        }
    }
}

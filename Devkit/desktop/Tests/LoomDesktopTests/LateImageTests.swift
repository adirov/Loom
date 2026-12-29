@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class LateImageTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 400, height: 300) }

    private var album: [String: Images.ThemePicture] = [:]
    private var watched: Set<String> = []
    private var asked: [String] = []
    private var onAsk: (String) -> Void = { _ in }

    private func wear(_ screen: Screen, icons: LoomIconCatalog? = nil) {
        screen.images.isWatched = { [unowned self] in watched.contains($0) }
        screen.images.wear(icons: icons, pictures: { [unowned self] name in
            asked.append(name)
            let picture = album[name]
            onAsk(name)
            return picture
        })
    }

    private func screen(_ source: String, icons: LoomIconCatalog? = nil) throws -> Screen {
        let screen = try make(source)
        wear(screen, icons: icons)
        return screen
    }

    private func shot(_ screen: Screen, steps: Int = 0, before: @escaping () -> Void = {}, _ step: @escaping (Int) -> Void = { _ in }) throws -> Data {
        var time = 0.0
        return try captureData(size, 2, frame: { [size] in
            before()
            screen.frame(size, scale: $0, time: time)
        }, step: { index in
            guard index < steps else { return false }
            time = Double(index + 1) / 2
            step(index)
            return true
        })
    }

    private func picture(_ side: Int, _ color: (Int, Int) -> [UInt8]) -> Images.ThemePicture {
        ((0..<side * side).flatMap { color($0 % side, $0 / side) }, side, 2)
    }

    private lazy var sharp = picture(48) { x, y in x < 24 ? (y < 24 ? [0, 0, 255, 255] : [0, 0, 0, 0]) : y < 24 ? [255, 0, 0, 255] : [0, 200, 0, 255] }
    private lazy var blurred = picture(48) { x, y in [UInt8(x * 4), UInt8(y * 4), 90, 255] }

    private func rows(_ row: String, count: Int = 3) -> String {
        """
        state step = 0
        state shown = true
        VStack(spacing: 4) {
            Rect().fill("accent").frame(width: 10 + step, height: 12)
            ScrollView {
                VStack(spacing: 6) {
                    for i in range(\(count)) key i { HStack(spacing: 6) { \(row) Rect().fill("red").frame(width: 20, height: 20) }.padding(4).background("surface").cornerRadius(8) }
                }
            }
            .fillWidth().grow()
        }
        .fillWidth().fillHeight()
        """
    }

    private func run(_ row: String, name: String, arrivals: [Int: Images.ThemePicture], reuses: Bool = true) throws -> (picture: Data, asked: Int) {
        (watched, asked, album) = ([name], [], [:])
        album[name] = arrivals[-1]
        let screen = try screen(rows(row))
        screen.painter.reusesRows = reuses
        (screen.painter.isActive, screen.painter.glass.keyWindow) = ({ true }, { true })
        let picture = try shot(screen, steps: 9) { [unowned self] step in
            screen.change(0) { $0.set("step", .int(step)) }
            guard let arrived = arrivals[step] else { return }
            album[name] = arrived
            XCTAssertTrue(screen.images.invalidate([name]), row)
        }
        return (picture, asked.filter { $0 == name }.count)
    }

    private let places: [String] = {
        let frame = ".frame(width: 40, height: 40)"
        return [
            "Image(\"late:1\")" + frame,
            "Image(\"late:1\").grayscale(linear: true)" + frame,
            "Image(\"late:1\").sampling(\"nearest\")" + frame,
            "Image(\"late:1\").grayscale(linear: true).sampling(\"nearest\")" + frame,
            "Image(\"late:1\").grayscale(linear: true).sampling(\"trilinear\").frame(width: 9, height: 9)",
            "Image(\"late:1\").blur(2)" + frame,
            "Image(\"late:1\").contentMode(\"slice 4 4 4 4\")" + frame,
            "Image(\"late:1\").crossfade(0.2)" + frame,
            "Image(\"no.such.symbol\").symbol(fallback: \"late:1\")" + frame,
            "Rect().fill(\"red\")\(frame).mask(image: \"late:1\", slice: \"stretch\")",
            "Rect().gradient(colors: [\"#7FA381\"], type: \"wallpaper\", pattern: \"late:1\")" + frame,
            "Text { Span(\"a\"); Span(\"👍\").emoji(\"late:1\"); Span(\"b\") }.font(size: 24)",
            "Text { Span(\"a\"); Span(\"#\").image(\"late:1\"); Span(\"b\") }.font(size: 24).frame(width: 90, height: 30)",
            "Text(spans: [[\"text\": \"word\", \"quote\": [\"id\": \"q\", \"icon\": \"late:1\"]]]).font(size: 24).frame(width: 90)",
            "RadialProgress(\"icon\", image: \"late:1\")" + frame,
            "Slider(0.5).linear([\"scrubber\": \"late:1\"]).lineWidth(4).frame(width: 90, height: 30)",
            "StepSlider(value: 0, steps: [[\"title\": \"A\", \"image\": \"late:1\"], [\"title\": \"B\"]]).frame(width: 90)",
            "Segments(titles: [[\"id\": \"a\", \"title\": \"A\", \"icon\": \"late:1\"], \"B\"], selected: 0).frame(width: 120, height: 36)",
            "PieChart([[\"id\": \"a\", \"count\": 1, \"color\": \"red\", \"particle\": \"late:1\"]], text: \"1\").frame(width: 270, height: 270)",
            "Particles(birthRate: 30, lifetime: 2, velocity: 20, image: \"late:1\")" + frame,
            "SearchField(\"Find\").frame(width: 120, height: 30)"
        ]
    }()

    func testEveryPlaceThatNamesAPictureShowsALateOne() throws {
        for place in places {
            let name = place.hasPrefix("SearchField") ? "icon.searchField" : "late:1"
            let early = try run(place, name: name, arrivals: [-1: sharp]), late = try run(place, name: name, arrivals: [3: blurred, 6: sharp])
            if !place.hasPrefix("PieChart") { XCTAssertEqual(late.picture, early.picture, place) }
            XCTAssertNotEqual(late.picture, try run(place, name: name, arrivals: [:]).picture, place)
            XCTAssertNotEqual(late.picture, try run(place, name: name, arrivals: [3: blurred]).picture, place)
            XCTAssertEqual([early.asked, late.asked], [1, 3], place)
        }
    }

    private func copies(_ screen: Screen, _ act: @escaping () -> Void) throws -> (picture: Data, copies: [Int]) {
        var copied: [Int] = []
        let picture = try shot(screen, steps: 9) { step in
            screen.change(0) { $0.set("step", .int(step)) }
            copied.append(screen.replayedRows)
            if step == 5 { act() }
        }
        return (picture, (zip(copied.dropFirst(), copied).map { $0 - $1 } + [screen.replayedRows - (copied.last ?? 0)]))
    }

    func testOnlyTheRowOfALatePictureIsPaintedAgain() throws {
        func play(_ arrives: Bool, reuses: Bool = true) throws -> (picture: Data, copies: [Int]) {
            (watched, asked) = (Set((0..<6).map { "late:\($0)" }), [])
            album = Dictionary(uniqueKeysWithValues: watched.map { ($0, blurred) })
            let screen = try screen(rows("Image(\"late:\\(i)\").frame(width: 24, height: 24)", count: 6))
            screen.painter.reusesRows = reuses
            return try copies(screen) { [unowned self] in
                guard arrives else { return }
                album["late:2"] = sharp
                XCTAssertTrue(screen.images.invalidate(["late:2"]))
            }
        }
        let still = try play(false), first = (0..<6).map { "late:\($0)" }
        XCTAssertEqual(asked, first)
        XCTAssertEqual(still.copies[5], 6)
        let late = try play(true)
        XCTAssertEqual(asked, first + ["late:2"])
        XCTAssertEqual(late.copies[5], 5)
        XCTAssertEqual(late.copies[8], 6)
        XCTAssertNotEqual(late.picture, still.picture)
        XCTAssertEqual(late.picture, try play(true, reuses: false).picture)
    }

    func testForgettingAPictureOnDisplayPaintsItsRowsAtMostOnce() throws {
        for (isWatched, first) in [(true, sharp), (false, sharp), (false, nil)] as [(Bool, Images.ThemePicture?)] {
            (watched, asked, album) = (isWatched ? ["late:1"] : [], [], [:])
            album["late:1"] = first
            let screen = try screen(rows("Image(\"late:1\").frame(width: 24, height: 24)", count: 6))
            let (picture, copies) = try copies(screen) { [unowned self] in
                (watched, album) = ([], [:])
                screen.images.forget(["late:1"])
            }
            XCTAssertEqual(Array(copies[4...]), [6, isWatched ? 6 : 0, 6, 6, 6])
            XCTAssertEqual(asked, ["late:1"])
            album["late:1"] = first
            XCTAssertEqual(picture, try self.copies(self.screen(rows("Image(\"late:1\").frame(width: 24, height: 24)", count: 6))) {}.picture)
        }
    }

    func testAPictureThatWasShownBeforeItsNameIsWatchedArrivesInItsRows() throws {
        func play(_ first: Images.ThemePicture) throws -> Data {
            (watched, asked, album) = ([], [], ["late:1": first])
            let screen = try screen(rows("Image(\"late:1\").frame(width: 24, height: 24)", count: 6))
            return try copies(screen) { [unowned self] in
                (watched, album) = (["late:1"], ["late:1": sharp])
                XCTAssertTrue(screen.images.invalidate(["late:1"]))
            }.picture
        }
        XCTAssertEqual(try play(blurred), try play(sharp))
        XCTAssertEqual(asked, ["late:1", "late:1"])
    }

    func testANameThatIsWatchedWhenItsPictureIsAskedForGetsItInItsRows() throws {
        func play(_ first: Images.ThemePicture?) throws -> (picture: Data, copies: [Int]) {
            (watched, asked, album) = ([], [], [:])
            album["late:1"] = first
            let screen = try screen(rows("Image(\"late:1\").frame(width: 24, height: 24)", count: 6))
            onAsk = { [unowned self] in watched.insert($0) }
            defer { onAsk = { _ in } }
            return try copies(screen) { [unowned self] in
                guard first == nil else { return }
                album["late:1"] = sharp
                XCTAssertTrue(screen.images.invalidate(["late:1"]))
            }
        }
        let late = try play(nil)
        XCTAssertEqual(asked, ["late:1", "late:1"])
        XCTAssertEqual(late.copies[5], 0)
        XCTAssertEqual(late.picture, try play(sharp).picture)
    }

    private func handle(_ screen: Screen, _ name: String) throws -> UInt32 {
        guard case let .bitmap(id, _)? = screen.images.art(name) else { throw Failure("\(name) has no picture") }
        return id
    }

    private func copies(of name: String, in screen: Screen) throws -> [UInt32] {
        let id = try handle(screen, name)
        guard case let .bitmap(gray, _)? = screen.images.gray(name) else { throw Failure("\(name) has no grey copy") }
        let ids = [id, gray] + [id, gray].map { screen.images.samples.picture($0, .nearest, shown: CGSize(width: 13, height: 13)) }
        XCTAssertEqual(Set(ids).count, 4)
        return ids
    }

    func testAForgottenPictureStaysUntilNoFrameShowsIt() throws {
        let row = "if shown { Image(\"late:1\").frame(width: 40, height: 40) }"
        for (isWatched, isShown) in [(true, true), (true, false), (false, true), (false, false)] {
            (watched, asked, album) = (isWatched ? ["late:1"] : [], [], ["late:1": sharp])
            let screen = try screen(rows(row))
            var id: UInt32 = 0
            let picture = try shot(screen, steps: 7) { [unowned self] step in
                screen.change(0) { $0.set("step", .int(min(step, 5))) }
                switch step {
                case 1: id = (try? handle(screen, "late:1")) ?? 0
                case 2:
                    (watched, album) = ([], [:])
                    screen.images.forget(["late:1"])
                case 3 where !isShown: screen.change(0) { $0.set("shown", .bool(false)) }
                default: break
                }
                XCTAssertEqual(loom_image_width(id) > 0, step > 0 && (isShown || step < 5), "step \(step)")
            }
            XCTAssertEqual(asked, ["late:1"])
            album = isShown ? ["late:1": sharp] : [:]
            let other = try self.screen(rows(isShown ? row : "if false { Rect() }"))
            XCTAssertEqual(picture, try shot(other, steps: 1) { _ in other.change(0) { $0.set("step", .int(5)) } })
        }
    }

    func testAForgottenNameThatIsWatchedAgainIsAskedForWithTheNextFrame() throws {
        (watched, album) = ([], ["late:1": blurred])
        let screen = try screen("Image(\"late:1\").frame(width: 40, height: 40)")
        let picture = try shot(screen, steps: 3) { [unowned self] step in
            guard step == 1 else { return }
            screen.images.forget(["late:1"])
            album = ["late:1": sharp]
            watched = ["late:1"]
        }
        XCTAssertEqual(asked, ["late:1", "late:1"])
        XCTAssertEqual(picture, try shot(try self.screen("Image(\"late:1\").frame(width: 40, height: 40)")))
    }

    func testAPictureThatTheLastFrameDidNotShowIsLetGo() throws {
        for isWatched in [true, false] {
            (watched, album) = (isWatched ? ["late:1"] : [], ["late:1": sharp])
            let screen = try screen("state shown = true\nZStack { if shown { Image(\"late:1\").frame(width: 40, height: 40) } }")
            screen.frame(size, scale: 2, time: 0)
            let id = try handle(screen, "late:1")
            screen.change(0) { $0.set("shown", .bool(false)) }
            screen.frame(size, scale: 2, time: 1)
            XCTAssertGreaterThan(loom_image_width(id), 0)
            watched = []
            screen.images.forget(["late:1"])
            XCTAssertEqual(loom_image_width(id) > 0, !isWatched)
            for time in [2.0, 3] { screen.frame(size, scale: 2, time: time) }
            XCTAssertEqual(loom_image_width(id), 0)
        }
    }

    func testAViewThatIsNotDrawnLetsGoAtOnceOfAPictureAndItsCopies() throws {
        for isWatched in [true, false] {
            for (act, waits) in [("forget", false), ("forget", true), ("invalidate", false)] {
                (watched, album) = (isWatched ? ["late:1"] : [], ["late:1": sharp])
                let screen = try screen("Image(\"late:1\").frame(width: 40, height: 40)")
                screen.frame(size, scale: 2, time: 0)
                let ids = try copies(of: "late:1", in: screen)
                if waits { screen.images.forget(["late:1"]) }
                XCTAssertFalse(ids.map(loom_image_width).contains(0))
                screen.images.isDrawn = { false }
                switch (act, waits) {
                case (_, true): screen.images.letGoUnlessDrawn()
                case ("forget", _): screen.images.forget(["late:1"])
                default: _ = screen.images.invalidate(["late:1"])
                }
                XCTAssertEqual(ids.map(loom_image_width), [0, 0, 0, 0], "\(act) \(waits)")
            }
        }
    }

    func testANewThemeLetsGoOfEveryCopyAndForgetsWhatWasForgotten() throws {
        album = ["late:1": blurred]
        let screen = try screen("Image(\"late:1\").frame(width: 40, height: 40)")
        screen.frame(size, scale: 2, time: 0)
        let ids = try copies(of: "late:1", in: screen)
        screen.images.forget(["late:1"])
        wear(screen)
        screen.images.beginFrame()
        XCTAssertEqual(ids.map(loom_image_width), [0, 0, 0, 0])
        screen.frame(size, scale: 2, time: 0.5)
        screen.images.forget(["late:1"])
        wear(screen)
        let next = try handle(screen, "late:1")
        screen.frame(size, scale: 2, time: 1)
        screen.images.isDrawn = { false }
        screen.images.letGoUnlessDrawn()
        XCTAssertGreaterThan(loom_image_width(next), 0)
    }

    func testAGrayIconFollowsTheIconsOfTheNewTheme() throws {
        let icons = try ["<rect width=\"20\" height=\"20\"/>", "<rect width=\"9\" height=\"9\"/>"].map { shape in
            LoomIconSet(table: try LoomVectorTable(bytes: LoomVectorTable.encode([("card", try LoomSVG.compile("<svg width=\"20\" height=\"20\">\(shape)</svg>").vector)])))
        }
        func play(_ sets: LoomIconSet...) throws -> Data {
            let screen = try screen("Image(\"card\").renderingMode(\"original\").grayscale(linear: true).frame(width: 40, height: 40)", icons: sets[0])
            return try shot(screen, steps: sets.count - 1) { [unowned self] step in wear(screen, icons: sets[step + 1]) }
        }
        XCTAssertEqual(try play(icons[0], icons[1]), try play(icons[1]))
        XCTAssertNotEqual(try play(icons[0]), try play(icons[1]))
    }

    func testARowThatIsRecordedLeavesNoListBehind() throws {
        (watched, album) = (["late:1"], ["late:1": sharp])
        weak var images: Images?
        do {
            let screen = try screen(rows("Image(\"late:1\").frame(width: 24, height: 24)"))
            images = screen.images
            XCTAssertGreaterThan(try copies(screen) {}.copies.max() ?? 0, 0)
        }
        XCTAssertNil(images)
    }

    func testAPictureLetGoNextToItsAnnouncementStaysWhileItIsShown() throws {
        let row = "Image(\"late:1\").frame(width: 24, height: 24)"
        for announcesFirst in [true, false] {
            (watched, asked, album) = (["late:1"], [], ["late:1": sharp])
            let screen = try screen(rows(row, count: 6))
            let (picture, copies) = try copies(screen) { [unowned self] in
                if announcesFirst { XCTAssertTrue(screen.images.invalidate(["late:1"])) }
                (watched, album) = ([], [:])
                screen.images.forget(["late:1"])
                if !announcesFirst { XCTAssertFalse(screen.images.invalidate(["late:1"])) }
            }
            XCTAssertEqual(asked, ["late:1"], "\(announcesFirst)")
            XCTAssertEqual(Array(copies[4...]), [6, 6, 6, 6, 6], "\(announcesFirst)")
            (watched, album) = (["late:1"], ["late:1": sharp])
            XCTAssertEqual(picture, try self.copies(self.screen(rows(row, count: 6))) {}.picture, "\(announcesFirst)")
        }
    }

    func testAPictureLetGoWhileAFrameIsPaintedStaysInThatFrame() throws {
        let source = "HStack { Image(\"other\").frame(width: 40, height: 40) Image(\"late:1\").frame(width: 40, height: 40) }"
        (watched, album) = (["other", "late:1"], ["other": blurred, "late:1": sharp])
        let early = try shot(self.screen(source)), screen = try self.screen(source)
        screen.frame(size, scale: 2, time: 0)
        XCTAssertTrue(screen.images.invalidate(["other"]))
        asked = []
        onAsk = { [unowned self] name in
            guard name == "other" else { return }
            (watched, album["late:1"]) = (["other"], nil)
            screen.images.forget(["late:1"])
        }
        defer { onAsk = { _ in } }
        XCTAssertEqual(try shot(screen), early)
        XCTAssertEqual(asked, ["other"])
    }

    func testANewLayoutTakesTheSizeOfTheLatePicture() throws {
        func play(_ arrivals: [Int: Images.ThemePicture]) throws -> Data {
            (watched, asked, album) = (["late:1"], [], [:])
            album["late:1"] = arrivals[-1]
            let screen = try screen("state step = 0\nHStack { Image(\"late:1\").padding(step) Rect().fill(\"red\").frame(width: 20, height: 20) }")
            return try shot(screen, steps: 2) { [unowned self] step in
                if let arrived = arrivals[step] {
                    album["late:1"] = arrived
                    XCTAssertTrue(screen.images.invalidate(["late:1"]))
                }
                screen.change(0) { $0.set("step", .int(step + 1)) }
            }
        }
        let early = try play([-1: sharp])
        for first in [nil, picture(12) { _, _ in [0, 0, 255, 255] }] {
            var arrivals = [1: sharp]
            arrivals[-1] = first
            XCTAssertEqual(try play(arrivals), early)
            XCTAssertEqual(asked, ["late:1", "late:1"])
        }
    }

    func testAThousandAnnouncedPicturesTakeThePlaceOfOne() throws {
        let screen = try screen("state name = \"\"\nZStack { if name != \"\" { Image(name).frame(width: 40, height: 40) } }")
        var ids: Set<UInt32> = []
        for turn in 0..<1000 {
            let name = "late:\(turn)"
            watched = [name]
            for picture in [blurred, sharp] {
                album = [name: picture]
                XCTAssertEqual(screen.images.invalidate([name]), picture.pixels == sharp.pixels)
                screen.change(0) { $0.set("name", .string(name)) }
                screen.frame(size, scale: 2, time: 0)
                ids.insert(try handle(screen, name))
            }
            screen.images.forget([name])
        }
        XCTAssertLessThan(ids.count, 8)
        XCTAssertEqual(asked.count, 2000)
    }

    func testOnlyAWatchedNameOfTheLastFrameNeedsAnotherOne() throws {
        (watched, album) = (["late:1", "late:2"], ["plain": blurred])
        let screen = try screen("state shown = true\nHStack { if shown { Image(\"late:1\") } Image(\"plain\") }")
        _ = try shot(screen, steps: 3) { [unowned self] step in
            switch step {
            case 0:
                XCTAssertFalse(screen.images.invalidate(["late:2"]))
                XCTAssertFalse(screen.images.invalidate(["plain"]))
                XCTAssertTrue(screen.images.invalidate(["late:2", "late:1"]))
            case 1: screen.change(0) { $0.set("shown", .bool(false)) }
            default: XCTAssertFalse(screen.images.invalidate(["late:1"]))
            }
            XCTAssertEqual(asked, step == 0 ? ["late:1", "plain"] : ["late:1", "plain", "late:1"])
        }
    }

    func testAPictureThatArrivesWhileAFrameIsPaintedIsInTheNextOne() throws {
        let source = "HStack { Image(\"late:1\").frame(width: 40, height: 40) Image(\"other\").frame(width: 40, height: 40) }"
        (watched, album) = (["late:1"], ["late:1": sharp, "other": blurred])
        let early = try shot(screen(source))
        for (asking, before) in [("other", blurred), ("late:1", nil)] {
            (asked, album) = ([], ["other": blurred])
            album["late:1"] = before
            let screen = try screen(source)
            var needsFrame: Bool?
            onAsk = { [unowned self] in
                guard $0 == asking, needsFrame == nil else { return }
                album["late:1"] = sharp
                needsFrame = screen.images.invalidate(["late:1"])
            }
            defer { onAsk = { _ in } }
            screen.frame(size, scale: 2, time: 0)
            XCTAssertEqual(needsFrame, true, asking)
            XCTAssertEqual(asked, ["late:1", "other"])
            XCTAssertEqual(try shot(screen), early, asking)
            XCTAssertEqual(asked, ["late:1", "other", "late:1"])
        }
    }

    func testAPictureThatIsDroppedWhileItsFrameIsPaintedStaysInThatFrame() throws {
        let others = " Image(\"other\").frame(width: 30, height: 40) Image(\"third\").frame(width: 30, height: 40)"
        for place in places {
            let name = place.hasPrefix("SearchField") ? "icon.searchField" : "late:1"
            for isWatched in [true, false] {
                func play(_ drops: Bool) throws -> Data {
                    (watched, album) = (isWatched ? [name] : [], ["other": blurred, "third": picture(48) { _, _ in [200, 0, 200, 255] }])
                    let screen = try screen("HStack { \(place)\(others) }")
                    var dropped = 0
                    onAsk = { asked in
                        guard drops, asked == "other" else { return }
                        dropped += 1
                        XCTAssertEqual(screen.images.invalidate([name]), isWatched, place)
                    }
                    defer { onAsk = { _ in } }
                    let picture = try shot(screen, before: { [unowned self] in
                        album[name] = sharp
                        _ = screen.images.invalidate([name, "other", "third"])
                    })
                    XCTAssertEqual(dropped > 0, drops, place)
                    return picture
                }
                XCTAssertEqual(try play(true), try play(false), "\(place) \(isWatched)")
            }
        }
    }

    func testAPictureLetGoWhileItIsAskedForIsShownAndGoesWithItsView() throws {
        for isWatched in [true, false] {
            (watched, asked, album) = (isWatched ? ["late:1"] : [], [], ["late:1": sharp])
            let screen = try screen("state shown = true\nZStack { if shown { Image(\"late:1\").frame(width: 40, height: 40) } }")
            onAsk = { [unowned self] in
                watched = []
                screen.images.forget([$0])
            }
            defer { onAsk = { _ in } }
            for time in [0.0, 1, 2] { screen.frame(size, scale: 2, time: time) }
            let id = try handle(screen, "late:1")
            screen.change(0) { $0.set("shown", .bool(false)) }
            for time in [3.0, 4] { screen.frame(size, scale: 2, time: time) }
            XCTAssertEqual(loom_image_width(id), 0)
            XCTAssertEqual(asked, ["late:1"])
        }
    }

    func testAPictureThatNobodyDrawsAndTheAppLetsGoOfWhileItIsAskedForIsAskedForAgain() throws {
        for isWatched in [true, false] {
            (watched, asked, album) = (isWatched ? ["late:1"] : [], [], ["late:1": sharp])
            let screen = try screen("Image(\"late:1\").frame(width: 40, height: 40)")
            screen.images.isDrawn = { false }
            onAsk = { [unowned self] in
                onAsk = { _ in }
                screen.images.forget([$0])
            }
            XCTAssertNil(screen.images.art("late:1"))
            XCTAssertNotNil(screen.images.art("late:1"))
            XCTAssertEqual(asked, ["late:1", "late:1"])
        }
    }

    func testAnAwaitedPictureHasNoStandInAndNoIconOfItsName() throws {
        let square = try LoomSVG.compile("<svg width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\"/></svg>").vector
        let icons = LoomIconSet(table: try LoomVectorTable(bytes: LoomVectorTable.encode([("card", square)])))
        defer { onAsk = { _ in } }
        func still(_ source: String, waits: Bool, isFixture: Bool, hasIcons: Bool = true, _ act: @escaping (String, Screen) -> Void = { _, _ in }) throws -> Data {
            (watched, album) = (waits ? ["late:1", "card", "star"] : [], [:])
            let screen = try screen(source, icons: hasIcons ? icons : nil)
            onAsk = { act($0, screen) }
            screen.painter.isFixture = isFixture
            return try shot(screen)
        }
        let nothing = "Rect().fill(\"#00000000\").frame(width: 40, height: 40)"
        for isFixture in [false, true] {
            let empty = try still(nothing, waits: true, isFixture: isFixture)
            for name in ["late:1", "card", "star"] {
                let picture = "Image(\"\(name)\").frame(width: 40, height: 40)"
                XCTAssertEqual(try still(picture, waits: true, isFixture: isFixture), empty, name)
                XCTAssertEqual(try still(picture, waits: true, isFixture: isFixture) { name, screen in _ = screen.images.invalidate([name]) }, empty, name)
                for hasIcons in [true, false] {
                    XCTAssertEqual(try still(picture, waits: false, isFixture: isFixture, hasIcons: hasIcons) { [unowned self] name, _ in watched.insert(name) }, empty, name)
                }
                XCTAssertNotEqual(try still(picture, waits: false, isFixture: isFixture), empty, name)
            }
        }
    }

    func testAPictureFadesInAfterANameThatIsStillAwaited() throws {
        watched = ["late:1"]
        func play(from first: String) throws -> Data {
            album = ["late:2": sharp]
            let screen = try screen("state name = \"\(first)\"\nImage(name).frame(width: 40, height: 40).crossfade(10)")
            return try shot(screen, steps: 3) { [unowned self] step in
                if step == 0 { screen.change(0) { $0.set("name", .string("late:2")) } }
                guard step == 1 else { return }
                album["late:1"] = blurred
                _ = screen.images.invalidate(["late:1"])
            }
        }
        let fading = try play(from: "late:1")
        XCTAssertEqual(fading, try play(from: ""))
        XCTAssertNotEqual(fading, try shot(try screen("Image(\"late:2\").frame(width: 40, height: 40)")))
    }

    func testAnEffectShowsThePictureThatArrivesWhileItRuns() throws {
        func play(_ arrivals: [Int: Images.ThemePicture]) throws -> (picture: Data, running: Int) {
            (watched, asked, album) = (["late:1"], [], [:])
            album["late:1"] = arrivals[-1]
            let screen = try screen("""
            import effects
            on go() { effects.play("late:1", "row", ["size": 40, "duration": 100]) }
            ZStack { Rect().frame(width: 60, height: 60).id("row") }.fillWidth().fillHeight()
            """)
            return (try shot(screen, steps: 3) { [unowned self] step in
                if step == 0 { XCTAssertTrue(screen.runtime.handle("go", [])) }
                guard let arrived = arrivals[step] else { return }
                album["late:1"] = arrived
                XCTAssertTrue(screen.images.invalidate(["late:1"]))
            }, screen.overlayEffects.count)
        }
        let early = try play([-1: sharp]), late = try play([-1: blurred, 1: sharp])
        XCTAssertEqual(asked, ["late:1", "late:1"])
        XCTAssertEqual(late.picture, early.picture)
        XCTAssertNotEqual(try play([-1: blurred]).picture, early.picture)
        XCTAssertEqual([early.running, late.running, try play([:]).running], [1, 1, 0])
    }

    func testOnlyAnEmojiOfAReactionIsWrittenAsText() throws {
        func texts(_ reaction: String) throws -> Int {
            let screen = try Screen(document: LoomCompiler.compile("Media(\"chat-reaction-emoji:\(reaction)\").frame(width: 16, height: 16)"), title: "", size: CGSize(width: 400, height: 300), state: [:])
            screen.type.recorded = []
            screen.frame(size, scale: 1, time: 0)
            return try XCTUnwrap(screen.type.recorded).count
        }
        for emoji in ["🔥", "👍🏽", "❤️", "👩‍💻"] { XCTAssertEqual(try texts(emoji), 1, emoji) }
        for name in ["bubble.12.sticker.16.0.👍.", "chathost:e:12:loop", ""] { XCTAssertEqual(try texts(name), 0, name) }
    }
}

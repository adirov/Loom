@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest
#if os(Linux)
@testable import LoomUI
#endif

final class HoldsFirstTests: XCTestCase {
    private enum Step {
        case arrives(String, Ink?)
        case sets(String, Value)
    }

    private final class Stage {
        let screen: Screen
        let steps: [Step]
        let reusesImages: Bool
        var pictures: [String: UInt32] = [:]
        var time = 0.0
        static let size = CGSize(width: 120, height: 120)

        init(_ source: String, _ steps: [Step], reusesImages: Bool = false, state: [String: Value] = [:]) throws {
            screen = try Screen(document: LoomCompiler.compile(source), title: "", size: Self.size, state: state)
            (self.steps, self.reusesImages) = (steps, reusesImages)
            screen.clock.uptime = { [unowned self] in time }
            screen.images.host = { [unowned self] name, _ in pictures[name].map { HostPicture(id: $0) } }
        }

        deinit { pictures.values.forEach(loom_image_close) }

        func run(_ step: Step) {
            switch step {
            case let .arrives(name, ink):
                let old = pictures.removeValue(forKey: name)
                guard let ink else { return old.map(loom_image_close) ?? () }
                let id = reusesImages ? old ?? loom_image_create() : loom_image_create()
                if ink.a > 0 { XCTAssertTrue(loom_image_show(id, 1, 1, [UInt8(ink.r * 255), UInt8(ink.g * 255), UInt8(ink.b * 255), UInt8(ink.a * 255)], 4)) }
                pictures[name] = id
                if let old, old != id { loom_image_close(old) }
            case let .sets(name, value): screen.change(0) { $0.set(name, value) }
            }
        }

        func frame(scale: Double = 1) { screen.frame(Self.size, scale: scale, time: time) }
    }

    private static let red = Ink(1, 0, 0), green = Ink(0, 1, 0), blue = Ink(0, 0, 1), loading = Ink(0, 0, 0, 0)

    private static let source = """
    state name = "one"
    state hold = true
    state side = 40
    state gray = false
    state shown = true
    ZStack(alignment: .topLeading) {
        if shown { Image(name).holdsFirst(hold).grayscale(linear: gray).frame(width: side, height: side) }
    }.fillWidth().fillHeight()
    """

    private func picture(_ stage: Stage, _ count: Int) throws -> TestPNG.Picture {
        try XCTUnwrap(TestPNG.decode(captureData(Stage.size, frame: { stage.frame(scale: $0) }, step: { index in
            guard index < count else { return false }
            stage.time = Double(index + 1) / 60
            stage.run(stage.steps[index])
            return true
        })))
    }

    private func name(_ picture: TestPNG.Picture, _ x: Int = 20, _ y: Int = 20) -> String {
        switch picture.rgb(x, y) {
        case let (r, g, b) where r > 200 && g < 60 && b < 60: return "red"
        case let (r, g, b) where r < 60 && g > 200 && b < 60: return "green"
        case let (r, g, b) where r < 60 && g < 60 && b > 200: return "blue"
        default: return "none"
        }
    }

    private func names(_ steps: [Step], source: String = source, reusesImages: Bool = false) throws -> [String] {
        try (1...steps.count).map { name(try picture(Stage(source, steps, reusesImages: reusesImages), $0)) }
    }

    #if LOOM_CAPTURE
    func testOneBlankFrameWhileOpeningAPhoto() throws {
        for hold in [false, true] {
            let findings = try checkPictures([Self.red, nil, Self.red], hold: hold)
            XCTAssertEqual(findings.map(\.frame), hold ? [] : [1])
            XCTAssertEqual(findings.map(\.element), hold ? [] : ["photo"])
            XCTAssertEqual(findings.map(\.line), hold ? [] : [7])
        }
    }

    func testAFirstLoadAReplacementAndALongerWaitAreNotFlashes() throws {
        for colors in [[nil, nil, Self.red], [Self.red, nil, Self.green], [Self.red, nil, nil, Self.red], [Self.red, Self.green, Self.red]] {
            XCTAssertTrue(try checkPictures(colors).isEmpty)
        }
    }

    func testFlashesIgnoreAnAnimationAResizeAndAChangeOfRows() throws {
        for changes in [CheckFrame.Changes(animating: true), .init(resized: true), .init(rows: true)] {
            XCTAssertTrue(try checkPictures([Self.red, nil, Self.red], change: changes).isEmpty)
        }
    }

    private func checkPictures(_ colors: [Ink?], hold: Bool = false, change: CheckFrame.Changes = .init()) throws -> [CheckFinding] {
        let stage = try Stage(Self.source, [], state: ["hold": .bool(hold)])
        let check = PictureFlashes()
        var findings: [CheckFinding] = []
        func image(_ element: Element) -> Element? {
            if element.kind == .image { return element }
            for child in element.children {
                if let found = image(child) { return found }
            }
            return nil
        }
        var index = 0
        try ScreenCheck.host(scale: 1) {
            guard index < colors.count else { return false }
            let color = colors[index]
            stage.time = Double(index + 1) / 60
            stage.run(.arrives("one", color))
            stage.frame()
            let photo = try XCTUnwrap(stage.screen.runtime.root.flatMap(image))
            let item = CheckItem(element: photo, name: "photo", line: 7, origin: .zero, size: photo.frame.size, parent: nil, scrollers: [])
            let frame = CheckFrame(data: "mock", step: "open", index: index, items: [item], changed: index == 1 ? change : .init(), screen: stage.screen)
            findings += check.see(frame)
            index += 1
            return true
        }
        return findings + check.finish()
    }
    #endif

    func testLaterPicturesWaitUntilTheModifierIsOff() throws {
        let steps: [Step] = [.arrives("one", Self.red), .arrives("one", Self.green), .arrives("one", Self.blue), .sets("side", .int(44)), .sets("hold", .bool(false)), .arrives("one", Self.red)]
        for effect in ["", ".layerEffect(\"grayscale\", 0)"] {
            for reusesImages in [false, true] {
                let source = Self.source.replacingOccurrences(of: ".holdsFirst(hold)", with: ".holdsFirst(hold)" + effect)
                XCTAssertEqual(try names(steps, source: source, reusesImages: reusesImages), ["red", "red", "red", "red", "blue", "red"], "\(effect) \(reusesImages)")
            }
        }
    }

    func testANewNameStartsOver() throws {
        let steps: [Step] = [.arrives("one", Self.red), .arrives("two", Self.green), .arrives("one", Self.blue), .sets("name", .string("two")), .arrives("two", Self.red), .sets("name", .string("one"))]
        XCTAssertEqual(try names(steps), ["red", "red", "red", "green", "green", "blue"])
    }

    func testAPictureThatIsStillLoadingIsNotTheFirst() throws {
        let steps: [Step] = [.arrives("one", nil), .arrives("one", Self.loading), .arrives("one", Self.green), .arrives("one", Self.loading), .arrives("one", nil), .arrives("one", Self.red), .sets("hold", .bool(false))]
        XCTAssertEqual(try names(steps), ["none", "none", "green", "green", "green", "green", "red"])
    }

    func testAnotherTintStartsOver() throws {
        let source = "state tint = \"#ff0000\"\nZStack(alignment: .topLeading) { Image(\"one\").holdsFirst().tint(tint).frame(width: 40, height: 40) }.fillWidth().fillHeight()"
        let steps: [Step] = [.arrives("one", Self.green), .arrives("one", Ink(0, 0, 0, 0.001)), .sets("tint", .string("#0000ff")), .arrives("one", Self.green)]
        XCTAssertEqual(try names(steps, source: source), ["red", "red", "none", "none"])
    }

    func testAViewThatComesBackStartsOver() throws {
        let steps: [Step] = [.arrives("one", Self.red), .arrives("one", Self.green), .sets("shown", .bool(false)), .sets("shown", .bool(true)), .arrives("one", Self.blue)]
        XCTAssertEqual(try names(steps), ["red", "red", "none", "green", "green"])
    }

    func testANameThatFadesOutKeepsItsFirstPicture() throws {
        let source = Self.source.replacingOccurrences(of: ".holdsFirst(hold)", with: ".holdsFirst(hold).crossfade(100, hosted: true)")
        let steps: [Step] = [.arrives("one", Self.red), .arrives("two", Self.green), .arrives("one", Self.blue), .sets("name", .string("two")), .arrives("two", Self.blue), .arrives("one", Self.green)]
        XCTAssertEqual(try names(steps, source: source), ["red", "red", "red", "red", "red", "red"])
    }

    func testRowsOfAListKeepTheirPictures() throws {
        let source = """
        state hold = true
        ScrollView {
            List(spacing: 0) {
                for i in range(30) key i {
                    HStack(spacing: 0) { Image("held" + i).holdsFirst(hold).frame(width: 40, height: 40) Image("free" + i).frame(width: 40, height: 40) }
                }
            }
        }.fillWidth().fillHeight()
        """
        let count = 3
        func arrive(_ ink: Ink) -> [Step] { (0..<count).flatMap { [Step.arrives("held\($0)", ink), .arrives("free\($0)", ink)] } }
        let steps = arrive(Self.red) + arrive(Self.green) + [.sets("hold", .bool(false))]
        for (step, held, free) in [(count * 2, "red", "red"), (count * 4, "red", "green"), (count * 4 + 1, "green", "green")] {
            let stage = try Stage(source, steps), picture = try picture(stage, step)
            XCTAssertGreaterThan(stage.screen.replayedRows, 0)
            for row in 0..<count {
                XCTAssertEqual(name(picture, 20, row * 40 + 20), held, "row \(row) after \(step)")
                XCTAssertEqual(name(picture, 60, row * 40 + 20), free, "row \(row) after \(step)")
            }
        }
    }

    func testAKeptPictureIsReplayedWithItsRowWhileAnotherWaits() throws {
        let still = [Step](repeating: .arrives("other", nil), count: 8), steps = [.arrives("one", Self.red)] + still + [.arrives("one", Self.green)]
        for (modifier, last) in [(".holdsFirst()", 3), ("", 0)] {
            let source = "ScrollView { List { for i in range(3) key i { HStack { Image(\"one\")\(modifier).frame(width: 30, height: 30) } } } }.fillWidth().fillHeight()"
            let replayed = try (8...10).map { count -> Int in
                let stage = try Stage(source, steps)
                _ = try picture(stage, count)
                return stage.screen.replayedRows
            }
            XCTAssertEqual([replayed[1] - replayed[0], replayed[2] - replayed[1]], [3, last], "\(modifier) \(replayed)")
        }
    }

    func testOnlyAViewWithTheModifierMakesAPictureAndClosesItAfterwards() throws {
        for (modifier, copies) in [("", 0), (".holdsFirst(false)", 0), (".holdsFirst()", 1)] {
            let stage = try Stage("state shown = true\nVStack { if shown { Image(\"one\")\(modifier).frame(width: 40, height: 40) } }.fillWidth().fillHeight()", [])
            stage.run(.arrives("one", Self.red))
            let free = loom_image_create()
            loom_image_close(free)
            for _ in 0..<3 { stage.frame() }
            XCTAssertEqual(loom_image_width(free), UInt32(copies), modifier)
            stage.run(.arrives("one", Self.green))
            stage.run(.sets("shown", .bool(false)))
            for _ in 0..<3 { stage.frame() }
            XCTAssertEqual(loom_image_width(free), stage.pictures["one"] == free ? 1 : 0, modifier)
        }
    }

    #if os(Linux)
    private struct Mac {
        private final class Picture {
            let name: String
            init(_ name: String) { self.name = name }
        }

        private var state = LoomSourceImageState<Picture>()
        private var arrived: [String: Picture] = [:]
        private var contents: Picture?
        private var name = "one", side: CGFloat = 40, gray = false, holds = true
        var shown: String { contents?.name ?? "none" }

        private mutating func arrive() {
            guard let picture = arrived[name], state.accept(hasImage: true, animated: false) != nil else { return }
            if case .shown = state.arrive(picture, animated: false, holdsFirst: holds && contents != nil) { contents = picture }
        }

        private mutating func load() {
            let next = LoomSourceImageKey(name: name, width: side, height: side, scale: 1, options: nil, gray: gray)
            guard next != state.key else { return }
            let change = state.change(to: next, hasPicture: contents != nil, sameContent: contents != nil && state.key?.name == name, crossfade: nil)
            state.start(change)
            if change.clearsWhilePending { contents = nil }
            arrive()
        }

        mutating func run(_ step: Step) {
            load()
            switch step {
            case let .arrives(name, ink):
                arrived[name] = Picture(ink == HoldsFirstTests.red ? "red" : ink == HoldsFirstTests.green ? "green" : "blue")
                if name == self.name { arrive() }
            case let .sets(key, value):
                switch key {
                case "name": name = value.asString ?? ""
                case "side": side = CGFloat(value.asDouble ?? 0)
                case "gray": gray = value.isTruthy
                default: holds = value.isTruthy
                }
                load()
                if !holds, let held = state.letGo() { contents = held.image }
            }
        }
    }

    func testTheSameStepsShowTheSamePicturesAsInLoomUI() throws {
        var random = SplitMix(seed: 2829), changes = 0
        for round in 0..<20 {
            let inks = [Self.red, Self.green, Self.blue], names = ["one", "two"]
            let steps: [Step] = names.map { .arrives($0, inks.randomElement(using: &random)) } + (0..<10).map { _ in
                switch Int.random(in: 0..<10, using: &random) {
                case 0..<5: return .arrives(names.randomElement(using: &random) ?? "one", inks.randomElement(using: &random))
                case 5: return .sets("name", .string(names.randomElement(using: &random) ?? "one"))
                case 6: return .sets("side", .int(Int.random(in: 40...60, using: &random)))
                case 7: return .sets("gray", .bool(Bool.random(using: &random)))
                default: return .sets("hold", .bool(Bool.random(using: &random)))
                }
            }
            var mac = Mac()
            let expected = steps.map { step -> String in
                mac.run(step)
                return mac.shown
            }
            changes += zip(expected, expected.dropFirst()).filter { $0 != $1 }.count
            XCTAssertEqual(try self.names(steps), expected, "round \(round): \(steps)")
        }
        XCTAssertGreaterThan(changes, 12)
    }

    private struct SplitMix: RandomNumberGenerator {
        var seed: UInt64

        mutating func next() -> UInt64 {
            seed &+= 0x9e37_79b9_7f4a_7c15
            var z = seed
            z = (z ^ (z >> 30)) &* 0xbf58_476d_1ce4_e5b9
            z = (z ^ (z >> 27)) &* 0x94d0_49bb_1331_11eb
            return z ^ (z >> 31)
        }
    }
    #endif
}

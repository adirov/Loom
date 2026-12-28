#if LOOM_PORTABLE
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableThemeSourceTests: XCTestCase {
    private let frame = CGRect(x: 0, y: 0, width: 200, height: 40)

    private func document(_ sources: String, body: String = "Rect()") throws -> Document {
        try LoomCompiler.compile("import theme\n\(sources)\n\(body)")
    }

    private func components(_ theme: LoomTheme, _ token: String) -> Value {
        .list(theme.colorOrNil(.token(token)).flatMap(LoomTheme.srgbComponents)?.map(Value.double) ?? [])
    }

    func testThemeSourcesFollowTheViewAndItsContext() throws {
        let doc = try document("""
        state key = 0 from theme.key()
        state ink = nil from theme.components(.text)
        state pair = nil from theme.components([.accent, "#ff000080", "nosuchtoken"])
        """, body: "Text(str(key)).id(\"label\")")
        let view = LoomView(document: doc, frame: frame)
        func check(_ theme: LoomTheme) {
            XCTAssertEqual(view.runtime.value(of: "key"), .int(theme.identity))
            XCTAssertEqual(view.element(id: "label")?.style.text, String(theme.identity))
            XCTAssertEqual(view.runtime.value(of: "ink"), components(theme, "text"))
            let pair = view.runtime.value(of: "pair")?.asList
            XCTAssertEqual(pair?.first, components(theme, "accent"))
            XCTAssertEqual(pair?.last, .null)
            XCTAssertEqual(pair?.dropFirst().first?.asList?.last?.asDouble ?? 0, 128.0 / 255, accuracy: 0.001)
        }
        check(.light)
        var custom = LoomTheme.light
        custom.colors["text"] = .loomRGB(0x123456)
        view.theme = custom
        check(custom)
        custom.fontSizes["body"] = (18, "regular")
        view.theme = custom
        check(custom)
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        check(.dark)
    }

    func testANewThemeFontIsMeasuredAgain() throws {
        let body = "VStack { Rectangle().frame(width: text.measure(\"Chats\", [\"style\": \"body\"])[0], height: 10).id(\"title\") }"
        let view = LoomView(document: try document("import text", body: body), frame: frame, trust: .app)
        func width() throws -> CGFloat { view.updateNow(); return view.rect(of: try XCTUnwrap(view.element(id: "title"))).width }
        let before = try width()
        view.theme = LoomTheme(colors: [:], fontSizes: ["body": (30, "regular")], isDark: false)
        XCTAssertGreaterThan(try width(), before * 1.5)
    }

    func testScaleTracksWindowChangesWithoutImagesOrExtraLayout() throws {
        let view = LoomView(document: try document("state density = 9 from theme.scale()"), frame: frame)
        let window = LoomViewWindow(size: frame.size)
        func scale() -> Double? { view.runtime.value(of: "density")?.asDouble }
        XCTAssertEqual(scale(), 1)
        window.backingScaleFactor = 2
        window.root.addSubview(view)
        XCTAssertEqual(scale(), 2)
        window.backingScaleFactor = 1.5
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateIfPending()
        XCTAssertEqual(scale(), 1.5)
        XCTAssertFalse(view.hasPendingUpdate)
        var updates = 0
        view.onUpdate = { _ in updates += 1 }
        view.updateIfPending()
        XCTAssertEqual(updates, 0)
        view.removeFromSuperview()
        XCTAssertEqual(scale(), 1)
        view.images = LoomPickedImages()
        view.theme.imageScale = 4
        window.root.addSubview(view)
        XCTAssertEqual(scale(), 1.5)
        window.backingScaleFactor = 3
        view.updateIfPending()
        XCTAssertEqual(scale(), 3)
    }

    func testLayerScaleIsReadyWhenSourcesStart() throws {
        let doc = try document("state density = 9 from theme.scale()")
        let host = LoomLayerHost(document: doc, size: frame.size, scale: 3, rendersInitially: false)
        XCTAssertEqual(host.value(of: "density")?.asDouble, 3)
        host.updateNow()
        host.scale = 1.5
        XCTAssertTrue(host.hasPendingUpdate)
        host.updateNow()
        XCTAssertEqual(host.value(of: "density")?.asDouble, 1.5)
        let delayed = LoomLayerHost(document: doc, size: frame.size, scale: 2, startsSources: false)
        XCTAssertEqual(delayed.value(of: "density")?.asDouble, 9)
        delayed.startSources()
        XCTAssertEqual(delayed.value(of: "density")?.asDouble, 2)
    }

    func testFirstEmissionCanChangeTheWindowScale() throws {
        let doc = try document("""
        state density = 0 from theme.scale()
        on change(name) { emit("changed") }
        """)
        let view = LoomView(document: doc, frame: frame, trust: .app, startsSources: false)
        let window = LoomViewWindow(size: frame.size)
        window.root.addSubview(view)
        view.onEmit = { [weak window] _, _ in window?.backingScaleFactor = 2 }
        view.startSources()
        view.updateIfPending()
        XCTAssertEqual(view.runtime.value(of: "density")?.asDouble, 2)
    }

    func testFirstEmissionCanChangeTheTheme() throws {
        let doc = try document("""
        state key = 0 from theme.key()
        on change(name) { emit("changed") }
        """)
        let view = LoomView(document: doc, frame: frame, trust: .app, startsSources: false)
        view.onEmit = { [weak view] _, _ in view?.theme = .dark }
        view.startSources()
        XCTAssertEqual(view.runtime.value(of: "key"), .int(LoomTheme.dark.identity))
    }

    func testChangingTheTokenDuringStartupDoesNotLeakSubscriptions() throws {
        let doc = try document("""
        state token = "text"
        state first = nil from theme.components(token)
        state second = nil from theme.components(token)
        on change(name) { emit("changed") }
        """)
        let view = LoomView(document: doc, frame: frame, trust: .app, startsSources: false)
        view.onEmit = { [weak view] _, _ in
            guard let view else { return }
            view.onEmit = nil
            view.runtime.set("token", .string("accent"))
            view.theme = .dark
        }
        func check(_ theme: LoomTheme, listeners: Int) {
            XCTAssertEqual(view.themeListeners.count, listeners)
            XCTAssertEqual(view.runtime.value(of: "first"), components(theme, "accent"))
            XCTAssertEqual(view.runtime.value(of: "second"), components(theme, "accent"))
        }
        view.startSources()
        check(.dark, listeners: 2)
        view.setPlaybackActive(false)
        view.theme = .light
        check(.dark, listeners: 0)
        view.setPlaybackActive(true)
        check(.light, listeners: 2)
        view.setPlaybackActive(false)
        view.setPlaybackActive(true)
        check(.light, listeners: 2)
        view.update(context: view.context, document: try LoomCompiler.compile("Rect()"))
        XCTAssertTrue(view.themeListeners.isEmpty)
        let window = LoomViewWindow(size: frame.size)
        window.root.addSubview(view)
        window.backingScaleFactor = 2
        XCTAssertFalse(view.hasPendingUpdate)
    }

    func testGrayscaleTokenHasFourSRGBComponents() throws {
        var theme = LoomTheme.light
        theme.colors["ink"] = LoomColor(gray: 0.5, alpha: 0.5)
        let view = LoomView(document: try document("state ink = nil from theme.components(.ink)"), theme: theme, frame: frame)
        let parts = view.runtime.value(of: "ink")?.asList
        XCTAssertEqual(parts?.count, 4)
        XCTAssertEqual(parts?.last?.asDouble, 0.5)
    }
}
#endif

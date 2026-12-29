import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ChatlistFoldersPagerTests: XCTestCase {
    private final class Side {
        let session: LoomLayoutSession
        let measurer = RelayoutFuzzTests.Measurer()
        var engine: LoomHostLayout { session.engine }
        let size: CGSize

        init(holds: Bool = true, size: CGSize = CGSize(width: 420, height: 800), page: Int = 0) throws {
            let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent("Benchmarks/LoomLayoutBench/Scenes/Scenarios")
            let source = try String(contentsOf: folder.appendingPathComponent("chatlist-folders.loom"), encoding: .utf8)
            let document = try LoomCompiler.compile(source, modules: { path, _ in
                let module = folder.appendingPathComponent(URL(fileURLWithPath: path).lastPathComponent)
                return LoomModuleSource(id: module.path, text: try String(contentsOf: module, encoding: .utf8))
            }, sourceID: "chatlist-folders.loom")
            session = LoomLayoutSession(document: document, state: [
                "all": .list((0..<80).map { Self.chat($0, "all") }),
                "people": .list((0..<60).map { Self.chat($0, "people") }),
                "groups": .list((0..<60).map { Self.chat($0, "groups") }),
                "channels": .list((0..<60).map { Self.chat($0, "channels") }),
                "page": .int(page),
                "shown": .int(page)
            ], measurer: measurer, trust: .app, visibleRowsOnly: true)
            self.size = size
            engine.holdsHiddenPages = holds
            layout()
        }

        static func chat(_ i: Int, _ prefix: String) -> Value {
            .record([
                "id": .int(i), "order": .int(i), "title": .string("\(prefix) \(i)"), "hue": .int(i * 17 % 360),
                "online": .bool(i % 3 == 0), "secret": .bool(false), "verified": .bool(i % 5 == 0), "muted": .bool(i % 4 == 0),
                "sent": .bool(i % 2 == 0), "read": .bool(true), "time": .string("12:01"), "typing": .string(""),
                "author": .string(""), "text": .string("preview \(prefix) \(i) with several words here"), "mention": .bool(false),
                "unread": .int(i % 3 == 0 ? i + 1 : 0), "pinned": .bool(i < 4)
            ])
        }

        func pager() -> Element {
            var found: Element?
            func walk(_ e: Element) {
                if found == nil, e.isPager { found = e }
                for c in e.children where found == nil { walk(c) }
            }
            walk(session.runtime.root)
            return found!
        }

        func layout(_ size: CGSize? = nil) {
            _ = session.runtime.flush()
            engine.placePage(session.runtime, in: size ?? self.size, realizedRowsOnly: true)
            realize(size ?? self.size)
        }

        func realize(_ size: CGSize) {
            for _ in 0..<16 {
                var changed = false
                for fe in session.runtime.lazyForEaches {
                    if fe.hiddenPage != nil { continue }
                    guard let list = fe.layoutParent, fe.rowCount > 0, fe.rowOffsets.count == fe.rowCount else { continue }
                    var offset = list.style.padding.top
                    var node = list
                    var scroller: Element?
                    while let parent = node.layoutParent {
                        offset += node.frame.minY
                        if parent.kind == .scroll { scroller = parent; break }
                        node = parent
                    }
                    let viewport = scroller?.frame.height ?? size.height
                    let top = (scroller?.scrollOffset.y ?? 0) - offset
                    let offsets = fe.rowOffsets
                    var i = 0
                    while i < offsets.count, offsets[i] <= top + 2 * viewport {
                        if fe.lazyRows?[i] == nil, session.runtime.realize(fe, row: i) != nil { changed = true }
                        i += 1
                    }
                }
                guard changed else { break }
                _ = session.runtime.flush()
                engine.placePage(session.runtime, in: size, realizedRowsOnly: true)
            }
        }

        func patchHiddenFolders(_ step: Int) {
            _ = session.runtime.applyListOps("all", (0..<4).map { .patch(key: .int((step + $0 * 5) % 21), fields: ["unread": .int(step + $0 + 40)], at: (step + $0 * 5) % 21) })
            _ = session.runtime.applyListOps("people", (0..<4).map { .patch(key: .int((step + $0 * 5) % 21), fields: ["text": .string("changed preview \(step) \($0) that wraps over two lines in the folder row")], at: (step + $0 * 5) % 21) })
        }

        func shownShot() -> RelayoutFuzzTests.Shot {
            var shot = RelayoutFuzzTests.Shot()
            let pager = pager()
            shot.frames.append(pager.frame)
            shot.content.append(pager.contentSize)
            for page in pager.layoutChildren where pager.pageAttached(page) { RelayoutFuzzTests.shot(page, &shot, measurer) }
            return shot
        }
    }

    func testFirstLayoutLeavesOffscreenFoldersUnmeasured() throws {
        let live = try Side()
        let pager = live.pager()
        XCTAssertEqual(pager.layoutChildren.map { $0.measuredFor != nil }, [true, false, false, false])
        XCTAssertEqual(pager.layoutChildren.map(\.frame.size), Array(repeating: pager.layoutChildren[0].frame.size, count: 4))
        XCTAssertEqual(pager.layoutChildren[1].frame.minX, pager.layoutChildren[0].frame.width)
        XCTAssertEqual(live.session.runtime.lazyForEaches.map(\.children.count).dropFirst().allSatisfy { $0 == 0 }, true)
        XCTAssertGreaterThan(live.session.runtime.lazyForEaches[0].children.count, 0)
    }

    func testHiddenFolderPatchesDoNotMeasureOffscreenRows() throws {
        let live = try Side()
        live.session.runtime.set("page", .int(2))
        live.layout()
        live.pager().pagerKeep = -1
        live.layout()
        let measures = live.engine.measureCount
        let texts = live.measurer.calls
        let unread = [1229, 1392, 1553, 1708, 1880, 1940, 1961, 1982]
        var measured: [String] = []
        live.measurer.measuredText = { measured.append($0) }
        for (step, count) in unread.enumerated() {
            live.patchHiddenFolders(step)
            live.layout()
            XCTAssertEqual(measured, ["All \(count)"])
            measured.removeAll(keepingCapacity: true)
        }
        XCTAssertEqual(live.measurer.calls - unread.count, texts)
        XCTAssertLessThan(live.engine.measureCount - measures, 40)
        XCTAssertEqual(live.engine.pagesToShape(in: live.pager()).count, 1)
    }

    func testShowingAPatchedHiddenFolderMatchesEagerLayout() throws {
        let live = try Side()
        let eager = try Side(holds: false)
        live.session.runtime.set("page", .int(2))
        eager.session.runtime.set("page", .int(2))
        live.layout()
        eager.layout()
        live.pager().pagerKeep = -1
        eager.pager().pagerKeep = -1
        live.layout()
        eager.layout()
        for step in 0..<6 {
            live.patchHiddenFolders(step)
            eager.patchHiddenFolders(step)
            live.layout()
            eager.layout()
        }
        live.session.runtime.set("page", .int(0))
        eager.session.runtime.set("page", .int(0))
        live.layout()
        eager.layout()
        live.pager().pagerKeep = -1
        eager.pager().pagerKeep = -1
        live.layout()
        eager.layout()
        XCTAssertEqual(live.shownShot(), eager.shownShot())
    }

    func testPartialSwipeLaysOutBothVisibleFolders() throws {
        let live = try Side()
        let eager = try Side(holds: false)
        live.pager().pagerKeep = 1
        eager.pager().pagerKeep = 1
        live.layout()
        eager.layout()
        XCTAssertEqual(live.pager().layoutChildren.map { live.pager().pageAttached($0) }, [true, true, false, false])
        XCTAssertNotNil(live.pager().layoutChildren[1].measuredFor)
        XCTAssertNil(live.pager().layoutChildren[2].measuredFor)
        XCTAssertEqual(live.shownShot(), eager.shownShot())
        live.patchHiddenFolders(3)
        eager.patchHiddenFolders(3)
        live.layout()
        eager.layout()
        XCTAssertEqual(live.shownShot(), eager.shownShot())
    }

    func testResizeWhileHiddenThenShowMatchesEagerLayout() throws {
        let live = try Side()
        let eager = try Side(holds: false)
        let resized = CGSize(width: 300, height: 640)
        live.layout(resized)
        eager.layout(resized)
        live.session.runtime.set("page", .int(1))
        eager.session.runtime.set("page", .int(1))
        live.layout(resized)
        eager.layout(resized)
        live.pager().pagerKeep = -1
        eager.pager().pagerKeep = -1
        live.layout(resized)
        eager.layout(resized)
        XCTAssertEqual(live.pager().layoutChildren[1].frame.size.width, 300)
        XCTAssertEqual(live.shownShot(), eager.shownShot())
    }

    func testHiddenFolderKeepsItsScrollOffset() throws {
        let live = try Side()
        live.session.runtime.set("page", .int(1))
        live.layout()
        live.pager().pagerKeep = -1
        live.layout()
        let scroll = try XCTUnwrap(live.pager().layoutChildren[1].layoutChildren.first)
        scroll.scrollOffset.y = 180
        live.session.runtime.set("page", .int(3))
        live.layout()
        live.pager().pagerKeep = -1
        live.layout()
        live.patchHiddenFolders(1)
        live.layout()
        live.session.runtime.set("page", .int(1))
        live.layout()
        live.pager().pagerKeep = -1
        live.layout()
        XCTAssertEqual(scroll.scrollOffset.y, 180)
    }

    func testProgrammaticJumpMeasuresTheDestinationFolder() throws {
        let live = try Side()
        let eager = try Side(holds: false)
        live.session.runtime.set("page", .int(3))
        eager.session.runtime.set("page", .int(3))
        live.layout()
        eager.layout()
        XCTAssertNotNil(live.pager().layoutChildren[3].measuredFor)
        live.pager().pagerKeep = -1
        eager.pager().pagerKeep = -1
        live.layout()
        eager.layout()
        XCTAssertEqual(live.shownShot(), eager.shownShot())
    }

    func testUnboundedPagerStillMeasuresEveryPage() throws {
        let runtime = try loomRuntime("""
        state page = 0
        Pager(selection: page) {
            Text("one two three four five")
            Text("six seven eight nine ten eleven")
        }
        """, state: ["page": .int(0)])
        let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
        engine.holdsHiddenPages = true
        _ = runtime.flush()
        engine.placePage(runtime, in: CGSize(width: CGFloat.infinity, height: CGFloat.infinity))
        let pager = try XCTUnwrap(runtime.root)
        XCTAssertTrue(pager.measuresPages)
        XCTAssertNotNil(pager.layoutChildren[0].measuredFor)
        XCTAssertNotNil(pager.layoutChildren[1].measuredFor)
    }

    func testEagerLayoutStillMeasuresHiddenFolders() throws {
        let eager = try Side(holds: false)
        XCTAssertEqual(eager.pager().layoutChildren.map { $0.measuredFor != nil }, [true, true, true, true])
        XCTAssertGreaterThan(eager.session.runtime.lazyForEaches[0].children.count, 0)
    }
}

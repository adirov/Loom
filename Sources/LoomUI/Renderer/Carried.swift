#if LOOM_PORTABLE
import Foundation
import LoomCore
@_spi(LoomDesktop) import LoomUI

extension Screen {
    public struct Carried {
        let view: LoomReloadState
        let field: (id: String, selection: Range<Int>)?
        var slots: [String: Value] { view.slots }

        public init(_ screen: Screen) {
            view = LoomReloadState(screen.runtime)
            let input = screen.rustFieldElement ?? screen.painter.field?.element
            field = input.flatMap(LoomFocusTraversal.fieldId).flatMap { id in screen.fieldSelection.map { (id, $0) } }
        }
    }

    func restore(_ carried: Carried) {
        for _ in 0..<4 {
            guard let row = carried.view.rowOffset(in: runtime) else { break }
            place(row.scroll, at: row.offset)
            relayout()
        }
        carried.view.restoreScrolls(in: runtime, place)
        relayout()
        guard let field = carried.field else { return }
        wantFocus(field.id, selectAll: false)
        if painter.field?.element.flatMap(LoomFocusTraversal.fieldId) == field.id { fieldSelection = field.selection }
    }

    private func place(_ scroll: Element, at offset: CGFloat) {
        scroll.scrollPosition = scroll.clampedScrollOffset(offset)
        scroll.sticksToBottom = scroll.scrollOffset.y >= scroll.maxScrollOffset - 0.5
    }
}
#endif

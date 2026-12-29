#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class DocumentSearchField: LoomSearchField {
    private static let noImage = LoomBitmap.image([0, 0, 0, 0], width: 1, height: 1, bytesPerRow: 4, space: LoomRasterSpace.sRGB)!

    private(set) weak var element: Element?
    private weak var owner: LoomView?

    init(_ element: Element, in owner: LoomView) {
        (self.element, self.owner) = (element, owner)
        super.init(frame: .zero, style: Style(background: .clear, searchImage: Self.noImage, clearImage: Self.noImage, placeholder: "", textColor: .clear, placeholderColor: .clear))
    }

    private var search: LoomSurfaceSearch? { element.flatMap { owner?.surface.search(in: $0) } }

    override var state: State { search?.isOpen == true ? .focus : .none }
    override var isResponder: Bool { search?.isResponder == true }
    override var query: String { LoomSearchFieldText.query(search?.text ?? "") }
    override var snapshot: Snapshot {
        guard let search else { return Snapshot(state: .none, query: "", responder: false) }
        return Snapshot.reported(state: search.isOpen ? .focus : .none, text: search.text, responder: search.isResponder)
    }
    override var window: LoomViewWindow? { owner?.window }
    override var textInput: LoomFocusTarget? { element.flatMap { owner?.focusTarget(of: $0) } }

    override func change(state: State, animated: Bool) {
        guard let element, let owner, state != self.state else { return }
        if state == .none { owner.surface.closeSearch(in: element) } else { _ = owner.surface.focusInput(element, selectAll: false) }
    }

    override func setString(_ string: String) {
        if let element { owner?.surface.setSearchText(LoomSearchFieldText.singleLine(string), in: element) }
    }

    override func cancelSearch() { query.isEmpty ? cancel(true) : setString("") }
}
#endif

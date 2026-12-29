import Foundation

protocol ModalStackMember: AnyObject {
    associatedtype Window: AnyObject
    var window: Window? { get }
    var isClosing: Bool { get }
    var blocksInput: Bool { get }
}

struct ModalStack<Modal: AnyObject> {
    private struct Entry {
        weak var modal: Modal?
    }

    private var entries: [Entry] = []

    var presented: [Modal] { entries.compactMap(\.modal) }

    mutating func push(_ modal: Modal) {
        entries.removeAll { $0.modal == nil }
        entries.append(Entry(modal: modal))
    }

    mutating func remove(_ modal: Modal) {
        entries.removeAll { $0.modal == nil || $0.modal === modal }
    }

    func contains(where matches: (Modal) -> Bool) -> Bool {
        entries.contains { $0.modal.map(matches) == true }
    }

    func last(where matches: (Modal) -> Bool) -> Modal? {
        entries.last { $0.modal.map(matches) == true }?.modal
    }
}

extension ModalStack where Modal: ModalStackMember {
    func receivesInput(_ modal: Modal) -> Bool {
        last(where: { $0.window === modal.window && $0.blocksInput }) === modal
    }
}

func modalInsertionAnchor<View>(
    isOverlay: Bool,
    subviews: () -> [View],
    isOverlayRoot: (View) -> Bool,
    isExternalOverlayRoot: (View) -> Bool,
    floatsAbove: @autoclosure () -> (View) -> Bool
) -> View? {
    guard !isOverlay else { return nil }
    return subviews().first { isOverlayRoot($0) || isExternalOverlayRoot($0) }
        ?? subviews().first(where: floatsAbove())
}

func modalsCoverNavigation<Modal: AnyObject>(_ presented: [Modal], inside own: Modal?, showsContent: (Modal) -> Bool, covers: (Modal) -> Bool) -> Bool {
    if let own, presented.last(where: showsContent) === own { return false }
    return presented.contains(where: covers)
}

import LoomCore

struct LoomDocumentTokenState {
    private var slot: String?
    private(set) var value: Value?

    init(document: Document, initialState: [String: Value]) {
        follow(document)
        value = slot.flatMap { slot in initialState[slot] ?? document.state.first { $0.name == slot }?.initial }
    }

    mutating func follow(_ document: Document) {
        slot = document.meta["tokensState"]?.asString
    }

    mutating func read(from runtime: LoomRustSession) {
        value = slot.flatMap { runtime.value(of: $0) }
    }

    func isStale(in runtime: LoomRustSession) -> Bool {
        guard let slot else { return false }
        return runtime.value(of: slot) != value
    }
}

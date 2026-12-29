import Foundation
@_spi(LoomTools) import LoomCore
@_spi(LoomDesktop) @testable import LoomTools

class StubTestScreen: LoomTestScreen {
    private let session: LoomDeveloperSession
    var test: LoomTestState { session.test }
    var runtime: LoomRustSession { session.runtime }
    var updates = 1

    init(_ document: Document, scenario: LoomScenario, size: CGSize = CGSize(width: 240, height: 120), diagnostics: LoomDiagnostics? = nil, profiler: LoomProfiler? = nil) throws {
        session = try LoomDeveloperSession(document, context: LoomDeveloperTools().context(for: scenario), registry: .standard, scenario: scenario,
                                           diagnostics: diagnostics, recordCalls: false, frame: CGRect(origin: .zero, size: size), profiler: profiler)
    }

    func update() { updates += 1; session.update() }
    func element(_ id: String) -> Element? { session.element(id) }
    func settle() { update() }
    func pinShift(_ element: Element) -> CGFloat { 0 }
    func isVisible(_ element: Element) -> Bool { true }
    func hiddenReason(_ element: Element) -> String? { nil }
    func tapProblem(_ element: Element) -> String? { nil }
    func tap(_ element: Element, at local: CGPoint?) -> Bool { false }
    func enter(_ text: String, into element: Element) -> Bool { false }
    func openMenu(of element: Element, at local: CGPoint?) -> Bool { false }
    func focus(on element: Element) {}
    func press(_ key: String) -> Bool { false }
    func select(_ index: Int, in element: Element) -> Bool { false }
    func move(_ element: Element, to index: Int) -> String? { nil }

    func scroll(_ element: Element, by distance: Double) { session.scroll(element, by: distance) }
}

#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomRenderer
import LoomUI

final class DocumentQuestion: DocumentCard {
    private static let question = Result { try LoomCompiler.compile(source) }
    private static let source = #"""
    meta presentation = "modal"
    meta width = 280
    meta background = "card"
    state title = ""
    state text = ""
    state ok = "OK"
    state cancel = "Cancel"
    state destructive = false
    state stacked = nil

    component Yes() { Button(ok) { emit("answer", true) }.fontSize(13).padding(h: 8).frame(minWidth: 116, height: 32).cornerRadius(8).background(destructive ? "red" : "accent") }
    component No() { Button(cancel) { emit("answer", false) }.fontSize(13).padding(h: 8).frame(minWidth: 116, height: 32).cornerRadius(8).color(.text).background("text@0.08") }
    component Row() { HStack(spacing: 8) { No() Yes() } }

    if stacked == nil { Row() } else {
        ScrollView {
            VStack(spacing: 20) {
                VStack(spacing: 8, alignment: .center) {
                    if title != "" { Text(title).font(size: 15, weight: .semibold).color(.text).textAlign(.center).lineLimit(2) }
                    if text != "" { Text(text).font(size: 13).color(.text).textAlign(.center) }
                }.fillWidth()
                if stacked { VStack(spacing: 8) { Yes().fillWidth() No().fillWidth() } } else { Row() }
            }.padding(20)
        }
    }
    """#

    private var answered: ((Bool) -> Void)?
    override var edges: CGFloat { 32 }

    private init(_ state: [String: Value], title: String, from opener: Screen, answered: @escaping (Bool) -> Void) throws {
        self.answered = answered
        let document = try Self.question.get(), row = LoomMenuLayout.naturalSize(try .chrome(document, for: opener, state: state))
        let screen = try Screen(document: document, title: title, size: .zero, state: state.merging(["stacked": .bool(row.width > 240)]) { $1 }, rightToLeft: opener.rightToLeft, images: opener.images)
        screen.takeTheme(of: opener)
        super.init(screen)
        opens = { [weak self] name, arguments in
            guard name == "answer" else { return false }
            self?.answer(arguments.first?.isTruthy == true)
            return true
        }
    }

    private func answer(_ yes: Bool) {
        let answered = answered
        self.answered = nil
        Desktop.window(of: screen).documents?.close(self)
        answered?(yes)
    }

    override func stop() {
        super.stop()
        let answered = answered
        self.answered = nil
        answered?(false)
    }

    override func takesReturn() -> Bool {
        answer(true)
        return true
    }

    override func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult? {
        ["close", "background"].contains(action) ? .invoked : super.modalPerform(action, arguments, in: modal)
    }

    @discardableResult
    static func ask(_ arguments: [Value], from screen: Screen, answered: @escaping (Bool) -> Void) -> Bool {
        guard arguments.count > 1 else { return false }
        guard let documents = Desktop.window(of: screen).documents else {
            Log.note("a question needs a window")
            return false
        }
        func word(_ index: Int, _ usual: String) -> Value { .string(arguments.count > index && !arguments[index].text.isEmpty ? arguments[index].text : usual) }
        let title = documents.top?.screen.title ?? "", destructive = arguments.count > 3 && arguments[3].isTruthy
        let state: [String: Value] = ["title": .string(arguments[0] == .null ? title : arguments[0].text), "text": .string(arguments[1].text), "ok": word(2, "OK"), "cancel": word(4, "Cancel"), "destructive": .bool(destructive)]
        do { try documents.ask(DocumentQuestion(state, title: title, from: screen, answered: answered)) } catch {
            Log.warn("\(error)")
            return false
        }
        return true
    }

    static func implement(in registry: LoomLibraries) {
        if registry.function("ui.confirm", kind: .action) != nil {
            registry.implementAction("ui.confirm") { arguments, call in
                guard let event = arguments.first?.asString, let screen = call.renderer as? Screen else { return }
                ask(Array(arguments.dropFirst()), from: screen) { if $0 { call.send(event, []) } }
            }
        }
        if registry.function("ui.confirm", kind: .async) != nil {
            registry.implementAsync("ui.confirm") { arguments, call in
                call.waiveTimeout()
                guard let screen = call.renderer as? Screen, ask(arguments, from: screen, answered: { call.reply(.bool($0)) }) else { return call.reply(.bool(false)) }
            }
        }
    }
}
#endif

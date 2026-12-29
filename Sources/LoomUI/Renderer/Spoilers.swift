import CLoomHost
import Foundation
import LoomCore

final class Spoilers {
    private struct Attachment: Equatable {
        let range: NSRange
        let image: String?
        let emoji: String?
    }

    private struct Reveal {
        let link: ElementLink
        let text: LoomParsedSpans
        let since: Double
        var hasLeft = false

        func matches(_ next: LoomParsedSpans) -> Bool {
            if text == next { return true }
            guard text.string == next.string else { return false }
            let current = text.rich, replacement = next.rich
            return current.spoilers == replacement.spoilers
                && Spoilers.concealedAttachments(current) == Spoilers.concealedAttachments(replacement)
        }
    }

    static let duration = SpoilerDustPlan.fadeDuration
    private var reveals: [ObjectIdentifier: Reveal] = [:]
    var time = 0.0

    private static func concealedAttachments(_ rich: LoomRichText) -> [Attachment] {
        rich.runs.compactMap { run in
            guard run.spoiler, run.image != nil || run.emoji != nil else { return nil }
            return Attachment(range: run.range, image: run.image, emoji: run.emoji)
        }
    }

    func reveal(_ e: Element) {
        let text = e.textRuns
        guard text.hasSpoiler else { return }
        reveals = reveals.filter { $0.value.link.element != nil }
        reveals[ObjectIdentifier(e)] = Reveal(link: e.link, text: text, since: time)
    }

    func reveals(_ e: Element) -> Bool { reveals[ObjectIdentifier(e)].map { !$0.hasLeft && $0.link === e.link && $0.matches(e.textRuns) } == true }

    func uncovered() -> [(element: Element, since: Double)] {
        if reveals.isEmpty { return [] }
        reveals = reveals.filter { _, reveal in reveal.link.element.map { reveal.hasLeft || reveal.matches($0.textRuns) } == true }
        return reveals.values.compactMap { reveal in reveal.hasLeft ? nil : reveal.link.element.map { ($0, reveal.since) } }
    }

    func cover(outside root: Element) -> Bool {
        var changed = false
        for (id, reveal) in reveals where !reveal.hasLeft {
            if let e = reveal.link.element, reveal.matches(e.textRuns) {
                if sequence(first: e, next: \.parent).contains(where: { $0 === root }) { continue }
                reveals[id]?.hasLeft = true
            } else {
                reveals[id] = nil
            }
            changed = true
        }
        return changed
    }

    func forget(_ e: Element) {
        if !reveals.isEmpty { reveals.removeValue(forKey: ObjectIdentifier(e)) }
    }

    func shown(_ e: Element, _ text: LoomParsedSpans?, drawing: Bool) -> Double {
        let id = ObjectIdentifier(e)
        guard let reveal = reveals[id], reveal.link === e.link else { return 0 }
        guard let text, text.hasSpoiler, reveal.matches(text) else {
            if drawing { reveals.removeValue(forKey: id) }
            return 0
        }
        return max(0, min(1, (time - reveal.since) / Self.duration))
    }
}

struct Dust {
    static let frame = 1.0 / 30
    private static let most = 6000.0
    private static let speck = 10.0 / 9

    struct Patch {
        let rect: CGRect
        let bounds: CGRect
        let births: Double
        let seed: Int
        var from = -Double.infinity
        var until = Double.infinity

        func specks(at time: Double, _ draw: (CGRect, Double) -> Void) {
            var values = [Double](repeating: 0, count: 3 * Int(min(Dust.most + 1, max(1, births.rounded(.up)))))
            let count = loom_word_specks(time, rect.minX, rect.minY, rect.width, rect.height, births, UInt64(seed), from, until, &values, values.count)
            for i in stride(from: 0, to: count, by: 3) {
                let dot = CGRect(x: values[i], y: values[i + 1], width: Dust.speck, height: Dust.speck)
                if bounds.contains(dot) { draw(dot, values[i + 2]) }
            }
        }
    }

    let patches: [Patch]

    init(_ rects: [CGRect], on canvas: Canvas, in window: CGRect) {
        let inset = SpoilerDustPlan.wordInset
        let rects = rects.filter { canvas.place.bounds($0).intersects(window) }.map { $0.insetBy(dx: inset, dy: inset) }.filter { !$0.isNull && $0.width > 0 && $0.height > 0 }
        let rate = min(SpoilerDustPlan.wordDensity, Self.most / max(1, rects.reduce(0) { $0 + Double($1.width * $1.height) }))
        patches = rects.enumerated().map { Patch(rect: $1, bounds: $1.insetBy(dx: -inset, dy: -inset), births: Double($1.width * $1.height) * rate, seed: $0 + 1) }
    }

    init(_ patches: [Patch], at time: Double, on canvas: Canvas, in window: CGRect) {
        self.patches = patches.filter { $0.until > time - 1 && canvas.place.bounds($0.rect).intersects(window) }
    }

    func paint(_ c: Canvas, _ ink: Ink, time: Double) {
        for patch in patches {
            var specks = Specks(c, ink, within: Area(patch.bounds))
            patch.specks(at: time) { specks.add(x: $0.minX, y: $0.minY, side: $0.width, $1) }
            specks.paint()
        }
    }
}

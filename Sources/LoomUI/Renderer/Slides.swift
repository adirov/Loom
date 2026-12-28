import CLoomHost
import Foundation
import LoomCore

struct Slide {
    private let view: ElementLink
    private let place: CGFloat
    private let distance: CGFloat
    private let start: Double
    private let curve: LoomCurve

    init(_ strip: Element, from: CGFloat, at time: Double) {
        (view, place, start) = (strip.link, strip.scrollOffset.x, time)
        curve = LoomSlideMotion.curve(over: LoomSlideMotion.duration(ofPages: strip.isPager))
        distance = strip.clampedScrollOffset(from) - strip.scrollOffset.x
    }

    var strip: Element? { view.element }
    var moves: Bool { distance != 0 }

    func offset(at time: Double) -> CGFloat? {
        time - start < curve.duration ? target + distance * CGFloat(1 - curve.progress(at: time - start)) : nil
    }

    func move(to offset: CGFloat?) {
        guard let strip else { return }
        strip.scrollOffset.x = strip.clampedScrollOffset(offset ?? target)
        guard strip.isPager else { return }
        strip.pagerOffset = strip.pagerOffset(showing: strip.scrollOffset.x)
        if offset == nil { strip.pagerKeep = -1 }
    }

    private var target: CGFloat {
        guard let strip, strip.isPager else { return place }
        return strip.pagerRest
    }
}

extension Screen {
    func startSlides(at time: Double, pagers: Bool = false) -> Bool {
        var started = false
        for strip in painter.strips.compactMap(\.element) where !pagers || strip.isPager {
            guard let from = strip.takeRevealAnimation() else { continue }
            let slide = Slide(strip, from: from, at: time)
            slides[ObjectIdentifier(strip)] = slide
            if reducesMotion || !slide.moves { land(strip) } else { slide.move(to: slide.offset(at: time)) }
            started = true
        }
        return started
    }

    func stepSlides(at time: Double, pagers: Bool? = nil) {
        if pagers == true { steppedPagers = true }
        for (id, slide) in slides {
            guard let strip = slide.strip else {
                slides[id] = nil
                continue
            }
            if let pagers, strip.isPager != pagers { continue }
            guard strip.revealAnimationFrom.isNaN else {
                slides[id] = nil
                continue
            }
            if fieldIsVisible(strip), let offset = slide.offset(at: time) { slide.move(to: offset) } else { land(strip) }
        }
    }

    func land(_ strip: Element) {
        guard let slide = slides.removeValue(forKey: ObjectIdentifier(strip)) else { return }
        slide.move(to: nil)
        landed = true
        loom_host_redraw()
    }
}

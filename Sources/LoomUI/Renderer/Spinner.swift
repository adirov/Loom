import CLoomHost
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

struct SpinnerSegment: Equatable {
    var start: CGPoint
    var end: CGPoint
    var width: Double
    var alpha: Double
}

enum DesktopSpinner {
    static func phase(at time: Double) -> Int {
        let steps = Int((time / SpinnerDrawing.stepInterval).rounded(.down))
        return (steps % SpinnerDrawing.finCount + SpinnerDrawing.finCount) % SpinnerDrawing.finCount
    }

    static func wake(at time: Double) -> Double {
        let step = SpinnerDrawing.stepInterval
        return max(0.001, (time / step).rounded(.down) * step + step - time)
    }

    static let alphas = (0..<SpinnerDrawing.finCount).map { Double(max(SpinnerDrawing.alpha(at: $0, phase: 0), SpinnerDrawing.stoppedAlpha)) }

    static func colorRef(_ e: Element) -> ColorRef? {
        e.style.foreground ?? e.style.tint
    }

    static func segments(in rect: CGRect, at time: Double) -> [SpinnerSegment] {
        let geometry = SpinnerDrawing.geometry(for: LoomSize(width: rect.width, height: rect.height))
        guard geometry.lineWidth > 0, geometry.finStart != geometry.finEnd else { return [] }
        let phase = phase(at: time), center = CGPoint(x: rect.minX + geometry.center.x, y: rect.minY + geometry.center.y)
        return (0..<SpinnerDrawing.finCount).map { fin in
            let angle = SpinnerDrawing.stepAngle * CGFloat(fin)
            let start = rotated(geometry.finStart, angle), end = rotated(geometry.finEnd, angle)
            return SpinnerSegment(start: CGPoint(x: center.x + start.x, y: center.y + start.y),
                                  end: CGPoint(x: center.x + end.x, y: center.y + end.y),
                                  width: Double(geometry.lineWidth), alpha: alphas[(SpinnerDrawing.finCount - fin + phase) % SpinnerDrawing.finCount])
        }
    }

    private static func rotated(_ point: LoomPoint, _ angle: CGFloat) -> LoomPoint {
        let cosine = cos(angle), sine = sin(angle)
        return LoomPoint(x: point.x * cosine - point.y * sine, y: point.x * sine + point.y * cosine)
    }
}

extension Painter {
    func spinnerFins(_ e: Element, _ pause: inout LoomPausedLoop, _ c: Canvas, _ rect: CGRect, _ ink: Ink) {
        pause.follow(animations.pausesLoops(e), at: time)
        let now = pause.time(at: time), segments = DesktopSpinner.segments(in: rect, at: now)
        guard !segments.isEmpty else { return }
        let count = segments.count, phase = DesktopSpinner.phase(at: now)
        let turn = DesktopSpinner.alphas.map { ink.faded(c.alpha * $0).packed }, colors = turn + turn
        var isPlayed = true
        for (fin, segment) in segments.enumerated() {
            loom_path_begin()
            c.move(Double(segment.start.x), Double(segment.start.y))
            c.line(Double(segment.end.x), Double(segment.end.y))
            let first = (count - fin) % count
            isPlayed = (pause.isPaused || loom_path_cycle_part(colors, first, count, now, SpinnerDrawing.stepInterval)) && isPlayed
            loom_path_stroke(colors[first + phase], Float(segment.width * c.t.magnitude), 1, 1)
        }
        if !isPlayed { again(DesktopSpinner.wake(at: now)) }
    }
}

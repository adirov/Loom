import AppKit

final class RetinaTestWindow: NSWindow {
    override var backingScaleFactor: CGFloat { 2 }
}

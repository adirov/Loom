import Foundation
@testable import LoomCore
@testable import LoomRenderer

extension Screen {
    /// Where a person sees the list: Rust holds the offset of a list it draws, and the `Element` of Swift stays where it was until the page goes back to Swift.
    func shownOffset(of element: Element) -> CGPoint {
        #if os(Linux) || os(Windows)
        if drawsRustPage, let scroll = hostedPage?.scrolls.first(where: { $0.node == element.node }) { return scroll.offset }
        #endif
        return element.scrollOffset
    }

    /// The furthest offset a person can scroll a list to.
    func shownEnd(of element: Element) -> CGFloat {
        #if os(Linux) || os(Windows)
        if drawsRustPage, let scroll = hostedPage?.scrolls.first(where: { $0.node == element.node }) { return max(0, scroll.content.height - scroll.size.height) }
        #endif
        return element.maxScrollOffset
    }
}

extension Screen {
    /// How far a person sees the list pulled past its end (negative past the start).
    func shownPull(of element: Element) -> CGFloat {
        #if os(Linux) || os(Windows)
        if drawsRustPage, let scroll = hostedPage?.scrolls.first(where: { $0.node == element.node }) {
            return scroll.offset.y - min(max(0, scroll.offset.y), max(0, scroll.content.height - scroll.size.height))
        }
        #endif
        return element.overscrollY
    }
}

extension Screen {
    /// A glide goes on in the page that Rust holds.
    var glidesInRustPage: Bool {
        #if os(Linux) || os(Windows)
        return drawsRustPage && glideOwner.map { $0.kind == .page && $0.time != nil } == true
        #else
        return false
        #endif
    }
}

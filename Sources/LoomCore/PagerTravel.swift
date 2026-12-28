import Foundation

extension Element {
    public var pageWidth: CGFloat { max(0, frame.width - storedStyle.padding.horizontal) }

    package func pagerRest(page: Int, width: CGFloat) -> CGFloat {
        CGFloat(rightToLeft ? max(0, pageCount - 1 - page) : page) * width
    }

    func pagerScroll(page: Int, offset: CGFloat, width: CGFloat) -> CGFloat {
        rightToLeft ? pagerRest(page: page, width: width) + offset : CGFloat(page) * width - offset
    }

    public var pagerRest: CGFloat { pagerRest(page: selectedPage, width: pageWidth) }

    public func pagerOffset(showing x: CGFloat) -> CGFloat {
        rightToLeft ? x - pagerRest : pagerRest - x
    }

    package func placePager(offset: CGFloat, width: CGFloat) {
        pagerOffset = offset
        scrollOffset.x = pagerScroll(page: selectedPage, offset: offset, width: width)
    }

    package func pagerPosition(width: CGFloat) -> CGFloat { CGFloat(selectedPage) - pagerOffset / width }
}

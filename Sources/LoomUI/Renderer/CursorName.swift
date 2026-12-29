import CLoomHost
import LoomCore

enum CursorName {
    private static let kinds: [LoomCursorName: Int] = [
        .pointingHand: LOOM_CURSOR_POINTING_HAND, .crosshair: LOOM_CURSOR_CROSSHAIR,
        .iBeam: LOOM_CURSOR_I_BEAM, .iBeamVertical: LOOM_CURSOR_I_BEAM_VERTICAL,
        .openHand: LOOM_CURSOR_OPEN_HAND, .closedHand: LOOM_CURSOR_CLOSED_HAND,
        .resizeLeftRight: LOOM_CURSOR_RESIZE_LEFT_RIGHT, .resizeUpDown: LOOM_CURSOR_RESIZE_UP_DOWN,
        .resizeLeft: LOOM_CURSOR_RESIZE_LEFT, .resizeRight: LOOM_CURSOR_RESIZE_RIGHT,
        .resizeUp: LOOM_CURSOR_RESIZE_UP, .resizeDown: LOOM_CURSOR_RESIZE_DOWN,
        .resizeNorthWestSouthEast: LOOM_CURSOR_RESIZE_NWSE, .resizeNorthEastSouthWest: LOOM_CURSOR_RESIZE_NESW,
        .dragCopy: LOOM_CURSOR_DRAG_COPY, .dragLink: LOOM_CURSOR_DRAG_LINK,
        .contextualMenu: LOOM_CURSOR_CONTEXTUAL_MENU, .operationNotAllowed: LOOM_CURSOR_NOT_ALLOWED,
    ]

    static func kind(_ name: String) -> UInt32 {
        UInt32(LoomCursorName(named: name).flatMap { kinds[$0] } ?? LOOM_CURSOR_ARROW)
    }
}

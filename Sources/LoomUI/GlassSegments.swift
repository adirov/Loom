import LoomCore

public enum LoomSegmentsLens {
    public static var enabled: () -> Bool = { !LoomView.input.reducesTransparency }
}

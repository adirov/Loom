// swift-tools-version:5.9
import PackageDescription
import Foundation

let loom = ProcessInfo.processInfo.environment["LOOM_REFERENCE"] ?? "../../.."
let rustLibrary = Context.environment["LOOM_RUST_LIBRARY"] ?? URL(fileURLWithPath: loom, relativeTo: URL(fileURLWithPath: Context.packageDirectory + "/")).path + "/rust/target/release"
#if os(macOS)
let rustLink: [LinkerSetting] = []
#else
let rustLink: [LinkerSetting] = [.unsafeFlags(["-L", rustLibrary]), .linkedLibrary("loom_bridge")] + ["ntdll", "userenv", "ws2_32", "dbghelp"].map { .linkedLibrary($0, .when(platforms: [.windows])) }
#endif

let package = Package(
    name: "LayoutReference",
    platforms: [.macOS(.v12)],
    dependencies: [.package(name: "Loom", path: loom)],
    targets: [
        .target(name: "CLoomStubs", dependencies: [.product(name: "CLoomHost", package: "Loom")]),
        .executableTarget(name: "MotionReference", dependencies: ["CLoomStubs", .product(name: "LoomRenderer", package: "Loom"), .product(name: "LoomCore", package: "Loom")], linkerSettings: rustLink),
        .executableTarget(name: "ScrollReference", dependencies: [.product(name: "LoomCore", package: "Loom")], linkerSettings: rustLink),
    ]
)

// swift-tools-version:5.9
import PackageDescription
import Foundation

let benchSettings: [SwiftSetting] = ProcessInfo.processInfo.environment["LOOM_BENCH"] == "1" ? [.define("LOOM_BENCH"), .define("LOOM_TEST_CLOCK")] : []
let rendererSettings: [SwiftSetting] = ProcessInfo.processInfo.environment["LOOM_HOST_CAPTURE"] == "0" ? [] : [.define("LOOM_CAPTURE")]
let androidSettings: [SwiftSetting] = demoOnAndroid ? [.define("LOOM_ANDROID_DEMO")] : []
let onAndroid = ProcessInfo.processInfo.environment["LOOM_ANDROID_HOST"] != nil
let demoOnAndroid = ProcessInfo.processInfo.environment["LOOM_ANDROID"] != nil
let hosts: TargetDependencyCondition? = .when(platforms: demoOnAndroid ? [.macOS, .linux, .windows] : [.macOS, .linux, .windows, .android])
#if os(macOS)
let portableOnly = ProcessInfo.processInfo.environment["LOOM_PORTABLE"] == "1"
#else
let portableOnly = true
#endif
let omitSwiftEngine = !portableOnly && !onAndroid && !demoOnAndroid && Context.environment["LOOM_NO_SWIFT_ENGINE"] == "1"
let swiftDrawingFiles = [
    "Renderer.swift", "Surface.swift", "Effects.swift",
    "PictureRendering.swift", "Vector.swift", "Mac/TextFills.swift", "Mac/TextPieces.swift", "Mac/TextBoxDrawing.swift", "Mac/TextQuotes.swift",
    "ChartLayer.swift", "ChartPreviewLayer.swift", "Mac/ChartLegendLayer.swift", "ChartPlotGeometry.swift", "ChartTextCache.swift", "PieChart.swift", "SampledKeyframes.swift",
] + [
    "ChartAxesState.swift", "ChartHoverTarget.swift", "ChartMotionClock.swift", "ChartPalette.swift", "ChartPlotPreviewPlan.swift", "ChartPlotRenderer.swift",
    "ChartPlotState.swift", "ChartPlotStep.swift", "ChartPreviewHandlePlan.swift", "ChartPreviewImages.swift", "ChartTextMemo.swift", "ChartTooltipPlan.swift",
    "PieChartLabelPlan.swift", "PieChartPresentationPolicy.swift", "PieChartSection.swift", "PieChartSectionPlan.swift",
    "SampledKeyframePlan.swift", "SampledParts.swift", "SampledTrack.swift", "SampledTracks.swift",
    "VectorGradientPlacement.swift", "VectorGradientSpread.swift", "VectorLayerPolicy.swift", "VectorShapeGeometry.swift",
].map { "Portable/" + $0 }
let swiftCompilerFiles = [
    "AsyncCodegen.swift", "Boxed.swift", "BraceErrors.swift", "Closures.swift", "Codegen.swift", "Codegen3D.swift",
    "CodegenNav.swift", "CodegenTerrain.swift", "ComponentLayout.swift", "ComponentSlots.swift", "ConstantLint.swift",
    "DeveloperSyntax.swift", "EffectOptions.swift", "ElementSource.swift", "Formatter.swift", "GameCodegen.swift",
    "GlassWaveCodegen.swift", "GrowingLists.swift", "IdleClocks.swift", "Inlining.swift", "LoopKeys.swift", "MenuPoint.swift",
    "ModuleConstants.swift", "Modules.swift", "NodeLint.swift", "Parser.swift", "PictureSizeLint.swift", "PreludeFamilies.swift",
    "RepeatedComponents.swift", "RepeatedScans.swift", "RowEffectLint.swift", "RowHeightLint.swift", "ScopeTable.swift",
    "Shaders.swift", "SourceRepair.swift", "StructuralEditing.swift", "Syntax.swift", "ThemeLint.swift", "TimelineEndLint.swift",
    "TimerActions.swift", "Types.swift", "UnreachableNodes.swift", "UnusedExpressions.swift", "ValueLint.swift",
    "ViewBranches.swift", "ShaderLanguage"
]
let programRust = Context.packageDirectory + "/../../rust/app"
let rustLibrary = Context.environment["LOOM_RUST_LIBRARY"] ?? (FileManager.default.fileExists(atPath: programRust + "/Cargo.toml") ? programRust + "/build" : Context.packageDirectory + "/rust/target/release")
let serverSettings: [SwiftSetting] = (try? String(contentsOfFile: programRust + "/Cargo.toml", encoding: .utf8))?.contains("\"language-server\"") ?? true ? [.define("LOOM_RUST_LANGUAGE_SERVER")] : []
let rustLink: [LinkerSetting] = [.unsafeFlags(["-L", rustLibrary]), .linkedLibrary("loom_bridge")] + ["ntdll", "userenv", "ws2_32", "dbghelp"].map { .linkedLibrary($0, .when(platforms: [.windows])) }
let programLink: [LinkerSetting] = portableOnly ? [] : rustLink + [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", rustLibrary], .when(configuration: .debug))]
let rendererDependencies: [Target.Dependency] = [.target(name: "CLoomBridge", condition: .when(platforms: [.linux, .windows])), .target(name: "LoomBridge", condition: .when(platforms: [.linux, .windows])), "CLoomHost", "LoomCore", "LoomCompiler", "LoomGeometry", .target(name: "LoomCoreAnimation", condition: hosts), .target(name: "LoomNavigation", condition: hosts), .target(name: "LoomUI", condition: hosts), .target(name: "Loom2D", condition: hosts), .target(name: "Loom3D", condition: hosts)]
let macDisplaySettings: [CSetting] = [.define("DEBUG", .when(configuration: .debug))] + (omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : [])
let package = Package(
    name: "Loom",
    platforms: [.macOS(.v10_13), .iOS(.v15)],
    products: [
        .library(name: "LoomBenchScenes", targets: ["LoomBenchScenes"]),
        .library(name: "LoomBenchSupport", targets: ["LoomBenchSupport"]),
        .library(name: "LoomCore", targets: ["LoomCore"]),
        .library(name: "LoomCoreShared", targets: ["LoomCore"]),
        .library(name: "LoomCompiler", targets: ["LoomCompiler"]),
        .library(name: "LoomGlassHosting", targets: ["LoomGlassHosting"]),
        .library(name: "CLoomHost", targets: ["CLoomHost"]),
        .library(name: "LoomRenderer", targets: ["LoomRenderer"]),
        .library(name: "LoomUI", targets: ["LoomUI"]),
        .library(name: "LoomUIShared", targets: ["LoomUI"]),
        .library(name: "LoomNavigation", targets: ["LoomNavigation"]),
        .library(name: "LoomLayoutPlans", targets: ["LoomLayoutPlans"]),
        .library(name: "LoomCoreAnimation", targets: ["LoomCoreAnimation"]),
        .library(name: "LoomCoreAnimationCA", targets: ["LoomCoreAnimationCA"]),
        .library(name: "LoomGeometry", type: .static, targets: ["LoomGeometry"]),
    ] + [
        "LoomTools", "LoomGalleryDemos", "LoomCommandLine", "Loom2D", "LoomModelPayload", "LoomWireBytes",
        "LoomSpelling", "LoomAssetWire", "LoomAssetClient", "LoomAssetCore", "LoomAssetServer", "LoomCMSVerifierServer",
        "Loom3D", "LoomGLTF", "Loom3DPhysics", "LoomGame", "LoomAudioPayload", "LoomAudio"
    ].map { Product.library(name: $0, targets: [$0]) } + [
        .executable(name: "loomc", targets: ["loomc"]),
    ]
)
package.targets = [
        .target(name: "LoomBenchSupport", swiftSettings: benchSettings),
        .target(name: "LoomPortableSIMD"),
        .target(name: "LoomSIMD", dependencies: ["LoomPortableSIMD"]),
        .target(name: "LoomGeometry", dependencies: ["CLoomBridge", "LoomBridge"], swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : []),
        .target(name: "LoomCoreAnimation", dependencies: ["LoomGeometry", "CLoomBridge", "LoomBridge"]),
        .target(name: "LoomCoreAnimationCA", dependencies: ["LoomCoreAnimation", "LoomCore", "LoomGeometry"], swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : []),
        .target(name: "LoomAtomic"),
        .target(name: "LoomGame", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD"]),
        .target(name: "LoomTiledImport", dependencies: ["CLoomBridge", "LoomBridge", "LoomGame", "LoomWireBytes"]),
        .target(name: "LoomAsepriteImport", dependencies: ["CLoomBridge", "LoomBridge", "LoomGame"]),
        .testTarget(name: "LoomAsepriteImportTests", dependencies: ["LoomAsepriteImport", "LoomGame", "LoomCore", "LoomCompiler"]),
        .target(name: "LoomCore", dependencies: ["CLoomBridge", "LoomBridge", "LoomCoreAnimation", "LoomGeometry", "LoomSIMD", "LoomGame", "LoomWireBytes"],
                exclude: omitSwiftEngine ? ["Layout", "LayoutSession", "LazyGrid", "PinnedHeader",
                                            "Expr", "VMStack", "FastTree", "Kernel", "KernelCompiler", "KernelCondition", "KernelLoop", "StandardLibrary",
                                            "CallCosts", "CallMemory", "CostlyCall", "LoomTextCache"].map { $0 + ".swift" } : ["RustExpressions.swift"],
                swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : []),
        .target(name: "LoomCompiler", dependencies: ["LoomGeometry", "LoomCore", "LoomGame", "LoomTiledImport", "LoomAsepriteImport", "LoomBridge"],
                exclude: omitSwiftEngine ? swiftCompilerFiles : ["Rust"], resources: [.copy("Docs")],
                swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : onAndroid ? [.define("LOOM_WITHOUT_METAL")] : []),
        .executableTarget(name: "loom-plans", dependencies: omitSwiftEngine ? ["CLoomBridge", "LoomBridge"] : ["LoomCompiler", "LoomCore"],
                          swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : nil),
        .plugin(name: "LoomPlans", capability: .buildTool(), dependencies: ["loom-plans"]),
        .target(name: "LoomLayoutPlans", dependencies: ["LoomCore"], exclude: ["Plans"], plugins: [.plugin(name: "LoomPlans")]),
        .target(name: "LoomGlassHosting", dependencies: ["LoomGeometry"]),
        .target(name: "CLoomMacDisplay", cSettings: macDisplaySettings, linkerSettings: [.linkedFramework("AppKit"), .linkedFramework("QuartzCore"), .linkedFramework("CoreImage"), .unsafeFlags(["_loom_ca_open", "_loom_ca_open_direct", "_loom_ca_route", "_loom_ca_inside", "_loom_ca_last", "_loom_ca_letters", "_loom_ca_hold", "_loom_ca_viewport", "_loom_ca_present", "_loom_ca_slide", "_loom_ca_bitmap_info", "_loom_ca_path_fit", "_loom_picture_read", "_loom_bridge_free", "_loom_bridge_read", "_loom_page_open_hosted", "_loom_page_answer", "_loom_page_element", "_loom_page_element_into", "_loom_page_motion", "_loom_page_advance", "_loom_ca_scene_asset", "_loom_page_audio", "_loom_page_scene_call", "_loom_page_scene_clock", "_loom_page_scene_fixed", "_loom_page_scene_pointer"].flatMap { ["-Xlinker", "-U", "-Xlinker", $0] })]),
        .target(name: "LoomUI", dependencies: [.target(name: "CLoomMacDisplay", condition: .when(platforms: [.macOS])), "LoomCoreAnimation", "LoomCoreAnimationCA", "LoomGlassHosting", "LoomSIMD", "LoomCore", "LoomAtomic", "LoomNavigation", "LoomGeometry", "LoomLayoutPlans", "LoomWireBytes", "CLoomBridge", "LoomBridge"],
                exclude: ["Renderer"] + (omitSwiftEngine ? swiftDrawingFiles : ["Mac/TextBoxDrawing+Rust.swift"]), resources: [.process("Shaders")],
                swiftSettings: benchSettings + (omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : [])),
        .target(name: "CLoomHost", path: "Devkit/desktop/Sources/CLoomHost", cSettings: demoOnAndroid ? [.define("LOOM_ANDROID_DEMO")] : []),
        .target(name: "LoomRenderer", dependencies: rendererDependencies, path: "Sources/LoomUI/Renderer", swiftSettings: rendererSettings),
        .target(name: "LoomNavigation", dependencies: ["CLoomBridge", "LoomCoreAnimation", "LoomCoreAnimationCA", "LoomCore", "LoomGeometry", "LoomLayoutPlans"]),
        .target(name: "LoomDeformables", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD"]),
        .target(name: "Loom2D", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD", "LoomCore", "LoomUI", "LoomDeformables", "LoomGame"]),
        .target(name: "LoomWireBytes", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "LoomSpelling", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "CLoomBridge", path: "rust/bridge/include", sources: ["headers.c"], publicHeadersPath: "."),
        .plugin(name: "LoomRustLibrary", capability: .buildTool()),
        .target(name: "LoomBridge", dependencies: ["CLoomBridge"], linkerSettings: programLink, plugins: portableOnly ? [] : ["LoomRustLibrary"]),
        .target(name: "LoomAssetWire", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes"]),
        .target(name: "LoomAssetClient", dependencies: ["LoomAssetWire", "LoomCore"]),
        .target(name: "LoomServiceSandbox", linkerSettings: [.linkedFramework("Security")]),
        .target(name: "LoomAssetCore", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge", "LoomWireBytes"], linkerSettings: [.linkedLibrary("z", .when(platforms: [.macOS]))]),
        .target(name: "LoomAssetServer", dependencies: ["LoomAssetCore", "LoomAssetWire", "LoomServiceSandbox"]),
        .target(name: "LoomCMSVerifierServer", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge", "LoomServiceSandbox"]),
        .target(name: "LoomModelPayload", dependencies: ["LoomSIMD", "LoomWireBytes"]),
        .target(name: "Loom3D", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes", "LoomSIMD", "LoomGeometry", "LoomCore", "LoomUI", "Loom3DPhysics", "LoomModelPayload", "LoomDeformables", "LoomGame"]),
        .target(name: "LoomGLTF", dependencies: ["CLoomBridge", "LoomBridge", "LoomModelPayload"]),
        .target(name: "LoomAudioPayload", dependencies: ["LoomWireBytes"]),
        .target(name: "LoomAudio", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD", "LoomCore", "LoomUI", "LoomAudioPayload"], linkerSettings: [.linkedFramework("AVFoundation")]),
        .target(name: "Loom3DPhysics", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD"]),
        .target(name: "LoomTools", dependencies: ["LoomCore", "LoomCompiler", "LoomUI", "LoomBenchSupport", "LoomAssetClient", "LoomAssetWire"], swiftSettings: benchSettings),
        .target(name: "LoomGalleryDemos", dependencies: ["LoomCore", "LoomCompiler", "LoomUI", "LoomTools"],
                resources: [.copy("Resources/message-finder.loom"), .copy("Resources/message-finder-mask.png")]),
        .target(name: "LoomFuzz", dependencies: ["LoomWireBytes", "LoomSIMD", "LoomGeometry", "LoomCore", "LoomCompiler", "LoomUI", "LoomModelPayload", "LoomAudioPayload", "Loom3D", "LoomGLTF", "LoomSpelling", "LoomGame", "LoomAsepriteImport"]),
        .target(name: "LoomLanguageServer", dependencies: ["CLoomBridge", "LoomBridge", "LoomCore", "LoomCompiler", "LoomTools", "LoomUI"], swiftSettings: serverSettings),
        .target(name: "LoomCommandLine", dependencies: ["LoomCompiler", "LoomCore", "LoomUI", "LoomTools", "LoomFuzz", "LoomLanguageServer"]),
        .executableTarget(name: "loomc", dependencies: ["LoomCommandLine"]),
        .executableTarget(name: "loombench", dependencies: ["LoomCompiler", "LoomCore", "LoomUI", "LoomBenchSupport"]),
        .target(name: "LoomBenchScenes", dependencies: ["LoomCompiler", "LoomCore"], path: "Benchmarks/LoomLayoutBench/Scenes", resources: [.copy("Scenarios")]),
        .target(name: "LoomLayoutBenchCore", dependencies: ["LoomBenchScenes", "LoomBenchSupport", "LoomCompiler", "LoomCore", "LoomUI"], path: "Benchmarks/LoomLayoutBench/Sources"),
        .executableTarget(name: "LoomLayoutBench", dependencies: ["LoomLayoutBenchCore"], path: "Benchmarks/LoomLayoutBench/Runner"),
        .executableTarget(name: "loom2dbench", dependencies: ["LoomBenchSupport", "Loom2D", "LoomCompiler", "LoomCore", "LoomUI"]),
        .executableTarget(name: "loom3dphysbench", dependencies: ["LoomBenchSupport", "Loom3DPhysics"]),
        .testTarget(name: "LoomLayoutBenchTests", dependencies: ["LoomBenchScenes", "LoomLayoutBench", "LoomLayoutBenchCore"], path: "Benchmarks/LoomLayoutBench/Tests"),
        .testTarget(name: "Loom2DPortableTests", dependencies: ["Loom2D", "LoomDeformables", "LoomGame", "LoomSIMD", "LoomCore", "LoomCompiler", "LoomUI"]),
        .testTarget(name: "Loom2DTests", dependencies: ["LoomDeformables", "LoomGame", "Loom2D", "LoomCore", "LoomCompiler", "LoomUI", "LoomTools", "LoomGalleryDemos"]),
        .testTarget(name: "Loom3DTests", dependencies: ["LoomTools", "LoomGalleryDemos", "LoomGLTF", "LoomGame", "LoomDeformables", "Loom3D", "Loom3DPhysics", "Loom2D", "LoomCore", "LoomCompiler", "LoomUI", "LoomModelPayload"]),
        .testTarget(name: "Loom3DPortableTests", dependencies: ["Loom3D", "Loom3DPhysics", "LoomGame", "LoomSIMD", "LoomCore", "LoomUI", "LoomCompiler", "LoomModelPayload"]),
        .testTarget(name: "LoomBridgeTests", dependencies: ["CLoomBridge", "LoomBridge", "LoomGame", "LoomSpelling"]),
        .testTarget(name: "LoomSpellingTests", dependencies: ["LoomSpelling"]),
        .testTarget(name: "LoomGLTFTests", dependencies: ["LoomGLTF", "LoomModelPayload", "Loom3D", "LoomSIMD", "LoomUI", "LoomWireBytes"]),
        .executableTarget(name: "loomaudiobench", dependencies: ["LoomAudio", "LoomAudioPayload", "LoomUI"]),
        .testTarget(name: "LoomAudioPayloadTests", dependencies: ["LoomAudioPayload"]),
        .testTarget(name: "LoomAudioMixerTests", dependencies: ["LoomAudio", "LoomAudioPayload", "LoomCore", "LoomCompiler"]),
        .testTarget(name: "LoomAudioTests", dependencies: ["LoomAudio", "LoomAudioPayload", "LoomCore", "LoomCompiler", "LoomUI"]),
        .testTarget(name: "Loom3DPhysicsTests", dependencies: ["Loom3DPhysics", "LoomSIMD"]),
        .testTarget(name: "LoomAssetTests", dependencies: ["LoomAssetCore", "LoomAssetServer", "LoomAssetClient", "LoomAssetWire", "LoomCMSVerifierServer", "LoomWireBytes"]),
        .testTarget(name: "LoomGameTests", dependencies: ["LoomGame", "LoomSIMD", "LoomBenchSupport", "LoomTiledImport", "LoomWireBytes"]),
        .testTarget(name: "LoomTests", dependencies: ["LoomCoreAnimation", "LoomCore", "LoomCompiler", "LoomGeometry", "LoomTools", "LoomModelPayload", "LoomAudio", "LoomAudioPayload", "LoomPortableSIMD", "LoomSIMD"]),
        .testTarget(name: "LoomNavigationTests", dependencies: ["LoomNavigation", "LoomGeometry"]),
        .testTarget(name: "LoomFuzzTests", dependencies: ["LoomFuzz", "LoomCompiler", "LoomCore"]),
        .testTarget(name: "LoomLanguageServerTests", dependencies: ["LoomLanguageServer", "LoomTools", "LoomCore", "LoomCompiler"]),
        .testTarget(name: "LoomToolsPortableTests", dependencies: ["LoomTools", "LoomCore", "LoomCompiler", "LoomUI", "LoomNavigation"]),
        .testTarget(name: "LoomUIPortableTests", dependencies: ["LoomUI", "LoomCore", "LoomCompiler", "LoomNavigation", "LoomSpelling", "LoomTools"]),
        .testTarget(name: "LoomUITests", dependencies: ["LoomCoreAnimation", "LoomCoreAnimationCA", "LoomCore", "LoomCompiler", "LoomUI", "LoomNavigation", "LoomTools", "LoomFuzz"],
                    swiftSettings: omitSwiftEngine ? [.define("LOOM_NO_SWIFT_ENGINE")] : []),
]


if omitSwiftEngine {
    package.products.removeAll { $0.name == "LoomRenderer" }
    package.targets.removeAll { $0.name == "LoomRenderer" }
}

if portableOnly {
    #if os(Linux) || os(Windows)
    let platformTargets: Set<String> = ["LoomAssetWire", "LoomAssetCore", "LoomAssetClient", "Loom3DPhysics", "Loom3DPhysicsTests", "LoomDeformables", "Loom2DPortableTests"]
    #else
    let platformTargets = Set(["LoomAssetWire", "LoomAssetCore", "LoomAssetClient", "Loom3DPhysics"]).union(onAndroid ? [] : ["LoomBenchSupport"])
    #endif
    let toolCounters: [Target.Dependency] = platformTargets.contains("LoomBenchSupport") ? ["LoomBenchSupport"] : []
    let portableTargets = platformTargets.union(["LoomDeformables", "LoomPortableSIMD", "LoomSIMD", "LoomGeometry", "LoomCoreAnimation", "LoomGame", "LoomGameTests", "LoomWireBytes", "LoomSpelling", "LoomSpellingTests", "CLoomBridge", "LoomRustLibrary", "LoomBridge", "LoomBridgeTests", "LoomAudioPayload", "LoomAudioPayloadTests", "LoomModelPayload", "LoomGLTF", "LoomGLTFTests", "LoomTiledImport", "LoomAsepriteImport", "LoomAsepriteImportTests", "LoomCore", "LoomCompiler", "LoomBenchScenes", "loom-plans", "LoomPlans", "LoomLayoutPlans"])
package.targets = package.targets.filter { portableTargets.contains($0.name) || $0.name == "LoomUIPortableTests" || $0.name == "LoomToolsPortableTests" || $0.name == "LoomLanguageServer" || $0.name == "LoomLanguageServerTests" || $0.name == "LoomNavigationTests" || $0.name == "Loom3DPortableTests" }
    package.targets.first { $0.name == "LoomNavigationTests" }?.swiftSettings = [.define("LOOM_PORTABLE")]
    package.targets.first { $0.name == "LoomUIPortableTests" }?.swiftSettings = [.define("LOOM_PORTABLE")]
    package.targets.first { $0.name == "LoomToolsPortableTests" }?.swiftSettings = [.define("LOOM_PORTABLE")]
    package.targets.first { $0.name == "LoomGameTests" }?.dependencies = ["LoomGame", "LoomSIMD", "LoomTiledImport", "LoomWireBytes"] + (platformTargets.contains("LoomBenchSupport") ? ["LoomBenchSupport"] : [])
    package.targets.append(.target(name: "LoomUI", dependencies: ["CLoomBridge", "LoomBridge", "LoomCore", "LoomCoreAnimation", "LoomGeometry", "LoomLayoutPlans", "LoomNavigation", "LoomSpelling", "LoomWireBytes"], path: "Sources/LoomUI/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.target(name: "LoomTools", dependencies: ["LoomCore", "LoomCompiler", "LoomUI"] + toolCounters, path: "Sources/LoomTools/Portable", swiftSettings: rendererSettings + [.define("LOOM_PORTABLE")]))
    package.targets.append(.target(name: "LoomAudio", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD", "LoomCore", "LoomUI", "LoomAudioPayload"], path: "Sources/LoomAudio/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.testTarget(name: "LoomAudioMixerTests", dependencies: ["LoomAudio", "LoomAudioPayload", "LoomCore", "LoomCompiler"]))
    package.targets.append(.testTarget(name: "LoomTests", dependencies: ["LoomCoreAnimation", "LoomCore", "LoomCompiler", "LoomGeometry", "LoomGame", "LoomModelPayload", "LoomAudio", "LoomAudioPayload", "LoomPortableSIMD", "LoomSIMD"],
                                       exclude: ["CommandCheckLocalizationTests.swift", "CommandCheckModuleTests.swift", "CommandComponentScaffoldTests.swift", "CommandFindTests.swift", "CommandModuleFolderTests.swift", "CommandShotAllTests.swift", "EmbeddedDocPagesTests.swift", "FixtureLibraryIsolationTests.swift", "LoomAsyncMockSequenceTests.swift", "MockupImageAdmissionTests.swift", "ScenarioExpectationTests.swift", "TextMeasureDocumentTests.swift"]))
    package.products = package.products.filter { portableTargets.contains($0.name) || ["LoomAudio", "LoomCoreShared", "LoomTools", "LoomUI", "LoomUIShared", "Loom3D"].contains($0.name) }
    package.targets.append(.target(name: "Loom3D", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes", "LoomSIMD", "LoomGeometry", "LoomCore", "LoomUI", "LoomModelPayload", "Loom3DPhysics", "LoomDeformables", "LoomGame"], path: "Sources/Loom3D/Portable"))
    package.targets.append(.target(name: "LoomFuzz", dependencies: ["LoomWireBytes", "LoomSIMD", "LoomGeometry", "LoomCore", "LoomCompiler", "LoomUI", "LoomModelPayload", "LoomAudioPayload", "Loom3D", "LoomGLTF", "LoomSpelling", "LoomGame", "LoomAsepriteImport"], swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.testTarget(name: "LoomFuzzTests", dependencies: ["LoomFuzz", "LoomCompiler", "LoomCore"]))
    package.targets.append(.target(name: "LoomNavigation", dependencies: ["CLoomBridge", "LoomCoreAnimation", "LoomCore", "LoomGeometry", "LoomLayoutPlans"], path: "Sources/LoomNavigation/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.products.append(.library(name: "LoomNavigation", targets: ["LoomNavigation"]))
    package.targets.append(.target(name: "Loom2D", dependencies: ["CLoomBridge", "LoomBridge", "LoomSIMD", "LoomDeformables", "LoomGame", "LoomCore", "LoomUI"], path: "Sources/Loom2D/Portable"))
    package.products.append(.library(name: "Loom2D", targets: ["Loom2D"]))
    package.targets.append(.target(name: "CLoomHost", path: "Devkit/desktop/Sources/CLoomHost", cSettings: demoOnAndroid ? [.define("LOOM_ANDROID_DEMO")] : []))
    package.targets.append(.target(name: "LoomRenderer", dependencies: rendererDependencies + [.target(name: "LoomAudio", condition: hosts), .target(name: "LoomSpelling", condition: hosts)], path: "Sources/LoomUI/Renderer", swiftSettings: rendererSettings + androidSettings + [.define("LOOM_PORTABLE", .when(platforms: demoOnAndroid ? [.macOS, .linux, .windows] : [.macOS, .linux, .windows, .android]))]))
    package.products += [.library(name: "CLoomHost", targets: ["CLoomHost"]), .library(name: "LoomRenderer", targets: ["LoomRenderer"])]
    package.targets.append(.target(name: "LoomToolsGallery", dependencies: ["LoomAssetClient", "LoomAssetWire", "LoomCore", "LoomTools", "LoomUI"], path: "Sources/LoomTools/Gallery", sources: ["LoomDemoCatalog.swift"], swiftSettings: [.define("LOOM_PORTABLE")]))
    package.products.append(.library(name: "LoomToolsGallery", targets: ["LoomToolsGallery"]))
    package.targets.append(.testTarget(name: "LoomDemoCatalogTests", dependencies: ["LoomToolsGallery", "LoomUI"], path: "Tests/LoomUITests", sources: ["LoomDemoCatalogTests.swift"], swiftSettings: [.define("LOOM_PORTABLE")]))
    #if os(Linux) || os(Windows)
    package.targets.append(.executableTarget(name: "loomc", dependencies: ["LoomTools", "LoomFuzz", "LoomLanguageServer"], linkerSettings: [.unsafeFlags(["-Xlinker", "/STACK:16777216"], .when(platforms: [.windows]))]))
    package.products.append(.executable(name: "loomc", targets: ["loomc"]))
    package.targets.append(.target(name: "LoomCMSVerifierServer", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge"], exclude: ["CMSVerifier.swift"]))
    package.products.append(.library(name: "LoomCMSVerifierServer", targets: ["LoomCMSVerifierServer"]))
    package.targets.append(.testTarget(name: "LoomAssetTests", dependencies: ["LoomAssetCore", "LoomAssetClient", "LoomAssetWire", "LoomCMSVerifierServer", "LoomWireBytes"],
                                       exclude: ["AssetServiceTests.swift", "CMSSignerRecordTests.swift", "CMSDecoderComparisonTests.swift"]))
    #endif
}
if Context.environment["LOOM_OPTIMIZED_DEBUG"] == "1" {
    for target in package.targets where target.type == .regular && target.name != "CLoomHost" {
        target.swiftSettings = (target.swiftSettings ?? []) + [.unsafeFlags(["-O", "-whole-module-optimization", "-num-threads", "8"], .when(configuration: .debug))]
    }
}
if portableOnly && Context.environment["LOOM_RUNTIME_PROOF"] == "1" {
    package.targets.append(.target(name: "LoomGalleryDemos", dependencies: ["LoomCore", "LoomGLTF", "LoomTools", "LoomUI"], resources: [.copy("Resources/message-finder.loom"), .copy("Resources/message-finder-mask.png")]))
    let pixelProof = Context.environment["LOOM_PIXEL_PROOF"] == "1"
    let recorderTargets: [Target.Dependency] = ["LoomTools", "LoomUI", "LoomCore", "LoomNavigation", "LoomCompiler", "LoomGeometry", "Loom3D", "LoomBenchScenes", "LoomFuzz", "LoomGalleryDemos"]
    package.targets.append(.executableTarget(name: "loom-runtime-record", dependencies: recorderTargets + (pixelProof ? ["LoomRenderer", "CLoomHost"] : []), path: "rust/runtime-proof/swift", swiftSettings: pixelProof ? [.define("LOOM_PIXEL_PROOF")] : []))
    package.products.append(.executable(name: "loom-runtime-record", targets: ["loom-runtime-record"]))
}
if portableOnly {
    for target in package.targets where target.type == .test || target.type == .executable {
        target.linkerSettings = (target.linkerSettings ?? []) + rustLink
        if !onAndroid && !demoOnAndroid { target.plugins = (target.plugins ?? []) + ["LoomRustLibrary"] }
    }
}

// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "GucciBot",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(url: "https://github.com/gradium-ai/xn-ptts.git", exact: "0.9.0"),
        // Speech to text only: leave out its own voices and speaker detection.
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.7", traits: []),
    ],
    targets: [
        // Talking to T3 Code and preparing text for speech. No audio, so it is quick to test.
        .target(name: "GucciBotCore"),
        .executableTarget(
            name: "GucciBot",
            dependencies: [
                "GucciBotCore",
                .product(name: "ptts", package: "xn-ptts"),
                .product(name: "FluidAudio", package: "FluidAudio"),
            ]
        ),
        .testTarget(name: "GucciBotCoreTests", dependencies: ["GucciBotCore"]),
        .testTarget(name: "GucciBotTests", dependencies: ["GucciBot", "GucciBotCore"]),
    ],
    swiftLanguageModes: [.v5]
)

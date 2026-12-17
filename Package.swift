// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "T3Bot",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(url: "https://github.com/gradium-ai/xn-ptts.git", exact: "0.9.0"),
        // Speech to text only: leave out its own voices and speaker detection.
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.7", traits: []),
    ],
    targets: [
        // Talking to T3 Code and preparing text for speech. No audio, so it is quick to test.
        .target(name: "T3BotCore"),
        .executableTarget(
            name: "T3Bot",
            dependencies: [
                "T3BotCore",
                .product(name: "ptts", package: "xn-ptts"),
                .product(name: "FluidAudio", package: "FluidAudio"),
            ]
        ),
        .testTarget(name: "T3BotCoreTests", dependencies: ["T3BotCore"]),
        .testTarget(name: "T3BotTests", dependencies: ["T3Bot", "T3BotCore"]),
    ],
    swiftLanguageModes: [.v5]
)

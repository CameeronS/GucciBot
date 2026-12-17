// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Ears",
    platforms: [.macOS(.v15)],
    products: [.library(name: "Ears", type: .static, targets: ["Ears"])],
    dependencies: [
        // The Swift app's version. Speech to text only: leave out its own voices and speaker detection.
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.7", traits: []),
    ],
    targets: [.target(name: "Ears", dependencies: [.product(name: "FluidAudio", package: "FluidAudio")])],
    swiftLanguageModes: [.v5]
)

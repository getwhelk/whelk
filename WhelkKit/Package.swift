// swift-tools-version: 6.1
import PackageDescription

let package = Package(
  name: "WhelkKit",
  defaultLocalization: "en",
  platforms: [
    .iOS("26.0"),
    .macOS("15.0"),
  ],
  products: [
    .library(name: "WhelkKit", targets: ["WhelkKit"])
  ],
  targets: [
    .binaryTarget(name: "whelk_recordFFI", path: "CoreFFI/whelk_recordFFI.xcframework"),
    .target(name: "WhelkCore", dependencies: ["whelk_recordFFI"]),
    .target(
      name: "WhelkKit",
      dependencies: ["WhelkCore"],
      resources: [.process("Resources")]
    ),
    .testTarget(
      name: "WhelkKitTests",
      dependencies: ["WhelkKit"],
      resources: [.copy("Fixtures")]
    ),
  ]
)

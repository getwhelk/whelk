// swift-tools-version: 6.1
import PackageDescription

let package = Package(
  name: "WhelkSSH",
  defaultLocalization: "en",
  platforms: [
    .iOS("26.0"),
    .macOS("15.0"),
  ],
  products: [
    .library(name: "WhelkSSH", targets: ["WhelkSSH"])
  ],
  dependencies: [
    .package(path: "../WhelkKit"),
    .package(url: "https://github.com/apple/swift-nio-ssh.git", exact: "0.14.1"),
    .package(url: "https://github.com/apple/swift-nio.git", exact: "2.101.3"),
    .package(url: "https://github.com/apple/swift-crypto.git", exact: "4.5.1"),
  ],
  targets: [
    .target(
      name: "CBCryptPBKDF",
      cSettings: [
        .headerSearchPath("private"),
        .define("HAVE_BLF_H"),
      ]
    ),
    .target(
      name: "WhelkSSH",
      dependencies: [
        "CBCryptPBKDF",
        .product(name: "WhelkKit", package: "WhelkKit"),
        .product(name: "NIOSSH", package: "swift-nio-ssh"),
        .product(name: "NIOCore", package: "swift-nio"),
        .product(name: "NIOPosix", package: "swift-nio"),
        .product(name: "NIOConcurrencyHelpers", package: "swift-nio"),
        .product(name: "Crypto", package: "swift-crypto"),
        .product(name: "CryptoExtras", package: "swift-crypto"),
      ],
      resources: [.process("Resources")]
    ),
    .testTarget(name: "WhelkSSHTests", dependencies: ["WhelkSSH"]),
  ]
)

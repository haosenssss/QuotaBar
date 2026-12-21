// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "QuotaBar",
    platforms: [
        .macOS(.v14),
    ],
    products: [
        .library(name: "QuotaKit", targets: ["QuotaKit"]),
        .executable(name: "QuotaBar", targets: ["QuotaBar"]),
    ],
    targets: [
        .target(
            name: "QuotaKit",
            path: "Sources/QuotaKit"
        ),
        .executableTarget(
            name: "QuotaBar",
            dependencies: ["QuotaKit"],
            path: "Sources/QuotaBar"
        ),
        .testTarget(
            name: "QuotaKitTests",
            dependencies: ["QuotaKit"],
            path: "Tests/QuotaKitTests"
        ),
    ]
)

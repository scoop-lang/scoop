// swift-tools-version: 6.3
import PackageDescription

let package = Package(
    name: "MobileKit",
    platforms: [.iOS(.v17)],
    products: [.library(name: "MobileKit", type: .dynamic, targets: ["MobileKit"])],
    targets: [.target(name: "MobileKit")]
)

// swift-tools-version: 6.2
import PackageDescription

#if arch(arm64)
let rustTarget = "aarch64-apple-darwin"
#else
let rustTarget = "x86_64-apple-darwin"
#endif

let package = Package(
    name: "Timbre",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "Timbre", targets: ["Timbre"])],
    targets: [
        // A Rust library, which Cargo must build first: scripts/swiftpm.sh does so.
        .systemLibrary(name: "CEngine"),
        .executableTarget(
            name: "Timbre",
            dependencies: ["CEngine"],
            linkerSettings: [.unsafeFlags(["-L\(Context.packageDirectory)/.build/cargo/\(rustTarget)/release"])]
        ),
        .testTarget(name: "TimbreTests", dependencies: ["Timbre"]),
    ],
    swiftLanguageModes: [.v6]
)

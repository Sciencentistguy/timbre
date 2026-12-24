import Foundation

/// Records what the engine does for ten seconds with a 12 dB boost at 1 kHz, for finding faults without listening.
@MainActor
enum Diagnostics {
    static func run(_ store: EqualiserStore, writingTo file: URL) async {
        store.isEnabled = true
        while [.off, .awaitingPermission].contains(store.status.state) { try? await Task.sleep(for: .milliseconds(100)) }
        store.equaliser.preventsClipping = false
        store.equaliser.left = [Band(frequency: 1_000, gain: 12)]
        var lines: [String] = []
        for step in 0..<20 {
            try? await Task.sleep(for: .milliseconds(500))
            let levels = store.takeLevels()
            let decibels = (levels.input + levels.output).map { String(format: "%6.1f", 20 * log10(max($0, 1e-6))) }
            let status = store.status
            lines.append("""
                \(Double(step + 1) / 2)s \(status.state.rawValue) \(status.deviceName ?? "-") \(status.sampleRate) Hz \
                in/out dB: \(decibels.joined(separator: " ")) \(status.error ?? "")
                """)
            try? lines.joined(separator: "\n").write(to: file, atomically: true, encoding: .utf8)
        }
    }
}

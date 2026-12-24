import Foundation

enum FilterKind: String, Codable, CaseIterable, Identifiable {
    case off = "Off"
    case bell = "Bell"
    case lowShelf = "Lo-shelf"
    case highShelf = "Hi-shelf"
    case lowPass = "Lo-pass"
    case highPass = "Hi-pass"
    case bandpass = "Bandpass"
    case notch = "Notch"
    case resonance = "Resonance"
    case allpass = "Allpass"

    var id: Self { self }
    var hasGain: Bool { [.bell, .lowShelf, .highShelf, .resonance].contains(self) }
}

enum FilterMode: String, Codable, CaseIterable, Identifiable {
    case apo = "APO (DR)"
    case rlc = "RLC (BT)"

    var id: Self { self }
}

struct Band: Codable, Equatable {
    static let frequencies = 10.0...22_000.0
    static let gains = -36.0...36.0
    static let qualities = 0.0...100.0
    static let slopes = 1...4

    var kind = FilterKind.bell
    var mode = FilterMode.apo
    var slope = 1
    var frequency: Double
    var q = 1.41
    var gain = 0.0
    var mute = false
    var solo = false
}

/// Mirrors `Settings` in the engine.
struct Equaliser: Codable, Equatable {
    static let maximumBands = 32

    var bypass = false
    var inputGain = 0.0
    var outputGain = 0.0
    var balance = 0.0
    var preventsClipping = true
    var splitChannels = false
    var left = [31.5, 63, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000].map { Band(frequency: $0) }
    var right: [Band] = []

    /// What a preset file holds, leaving out the app's own options.
    var preset: Equaliser {
        var preset = self
        preset.bypass = false
        preset.preventsClipping = false
        if !splitChannels { preset.right = [] }
        return preset
    }

    mutating func apply(preset: Equaliser) {
        let (bypass, preventsClipping) = (bypass, preventsClipping)
        self = preset
        self.bypass = bypass
        self.preventsClipping = preventsClipping
    }
}

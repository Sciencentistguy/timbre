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

    /// A band in the same place that does nothing.
    var silent: Band { Band(mode: mode, slope: slope, frequency: frequency, q: q) }

    /// Whether the band leaves audio as it is.
    var isUnused: Bool { kind == .off || kind.hasGain && gain == 0 }
}

/// Mirrors `Settings` in the engine.
struct Equaliser: Codable, Equatable {
    static let maximumBands = 32

    var bypass = false
    /// Whether bypassed audio is as loud as it would be with the equaliser, instead of being left alone.
    var bypassMatchesLoudness = false
    var inputGain = 0.0
    var outputGain = 0.0
    var balance = 0.0
    var preventsClipping = true
    var splitChannels = false
    var left = [31.5, 63, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000].map { Band(frequency: $0) }
    /// Has as many bands as the left while the channels are split. Otherwise it is empty, or what to return to.
    var right: [Band] = []

    /// What a preset file holds, leaving out the app's own options.
    var preset: Equaliser {
        var preset = self
        preset.bypass = false
        preset.bypassMatchesLoudness = false
        preset.preventsClipping = false
        if !splitChannels { preset.right = [] }
        return preset
    }

    /// The positions of bands that do nothing on either side. One that is soloed silences the others, so it counts as used.
    var unusedBands: [Int] {
        left.indices.filter { index in
            let sides = splitChannels && right.indices.contains(index) ? [left[index], right[index]] : [left[index]]
            return sides.allSatisfy { $0.isUnused && !$0.solo }
        }
    }

    /// Always leaves a band to work with.
    mutating func removeUnusedBands() {
        var unused = IndexSet(unusedBands)
        if unused.count == left.count { unused.remove(0) }
        left = left.enumerated().filter { !unused.contains($0.offset) }.map(\.element)
        if splitChannels { right = right.enumerated().filter { !unused.contains($0.offset) }.map(\.element) }
    }

    mutating func matchSides() {
        if left.count < right.count { left += right[left.count...].map(\.silent) }
        if right.count < left.count { right += left[right.count...].map(\.silent) }
    }

    mutating func apply(preset: Equaliser) {
        let old = self
        self = preset
        copyBypass(from: old)
        preventsClipping = old.preventsClipping
    }

    mutating func copyBypass(from other: Equaliser) {
        bypass = other.bypass
        bypassMatchesLoudness = other.bypassMatchesLoudness
    }
}

extension Equaliser {
    /// Settings saved by older versions lack the newer properties.
    init(from decoder: any Decoder) throws {
        self.init()
        let values = try decoder.container(keyedBy: CodingKeys.self)
        func read<Value: Decodable>(_ key: CodingKeys, into property: WritableKeyPath<Equaliser, Value>) throws {
            if let value = try values.decodeIfPresent(Value.self, forKey: key) { self[keyPath: property] = value }
        }
        try read(.bypass, into: \.bypass)
        try read(.bypassMatchesLoudness, into: \.bypassMatchesLoudness)
        try read(.inputGain, into: \.inputGain)
        try read(.outputGain, into: \.outputGain)
        try read(.balance, into: \.balance)
        try read(.preventsClipping, into: \.preventsClipping)
        try read(.splitChannels, into: \.splitChannels)
        try read(.left, into: \.left)
        try read(.right, into: \.right)
    }
}

import CoreGraphics
import Foundation

/// Places frequencies on a logarithmic axis, and gains on a linear one.
struct ResponseScale {
    static let frequencies = 20.0...20_000.0
    static let curve = points(480)
    static let spectrum = points(160).map(Float.init)

    var size: CGSize
    /// The gain at the top edge, in decibels.
    var range: Double

    func x(_ frequency: Double) -> Double { Self.position(frequency) * size.width }
    func y(_ gain: Double) -> Double { size.height / 2 * (1 - gain / range) }
    func frequency(x: Double) -> Double { Self.frequency(position: x / size.width) }
    func gain(y: Double) -> Double { (1 - 2 * y / size.height) * range }

    static func range(for bands: [Band]) -> Double {
        let highest = bands.filter { $0.kind.hasGain }.map { abs($0.gain) }.max() ?? 0
        return [12, 24].first { highest <= $0 } ?? 36
    }

    private static func position(_ frequency: Double) -> Double {
        log(frequency / frequencies.lowerBound) / log(frequencies.upperBound / frequencies.lowerBound)
    }

    private static func frequency(position: Double) -> Double {
        frequencies.lowerBound * pow(frequencies.upperBound / frequencies.lowerBound, position)
    }

    private static func points(_ count: Int) -> [Double] {
        (0..<count).map { frequency(position: Double($0) / Double(count - 1)) }
    }
}

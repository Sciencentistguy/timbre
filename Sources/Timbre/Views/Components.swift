import SwiftUI

/// The Command Line Tools lack the plug-in for the `@State` macro, so use the property wrapper directly.
typealias ViewState = SwiftUI.State

extension Double {
    func clamped(to range: ClosedRange<Double>) -> Double { min(max(self, range.lowerBound), range.upperBound) }

    func rounded(toMultipleOf step: Double) -> Double { (self / step).rounded() * step }
}

enum Format {
    static let gain = FloatingPointFormatStyle<Double>.number.precision(.fractionLength(1)).sign(strategy: .always(includingZero: false))
    static let quality = FloatingPointFormatStyle<Double>.number.precision(.fractionLength(0...2))
    static let frequency = FloatingPointFormatStyle<Double>.number.precision(.significantDigits(1...5)).grouping(.never)

    static func axis(_ frequency: Double) -> String {
        frequency < 1_000 ? "\(Int(frequency))" : "\(Int(frequency / 1_000))k"
    }
}

/// A number that can be typed. Values outside the range are brought back into it.
struct NumberField: View {
    var label: String
    @Binding var value: Double
    var range: ClosedRange<Double>
    var format: FloatingPointFormatStyle<Double>

    var body: some View {
        let clamped = Binding { value } set: { if $0.isFinite { value = $0.clamped(to: range) } }
        TextField(label, value: clamped, format: format)
            .labelsHidden()
            .textFieldStyle(.plain)
            .multilineTextAlignment(.center)
            .monospacedDigit()
            .padding(.vertical, 2)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 4))
            .accessibilityLabel(label)
    }
}

/// A vertical slider for a band's gain, with zero in the middle.
struct GainSlider: View {
    @Binding var gain: Double
    var range: Double
    var isActive: Bool
    /// The range stays still during a drag, so that the knob stays under the pointer.
    @ViewState private var drag: (gain: Double, range: Double)?
    /// Unlike the gesture's `onEnded`, this also notices when a drag is cancelled.
    @GestureState private var isDragging = false

    private let knob = 14.0

    var body: some View {
        GeometryReader { geometry in
            let length = geometry.size.height - knob
            let range = drag?.range ?? range
            let offset = (1 - gain.clamped(to: -range...range) / range) / 2 * length
            let middle = length / 2
            ZStack(alignment: .top) {
                Capsule().fill(.quaternary).frame(width: 4)
                Capsule().fill(isActive ? AnyShapeStyle(.tint) : AnyShapeStyle(.tertiary))
                    .frame(width: 4, height: abs(offset - middle))
                    .offset(y: min(offset, middle) + knob / 2)
                Rectangle().fill(.tertiary).frame(width: 14, height: 1).offset(y: geometry.size.height / 2)
                Circle().fill(.white).shadow(color: .black.opacity(0.35), radius: 1, y: 0.5)
                    .overlay { Circle().strokeBorder(.black.opacity(0.12), lineWidth: 0.5) }
                    .frame(width: knob, height: knob)
                    .offset(y: offset)
            }
            .frame(maxWidth: .infinity)
            .contentShape(.rect)
            .gesture(
                DragGesture(minimumDistance: 1)
                    .updating($isDragging) { _, isDragging, _ in isDragging = true }
                    .onChanged { value in
                        let start = drag ?? (gain, range)
                        drag = start
                        let change = -value.translation.height / length * 2 * start.range
                        gain = (start.gain + change).rounded(toMultipleOf: 0.1).clamped(to: Band.gains)
                    }
            )
            .onTapGesture(count: 2) { gain = 0 }
        }
        .onChange(of: isDragging) { if !isDragging { drag = nil } }
        .accessibilityElement()
        .accessibilityLabel("Gain")
        .accessibilityValue("\(gain, format: Format.gain) decibels")
        .accessibilityAdjustableAction { direction in
            gain = (gain + (direction == .increment ? 0.5 : -0.5)).clamped(to: Band.gains)
        }
    }
}

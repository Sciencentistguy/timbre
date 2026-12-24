import SwiftUI

/// The combined response, over a live spectrum, with a handle for each band.
struct ResponseGraph: View {
    @Bindable var store: EqualiserStore
    /// The gain range stays still during a drag, so that the handle stays under the pointer.
    @ViewState private var drag: BandDrag?
    /// Unlike the gesture's `onEnded`, this also notices when a drag is cancelled.
    @GestureState private var isDragging = false
    @FocusState private var isFocused: Bool

    private struct BandDrag {
        var start: Band
        var range: Double
        var revision: Int
    }

    var body: some View {
        GeometryReader { geometry in
            let scale = ResponseScale(size: geometry.size, range: drag?.range ?? ResponseScale.range(for: store.bands))
            ZStack {
                Canvas { context, _ in drawGrid(context, scale) }
                SpectrumView(store: store).allowsHitTesting(false)
                Canvas { context, _ in drawCurves(context, scale) }
                    .opacity(store.equaliser.bypass ? 0.3 : 1)
                background(scale)
                ForEach(store.bands.indices, id: \.self) { index in handle(index, scale) }
            }
        }
        .focusable()
        .focusEffectDisabled()
        .focused($isFocused)
        .onChange(of: isDragging) { if !isDragging { drag = nil } }
        .onDeleteCommand { store.selection.map(store.removeBand) }
        .background(.background.secondary)
        .clipShape(.rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
        .accessibilityElement()
        .accessibilityLabel("Frequency response")
    }

    /// Lies beneath the handles, so that clicking one does not also count as clicking empty space.
    private func background(_ scale: ResponseScale) -> some View {
        Color.clear
            .contentShape(.rect)
            .gesture(
                SpatialTapGesture(count: 2).onEnded { tap in
                    let frequency = scale.frequency(x: tap.location.x).clamped(to: Band.frequencies).rounded()
                    let gain = scale.gain(y: tap.location.y).rounded(toMultipleOf: 0.1).clamped(to: Band.gains)
                    store.addBand(Band(frequency: frequency, gain: gain))
                    isFocused = true
                }
            )
            .simultaneousGesture(TapGesture().onEnded { store.selection = nil })
    }

    private func drawGrid(_ context: GraphicsContext, _ scale: ResponseScale) {
        for decade in [10.0, 100, 1_000, 10_000] {
            for multiple in 1...9 {
                let frequency = decade * Double(multiple)
                guard ResponseScale.frequencies.contains(frequency) else { continue }
                let x = scale.x(frequency)
                let line = Path { $0.move(to: CGPoint(x: x, y: 0)); $0.addLine(to: CGPoint(x: x, y: scale.size.height)) }
                context.stroke(line, with: .color(.primary.opacity(multiple == 1 ? 0.14 : 0.05)))
                if [1, 2, 5].contains(multiple), x > 12, x < scale.size.width - 12 {
                    let label = Text(Format.axis(frequency)).font(.caption2).foregroundStyle(.secondary)
                    context.draw(label, at: CGPoint(x: x, y: scale.size.height - 9))
                }
            }
        }
        for step in -3...3 {
            let gain = Double(step) * scale.range / 4
            let y = scale.y(gain)
            let line = Path { $0.move(to: CGPoint(x: 0, y: y)); $0.addLine(to: CGPoint(x: scale.size.width, y: y)) }
            context.stroke(line, with: .color(.primary.opacity(step == 0 ? 0.25 : 0.07)))
            let label = Text("\(gain, format: .number.sign(strategy: .always(includingZero: false)))")
            context.draw(label.font(.caption2).foregroundStyle(.secondary), at: CGPoint(x: 6, y: y - 7), anchor: .leading)
        }
    }

    private func drawCurves(_ context: GraphicsContext, _ scale: ResponseScale) {
        let current = store.equaliser.splitChannels ? store.channel.rawValue : 0
        let others = store.equaliser.splitChannels ? [1 - current] : []
        for channel in others + [current] {
            var path = Path()
            let points = zip(ResponseScale.curve, store.curves[channel]).prefix { $0.0 <= store.sampleRate / 2 }
            path.addLines(points.map { CGPoint(x: scale.x($0), y: scale.y($1)) })
            let isCurrent = channel == current
            context.stroke(path, with: .color(isCurrent ? .accentColor : .secondary), lineWidth: isCurrent ? 2 : 1)
        }
    }

    private func handle(_ index: Int, _ scale: ResponseScale) -> some View {
        let band = store.bands[index]
        let gain = band.kind.hasGain ? band.gain : 0
        let isSelected = store.selection == index
        let isAudible = band.kind != .off && !band.mute
        let isDot = band.isUnused && !isSelected
        return Group {
            if isDot {
                Circle().fill(.tint).frame(width: 7, height: 7).opacity(0.6)
            } else {
                Text("\(index + 1)")
                    .font(.system(size: 9, weight: .semibold)).monospacedDigit()
                    .foregroundStyle(isSelected ? .white : .primary)
                    .frame(width: 19, height: 19)
                    .background(isSelected ? AnyShapeStyle(.tint) : AnyShapeStyle(.background), in: .circle)
                    .overlay { Circle().strokeBorder(.tint, lineWidth: 1.5) }
            }
        }
            .frame(width: 19, height: 19)
            .opacity(isAudible ? 1 : 0.4)
            .contentShape(.circle)
            .position(
                x: scale.x(band.frequency).clamped(to: 0...scale.size.width),
                y: scale.y(gain).clamped(to: 0...scale.size.height)
            )
            .onTapGesture(count: 2) { store.bands[index].gain = 0 }
            .simultaneousGesture(TapGesture().onEnded { select(index) })
            .gesture(
                DragGesture(minimumDistance: 1)
                    .updating($isDragging) { _, isDragging, _ in isDragging = true }
                    .onChanged { move(index, by: $0.translation, scale) }
            )
            .zIndex(isSelected ? 2 : isDot ? 0 : 1)
            .help("Band \(index + 1). Drag to change the frequency and gain. Hold Option to change Q. Double-click to reset the gain.")
    }

    private func select(_ index: Int) {
        store.selection = index
        isFocused = true
    }

    private func move(_ index: Int, by translation: CGSize, _ scale: ResponseScale) {
        guard store.bands.indices.contains(index) else { return }
        let drag = drag ?? BandDrag(start: store.bands[index], range: scale.range, revision: store.bandsRevision)
        // The band that was being dragged may be gone, or somewhere else.
        guard drag.revision == store.bandsRevision else { return }
        self.drag = drag
        select(index)
        var band = drag.start
        if NSEvent.modifierFlags.contains(.option) {
            band.q = (max(band.q, 0.1) * pow(2, -translation.height / 40)).clamped(to: 0.1...100).rounded(toMultipleOf: 0.01)
        } else {
            let frequency = scale.frequency(x: scale.x(band.frequency) + translation.width)
            band.frequency = frequency.clamped(to: Band.frequencies).rounded(toMultipleOf: frequency < 100 ? 0.1 : 1)
            if band.kind.hasGain {
                let change = -translation.height / scale.size.height * 2 * scale.range
                band.gain = (band.gain + change).rounded(toMultipleOf: 0.1).clamped(to: Band.gains)
            }
        }
        store.bands[index] = band
    }
}

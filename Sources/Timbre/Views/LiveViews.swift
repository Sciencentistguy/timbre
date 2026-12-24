import AppKit
import SwiftUI

/// Draws live audio with Core Animation. In SwiftUI, every frame would update the whole window's view graph, which is
/// expensive with many bands.
@MainActor
class LiveView: NSView {
    private var link: CADisplayLink?

    var isRunning = false {
        didSet {
            guard isRunning != oldValue else { return }
            link?.isPaused = !isRunning
            if !isRunning { withoutAnimation(clear) }
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used in a nib") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        // The link keeps this view alive until it is invalidated.
        link?.invalidate()
        link = nil
        guard window != nil else { return }
        let link = displayLink(target: self, selector: #selector(tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 15, maximum: 30, preferred: 30)
        link.isPaused = !isRunning
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    override func layout() {
        super.layout()
        withoutAnimation(arrange)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsLayout = true
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    @objc private func tick() {
        if window?.occlusionState.contains(.visible) == true { withoutAnimation(update) }
    }

    private func withoutAnimation(_ change: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance(change)
        CATransaction.commit()
    }

    /// Places the layers and sets their colours.
    func arrange() {}
    func update() {}
    func clear() {}
}

struct SpectrumView: NSViewRepresentable {
    var store: EqualiserStore

    func makeNSView(context: Context) -> SpectrumLayerView { SpectrumLayerView(store: store) }

    func updateNSView(_ view: SpectrumLayerView, context: Context) { view.isRunning = store.status.state == .running }
}

final class SpectrumLayerView: LiveView {
    private let store: EqualiserStore
    private let gradient = CAGradientLayer()
    private let shape = CAShapeLayer()
    private var levels: [Float] = []

    init(store: EqualiserStore) {
        self.store = store
        super.init(frame: .zero)
        gradient.startPoint = CGPoint(x: 0.5, y: 1)
        gradient.endPoint = CGPoint(x: 0.5, y: 0)
        gradient.mask = shape
        layer?.addSublayer(gradient)
    }

    override func arrange() {
        gradient.frame = bounds
        shape.frame = bounds
        let accent = NSColor.controlAccentColor
        gradient.colors = [0.35, 0.08].map { accent.withAlphaComponent($0).cgColor }
    }

    override func update() {
        let new = store.spectrum()
        // Rises at once and falls gradually.
        levels = levels.count == new.count ? zip(levels, new).map { max($0 - 1.5, $1) } : new
        let scale = ResponseScale(size: bounds.size, range: 1)
        let path = CGMutablePath()
        path.move(to: .zero)
        for (frequency, level) in zip(ResponseScale.spectrum, levels) {
            // Shows levels from -90 dB to 0 dB.
            let height = (Double(level) / 90 + 1).clamped(to: 0...1) * bounds.height
            path.addLine(to: CGPoint(x: scale.x(Double(frequency)), y: height))
        }
        path.addLine(to: CGPoint(x: bounds.width, y: 0))
        path.closeSubpath()
        shape.path = path
    }

    override func clear() {
        levels = []
        shape.path = nil
    }
}

struct LevelMeters: View {
    var store: EqualiserStore

    var body: some View {
        HStack(spacing: 6) {
            VStack(alignment: .leading, spacing: MeterLayerView.rowSpacing) {
                Text("In").frame(height: MeterLayerView.rowHeight)
                Text("Out").frame(height: MeterLayerView.rowHeight)
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            MeterBars(store: store)
                .frame(width: 200, height: MeterLayerView.rowHeight * 2 + MeterLayerView.rowSpacing)
        }
        .accessibilityHidden(true)
    }
}

private struct MeterBars: NSViewRepresentable {
    var store: EqualiserStore

    func makeNSView(context: Context) -> MeterLayerView { MeterLayerView(store: store) }

    func updateNSView(_ view: MeterLayerView, context: Context) { view.isRunning = store.status.state == .running }
}

final class MeterLayerView: LiveView {
    static let rowHeight = 12.0
    static let rowSpacing = 6.0
    private static let barWidth = 150.0
    private static let barHeight = 4.0

    private let store: EqualiserStore
    private let tracks = (0..<4).map { _ in CALayer() }
    private let bars = (0..<4).map { _ in CALayer() }
    private let warning = NSTextField(labelWithString: "Clipping")
    /// Input left and right, then output left and right.
    private var levels = [Float](repeating: 0, count: 4)
    private var clippedAt = -Double.infinity
    private var updatedAt = -Double.infinity

    init(store: EqualiserStore) {
        self.store = store
        super.init(frame: .zero)
        for bar in tracks + bars {
            bar.cornerRadius = 1.5
            layer?.addSublayer(bar)
        }
        warning.font = .preferredFont(forTextStyle: .caption1)
        warning.textColor = .systemRed
        warning.isHidden = true
        addSubview(warning)
    }

    override func arrange() {
        for (index, track) in tracks.enumerated() {
            let row = Double(index / 2), line = Double(index % 2)
            let top = row * (Self.rowHeight + Self.rowSpacing) + 1 + line * (Self.barHeight + 2)
            track.frame = CGRect(
                x: 0, y: bounds.height - top - Self.barHeight, width: Self.barWidth, height: Self.barHeight)
            track.backgroundColor = NSColor.labelColor.withAlphaComponent(0.1).cgColor
        }
        warning.sizeToFit()
        warning.setFrameOrigin(NSPoint(x: Self.barWidth + 4, y: (Self.rowHeight - warning.frame.height) / 2))
        show()
    }

    override func update() {
        let new = store.takeLevels()
        let now = CACurrentMediaTime()
        defer { updatedAt = now }
        // After a pause, these are the highest levels since it began.
        guard now - updatedAt < 0.5 else { return }
        levels = zip(levels, new.input + new.output).map { max($0 * 0.85, $1) }
        if new.output.contains(where: { $0 > 1 }) { clippedAt = CACurrentMediaTime() }
        show()
    }

    override func clear() {
        levels = levels.map { _ in 0 }
        clippedAt = -.infinity
        show()
    }

    private func show() {
        let isClipping = CACurrentMediaTime() - clippedAt < 2
        warning.isHidden = !isClipping
        for index in bars.indices {
            // Shows the top 60 dB.
            let position = (Double(20 * log10(max(levels[index], 1e-6))) / 60 + 1).clamped(to: 0...1)
            var frame = tracks[index].frame
            frame.size.width *= position
            bars[index].frame = frame
            // Rounded corners would still show on an empty bar.
            bars[index].isHidden = position == 0
            let colour: NSColor = isClipping && index >= 2 ? .systemRed : position > 0.95 ? .systemOrange : .systemGreen
            bars[index].backgroundColor = colour.cgColor
        }
    }
}

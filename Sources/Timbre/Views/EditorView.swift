import SwiftUI

struct EditorView: View {
    @Bindable var store: EqualiserStore

    var body: some View {
        VStack(spacing: 12) {
            header
            StatusBanner(store: store)
            ResponseGraph(store: store).frame(minHeight: 180)
            BandStrip(store: store).frame(height: 300)
            Divider()
            footer
        }
        .padding()
        .frame(minWidth: 820, minHeight: 700)
        .alert(
            store.message?.title ?? "", isPresented: Binding { store.message != nil } set: { if !$0 { store.message = nil } },
            presenting: store.message
        ) { _ in } message: { Text($0.text) }
        .dropDestination(for: URL.self) { urls, _ in
            // Links from a browser would otherwise be downloaded.
            let files = urls.filter(\.isFileURL)
            Task { await store.importPresets(files) }
            return !files.isEmpty
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            Toggle("Equaliser", isOn: $store.isEnabled).toggleStyle(.switch).labelsHidden()
            Text(store.statusText).foregroundStyle(.secondary).lineLimit(1)
            if store.status.state == .running {
                Text("\(store.sampleRate / 1_000, format: .number) kHz").font(.caption).foregroundStyle(.tertiary)
            }
            Spacer()
            PresetMenu(store: store)
            BypassButton(store: store)
        }
    }

    private var footer: some View {
        HStack(alignment: .center, spacing: 20) {
            Grid(alignment: .leading, verticalSpacing: 6) {
                level("Input", $store.equaliser.inputGain, Band.gains, "dB")
                level("Output", $store.equaliser.outputGain, Band.gains, "dB")
                level("Balance", $store.equaliser.balance, -100...100, "%")
            }
            .frame(maxWidth: 340)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Toggle("Prevent clipping", isOn: $store.equaliser.preventsClipping)
                        .help("Lowers the level by as much as the bands could raise it")
                    if store.headroom >= 0.05 {
                        Text("\(-store.headroom, format: Format.gain) dB").monospacedDigit().foregroundStyle(.secondary)
                    }
                }
                HStack {
                    Toggle("Split channels", isOn: $store.splitsChannels)
                    if store.splitsChannels {
                        Picker("Channel", selection: $store.channel) {
                            ForEach(EqualiserStore.Channel.allCases) { Text($0.name).tag($0) }
                        }
                        .pickerStyle(.segmented).labelsHidden().fixedSize()
                    }
                }
                HStack {
                    Button("Flatten") { store.flatten() }.help("Set every band's gain to zero")
                    Button("Sort") { store.sortBands() }.help("Put the bands in order of frequency")
                    if !store.equaliser.unusedBands.isEmpty && store.bands.count > 1 {
                        Button("Remove Unused") { store.removeUnusedBands() }.help("Delete the bands that do nothing")
                    }
                }
                .controlSize(.small)
            }
            Spacer(minLength: 0)
            LevelMeters(store: store)
        }
    }

    private func level(
        _ name: String, _ value: Binding<Double>, _ range: ClosedRange<Double>, _ unit: String
    ) -> some View {
        GridRow {
            Text(name)
            Slider(value: Binding { value.wrappedValue } set: { value.wrappedValue = $0.rounded(toMultipleOf: 0.1) }, in: range)
                .controlSize(.small)
                .accessibilityLabel(name)
                .simultaneousGesture(TapGesture(count: 2).onEnded { value.wrappedValue = 0 })
            NumberField(label: name, value: value, range: range, format: Format.gain).frame(width: 52)
            Text(unit).foregroundStyle(.secondary)
        }
    }
}

/// Bypasses at the same loudness while Shift is held. Then keeps showing that until it is switched off.
private struct BypassButton: View {
    @Bindable var store: EqualiserStore
    @ViewState private var isShiftHeld = false

    var body: some View {
        let matchesLoudness = isShiftHeld || store.bypassesAtSameLoudness
        Toggle(
            matchesLoudness ? "Bypass at Same Loudness" : "Bypass",
            isOn: matchesLoudness ? $store.bypassesAtSameLoudness : $store.bypassesUntouched
        )
        .toggleStyle(.button)
        .keyboardShortcut("b")
        .background {
            // A shortcut that changes as Shift is pressed would not work.
            Button("Bypass at Same Loudness") { store.bypassesAtSameLoudness.toggle() }
                .keyboardShortcut("b", modifiers: [.command, .shift])
                .opacity(0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .help("Hear the original sound (⌘B). Hold Shift to hear it about as loud as the equalised sound, for a fair comparison (⇧⌘B).")
        .onModifierKeysChanged(mask: .shift) { _, modifiers in isShiftHeld = modifiers.contains(.shift) }
    }
}

/// Explains problems that the user can do something about.
private struct StatusBanner: View {
    var store: EqualiserStore

    var body: some View {
        switch store.status.state {
        case .permissionDenied:
            banner("Timbre cannot receive audio until you allow it under “System Audio Recording Only”.") {
                Button("Open System Settings") { NSWorkspace.shared.open(Self.privacySettings) }
            }
        case .awaitingPermission:
            banner("macOS is asking whether Timbre may receive system audio, which it needs in order to equalise it.") {}
        case .failed:
            banner((store.status.error ?? "Something went wrong.") + " Trying again soon.") {
                Button("Try Now") {
                    store.isEnabled = false
                    store.isEnabled = true
                }
            }
        case .off, .noDevice, .idle, .flat, .running: EmptyView()
        }
    }

    private static let privacySettings = URL(
        string: "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AudioCapture")!

    private func banner(_ text: String, @ViewBuilder action: () -> some View) -> some View {
        HStack {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
            Text(text)
            Spacer()
            action()
        }
        .padding(10)
        .background(.yellow.opacity(0.12), in: .rect(cornerRadius: 8))
    }
}

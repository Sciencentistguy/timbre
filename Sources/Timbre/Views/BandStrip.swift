import SwiftUI

/// Every band's controls, side by side. Only creates the visible ones, as measuring all of them is slow.
struct BandStrip: View {
    @Bindable var store: EqualiserStore

    var body: some View {
        let range = ResponseScale.range(for: store.bands)
        let revision = store.bandsRevision
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                LazyHStack(spacing: 6) {
                    ForEach(store.bands.indices.map { BandID(index: $0, revision: revision) }, id: \.self) { id in
                        let index = id.index
                        BandColumn(
                            store: store, id: id, band: store.bands[index], range: range,
                            isSelected: store.selection == index, canDelete: store.bands.count > 1
                        )
                        .equatable()
                    }
                    Button("Add Band", systemImage: "plus") { store.addBand(Band(frequency: 1_000)) }
                        .labelStyle(.iconOnly)
                        .padding(.horizontal, 8)
                        .help("Add a band")
                }
                .padding(.bottom, 10)
            }
            .onChange(of: store.selection) { _, selection in
                if let selection { withAnimation { proxy.scrollTo(BandID(index: selection, revision: store.bandsRevision)) } }
            }
        }
    }
}

/// Once the bands have been replaced or moved, their controls are new ones, which ends any drag or typing in the old ones.
private struct BandID: Hashable {
    var index: Int
    var revision: Int
}

/// Only updates when its own band changes, so its body must not read from the store.
private struct BandColumn: View, Equatable {
    var store: EqualiserStore
    var id: BandID
    var band: Band
    var range: Double
    var isSelected: Bool
    var canDelete: Bool

    nonisolated static func == (old: Self, new: Self) -> Bool {
        old.id == new.id && old.band == new.band && old.range == new.range
            && old.isSelected == new.isSelected && old.canDelete == new.canDelete
    }

    private var index: Int { id.index }

    private func binding<Value>(_ property: WritableKeyPath<Band, Value>) -> Binding<Value> {
        Binding {
            band[keyPath: property]
        } set: {
            // Views can outlive their band for a moment.
            if store.bandsRevision == id.revision, store.bands.indices.contains(index) { store.bands[index][keyPath: property] = $0 }
        }
    }

    var body: some View {
        VStack(spacing: 6) {
            menu
            GainSlider(gain: binding(\.gain), range: range, isActive: band.kind != .off && !band.mute)
                .frame(minHeight: 90)
                .opacity(band.kind.hasGain ? 1 : 0.25)
                .disabled(!band.kind.hasGain)
            field("dB", NumberField(label: "Gain", value: binding(\.gain), range: Band.gains, format: Format.gain))
                .disabled(!band.kind.hasGain)
            field("Hz", NumberField(label: "Frequency", value: binding(\.frequency), range: Band.frequencies, format: Format.frequency))
            field("Q", NumberField(label: "Q", value: binding(\.q), range: Band.qualities, format: Format.quality))
            HStack(spacing: 4) {
                Toggle("M", isOn: binding(\.mute)).help("Mute this band").accessibilityLabel("Mute")
                Toggle("S", isOn: binding(\.solo)).help("Hear only this band and others marked S").accessibilityLabel("Solo")
            }
            .toggleStyle(.button)
            .controlSize(.small)
        }
        .padding(6)
        .frame(width: 80)
        .background(isSelected ? AnyShapeStyle(.tint.opacity(0.15)) : AnyShapeStyle(.quaternary.opacity(0.3)), in: .rect(cornerRadius: 8))
        .contentShape(.rect)
        .onTapGesture { store.selection = index }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Band \(index + 1)")
    }

    private var menu: some View {
        Menu {
            Picker("Type", selection: binding(\.kind)) {
                ForEach(FilterKind.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.inline)
            Picker("Mode", selection: binding(\.mode)) {
                ForEach(FilterMode.allCases) { Text($0.rawValue).tag($0) }
            }
            if band.mode == .rlc {
                Picker("Slope", selection: binding(\.slope)) {
                    ForEach(Band.slopes, id: \.self) { Text("x\($0)").tag($0) }
                }
            }
            Divider()
            Button("Delete Band", role: .destructive) { store.removeBand(index) }.disabled(!canDelete)
        } label: {
            Text("\(index + 1) \(band.kind.rawValue)").font(.caption)
        }
        .menuStyle(.borderlessButton)
        .help("Change the filter: \(band.kind.rawValue), \(band.mode.rawValue)")
    }

    private func field(_ unit: String, _ field: some View) -> some View {
        HStack(spacing: 3) {
            field
            Text(unit).foregroundStyle(.secondary).frame(width: 16, alignment: .leading)
        }
        .font(.caption)
    }
}

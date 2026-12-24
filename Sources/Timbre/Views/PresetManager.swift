import SwiftUI

/// Lists every preset, to add, rename, and delete them.
struct PresetManager: View {
    static let windowID = "presets"

    var store: EqualiserStore
    @ViewState private var selection: String?
    @ViewState private var renaming: String?
    @ViewState private var newName = ""
    @ViewState private var deleting: String?
    @FocusState private var isNameFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            list
            Divider()
            buttons
        }
        .frame(minWidth: 280, minHeight: 240)
        .onAppear {
            store.refreshPresets()
            selection = store.presetName
        }
        .confirmationDialog(
            "Delete “\(deleting ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } },
            presenting: deleting
        ) { name in
            Button("Move to Bin", role: .destructive) { delete(name) }
        } message: { _ in
            Text("Devices that use this preset keep its sound.")
        }
    }

    private var list: some View {
        List(selection: $selection) {
            ForEach(store.presetNames, id: \.self) { name in row(name).tag(name) }
        }
        .listStyle(.inset(alternatesRowBackgrounds: true))
        .contextMenu(forSelectionType: String.self) { names in
            if let name = names.first {
                Button("Load") { store.loadPreset(name) }
                Button("Rename") { rename(name) }
                Divider()
                Button("Delete…", role: .destructive) { deleting = name }
            }
        } primaryAction: { names in
            if let name = names.first { store.loadPreset(name) }
        }
        .onDeleteCommand { deleting = selection }
        .overlay {
            if store.presetNames.isEmpty {
                ContentUnavailableView(
                    "No Presets", systemImage: "slider.vertical.3", description: Text("Click + to save the current settings."))
            }
        }
    }

    private func row(_ name: String) -> some View {
        HStack {
            Image(systemName: "checkmark")
                .opacity(store.presetName == name ? 1 : 0)
                .accessibilityLabel("In use")
                .accessibilityHidden(store.presetName != name)
            if renaming == name {
                TextField("Name", text: $newName)
                    .labelsHidden()
                    .focused($isNameFocused)
                    .onAppear { isNameFocused = true }
                    .onSubmit(finishRenaming)
                    .onExitCommand { renaming = nil }
                    .onChange(of: isNameFocused) { if !isNameFocused { finishRenaming() } }
            } else {
                Text(name).lineLimit(1)
            }
        }
    }

    private var buttons: some View {
        HStack(spacing: 0) {
            Button("Add Preset", systemImage: "plus", action: add)
                .help("Save the current settings as a new preset")
            Divider().frame(height: 14)
            Button("Delete Preset", systemImage: "minus") { deleting = selection }
                .disabled(selected == nil)
                .help("Delete the selected preset")
            Spacer()
            Group {
                Button("Rename") { selected.map(rename) }
                Button("Load") { selected.map(store.loadPreset) }
            }
            .buttonStyle(.bordered)
            .labelStyle(.titleOnly)
            .controlSize(.small)
            .disabled(selected == nil)
            .padding(.trailing, 6)
        }
        .buttonStyle(SquareButtonStyle())
        .labelStyle(.iconOnly)
        .padding(.vertical, 2)
        .background(.bar)
    }

    private var selected: String? { selection.flatMap { store.presetNames.contains($0) ? $0 : nil } }

    private func add() {
        guard let name = store.addPreset() else { return }
        rename(name)
    }

    private func rename(_ name: String) {
        selection = name
        newName = name
        renaming = name
    }

    private func finishRenaming() {
        guard let name = renaming else { return }
        renaming = nil
        if let renamed = store.renamePreset(name, to: newName) { selection = renamed }
    }

    private func delete(_ name: String) {
        let index = store.presetNames.firstIndex(of: name) ?? 0
        store.deletePreset(name)
        let names = store.presetNames
        selection = names.isEmpty ? nil : names[min(index, names.count - 1)]
    }
}

/// Gives the small + and − buttons beneath a list a target of the usual size.
private struct SquareButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(width: 26, height: 22)
            .contentShape(.rect)
            .background(.primary.opacity(configuration.isPressed ? 0.12 : 0), in: .rect(cornerRadius: 4))
            .opacity(isEnabled ? 1 : 0.35)
    }
}

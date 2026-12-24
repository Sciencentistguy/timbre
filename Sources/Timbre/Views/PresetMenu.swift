import SwiftUI
import UniformTypeIdentifiers

/// Buttons that load each preset, for use in any menu.
struct PresetList: View {
    var store: EqualiserStore

    var body: some View {
        ForEach(store.presetNames, id: \.self) { name in
            Toggle(name, isOn: Binding { store.presetName == name } set: { _ in store.loadPreset(name) })
        }
        if store.presetNames.isEmpty { Text("No Presets") }
    }
}

struct PresetMenu: View {
    @Bindable var store: EqualiserStore
    @ViewState private var isNaming = false
    @ViewState private var isImporting = false
    @ViewState private var isDeleting = false
    @ViewState private var newName = ""

    var body: some View {
        Menu {
            PresetList(store: store)
            Divider()
            if let name = store.presetName {
                Button("Save “\(name)”") { store.savePreset(as: name) }
                    .keyboardShortcut("s")
                    .disabled(!store.hasUnsavedChanges)
            }
            Button("Save as New Preset…") {
                newName = store.presetName ?? ""
                isNaming = true
            }
            .keyboardShortcut("s", modifiers: [.command, .shift])
            Button("Delete Preset…") { isDeleting = true }.disabled(store.presetName == nil)
            Divider()
            Toggle("Load Automatically for \(store.status.deviceName ?? "This Device")", isOn: $store.isDevicePreset)
                .disabled(store.presetName == nil || store.status.deviceUID == nil)
            Divider()
            Button("Import…") { isImporting = true }
            Button("Export…", action: export)
            Divider()
            Button("Reset to Default Bands") { store.resetToDefault() }
        } label: {
            Text((store.presetName ?? "No Preset") + (store.hasUnsavedChanges ? " (Edited)" : ""))
        }
        .frame(maxWidth: 260)
        .fixedSize()
        .help("Presets use Easy Effects' format. AutoEq and Equalizer APO files can also be imported.")
        .fileImporter(isPresented: $isImporting, allowedContentTypes: [.json, .plainText], allowsMultipleSelection: true) {
            if case .success(let urls) = $0 { store.importPresets(urls) }
        }
        .alert("Save as New Preset", isPresented: $isNaming) {
            TextField("Name", text: $newName)
            Button("Save") { store.savePreset(as: newName) }.disabled(PresetLibrary.validName(newName) == nil)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("An existing preset with the same name will be replaced.")
        }
        .confirmationDialog("Delete “\(store.presetName ?? "")”?", isPresented: $isDeleting) {
            Button("Move to Bin", role: .destructive) { store.presetName.map(store.deletePreset) }
        }
    }

    private func export() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = store.presetName ?? "Preset"
        if panel.runModal() == .OK, let url = panel.url { store.exportPreset(to: url) }
    }
}

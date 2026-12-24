import SwiftUI

@main
struct TimbreApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        MenuBarExtra {
            MenuContent(store: delegate.store) { delegate.openEditor() }
        } label: {
            MenuBarIcon(delegate: delegate)
        }
        Window("Timbre", id: "editor") {
            EditorView(store: delegate.store)
                .onAppear { delegate.openWindows += 1 }
                .onDisappear { delegate.openWindows -= 1 }
        }
        .defaultSize(width: 940, height: 760)
        .defaultLaunchBehavior(delegate.isFirstLaunch ? .presented : .suppressed)
        .restorationBehavior(.disabled)
        Window("Presets", id: PresetManager.windowID) {
            PresetManager(store: delegate.store)
                .onAppear { delegate.openWindows += 1 }
                .onDisappear { delegate.openWindows -= 1 }
        }
        .defaultSize(width: 320, height: 360)
        .defaultLaunchBehavior(.suppressed)
        .restorationBehavior(.disabled)
    }
}

/// Always present, so it also gives the app delegate a way to open the editor.
private struct MenuBarIcon: View {
    var delegate: AppDelegate
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        let store = delegate.store
        let isActive = store.isEnabled && !store.equaliser.bypass && store.status.state != .flat
        Image(systemName: isActive ? "waveform" : "waveform.slash")
            .accessibilityLabel("Timbre")
            .onAppear {
                delegate.openEditor = {
                    NSApp.setActivationPolicy(.regular)
                    openWindow(id: "editor")
                    NSApp.activate()
                }
                delegate.store.showEditor = delegate.openEditor
            }
    }
}

private struct MenuContent: View {
    @Bindable var store: EqualiserStore
    var openEditor: () -> Void

    var body: some View {
        Text(store.statusText)
        Toggle("Equaliser", isOn: $store.isEnabled)
        Toggle("Bypass", isOn: $store.bypassesUntouched).disabled(!store.isEnabled)
        Toggle("Bypass at Same Loudness", isOn: $store.bypassesAtSameLoudness).disabled(!store.isEnabled)
        Divider()
        Menu("Preset for \(store.status.deviceName ?? "This Device")") { PresetList(store: store) }
        Button("Open Editor…", action: openEditor)
        Divider()
        Toggle("Open at Login", isOn: Binding { store.opensAtLogin } set: { store.setOpensAtLogin($0) })
            .disabled(!store.canOpenAtLogin)
        Button("Quit Timbre") { NSApp.terminate(nil) }.keyboardShortcut("q")
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let store: EqualiserStore
    let isFirstLaunch: Bool
    var openEditor: () -> Void = {}
    /// The app is only in the Dock while it has windows.
    var openWindows = 0 {
        didSet { NSApp.setActivationPolicy(openWindows > 0 ? .regular : .accessory) }
    }
    private let previewFolder = AppDelegate.argument("--render-previews")
    private let diagnosticsFile = AppDelegate.argument("--diagnose")

    override init() {
        isFirstLaunch = !UserDefaults.standard.bool(forKey: "hasLaunched") && previewFolder == nil && diagnosticsFile == nil
        // Previews and diagnostics leave the user's settings alone.
        let defaults = previewFolder == nil && diagnosticsFile == nil ? UserDefaults.standard : nil
        store = EqualiserStore(deviceUID: AppDelegate.argument("--device"), defaults: defaults)
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if let previewFolder {
            Task { await PreviewRenderer.render(to: URL(filePath: previewFolder)); NSApp.terminate(nil) }
        } else if let diagnosticsFile {
            Task { await Diagnostics.run(store, writingTo: URL(filePath: diagnosticsFile)); NSApp.terminate(nil) }
        } else {
            UserDefaults.standard.set(true, forKey: "hasLaunched")
            if isFirstLaunch { NSApp.activate() }
        }
    }

    /// Opening the app again, such as from Finder, shows the editor.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        openEditor()
        return false
    }

    func applicationDidBecomeActive(_ notification: Notification) { store.check() }

    func applicationWillTerminate(_ notification: Notification) { store.shutDown() }

    private static func argument(_ name: String) -> String? {
        let arguments = CommandLine.arguments
        return arguments.firstIndex(of: name).flatMap { arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil }
    }
}

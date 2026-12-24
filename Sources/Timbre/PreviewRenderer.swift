import AppKit
import SwiftUI

/// Renders the editor to PNG files. Stands in for Xcode previews.
@MainActor
enum PreviewRenderer {
    static func render(to folder: URL) async {
        let store = EqualiserStore(defaults: nil)
        // Finding the output device loads its settings, which would replace the ones below.
        for _ in 0..<20 where store.deviceUID == nil { try? await Task.sleep(for: .milliseconds(100)) }
        store.equaliser.left = [
            Band(kind: .highPass, mode: .rlc, slope: 1, frequency: 28, q: 0.7),
            Band(kind: .lowShelf, frequency: 105, q: 0.7, gain: 5.5),
            Band(frequency: 240, q: 1.1, gain: -3.2),
            Band(frequency: 900, q: 1.4, gain: 1.8),
            Band(frequency: 2_300, q: 2.2, gain: -4.6),
            Band(frequency: 4_100, q: 3, gain: 3.1, mute: true),
            Band(frequency: 6_200, q: 4, gain: -5),
            Band(kind: .highShelf, frequency: 10_000, q: 0.7, gain: 2.5),
        ] + [40, 160, 500, 1_400, 14_000].map { Band(frequency: $0) }
        store.selection = 4
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try await write(store, .aqua, to: folder.appending(path: "editor-light.png"))
            try await write(PresetManager(store: store), .aqua, NSSize(width: 320, height: 360), to: folder.appending(path: "presets.png"))
            store.splitsChannels = true
            store.equaliser.right[1].gain = -2
            try await write(store, .darkAqua, to: folder.appending(path: "editor-dark-split.png"))
        } catch {
            FileHandle.standardError.write(Data("\(error.localizedDescription)\n".utf8))
        }
    }

    private static func write(_ store: EqualiserStore, _ name: NSAppearance.Name, to url: URL) async throws {
        try await write(EditorView(store: store), name, NSSize(width: 940, height: 760), to: url)
    }

    private static func write(
        _ view: some View, _ name: NSAppearance.Name, _ size: NSSize, to url: URL
    ) async throws {
        let host = NSHostingView(rootView: view.background(Color(nsColor: .windowBackgroundColor)))
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: name)
        window.contentView = host
        window.setContentSize(size)
        try await Task.sleep(for: .milliseconds(300))
        host.layoutSubtreeIfNeeded()
        guard let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { throw CocoaError(.fileWriteUnknown) }
        host.cacheDisplay(in: host.bounds, to: bitmap)
        guard let data = bitmap.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
        try data.write(to: url)
    }
}

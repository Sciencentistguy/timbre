import Foundation

/// A folder of presets in Easy Effects' format.
@MainActor
struct PresetLibrary {
    let folder: URL

    static let standard = PresetLibrary(folder: .applicationSupportDirectory.appending(path: "Timbre/Presets"))

    var names: [String] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "json" }
            .map { $0.deletingPathExtension().lastPathComponent }
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    func load(_ name: String) throws -> ImportedPreset {
        try Self.read(url(for: name))
    }

    static func read(_ url: URL) throws -> ImportedPreset {
        try Engine.importPreset(String(contentsOf: url, encoding: .utf8))
    }

    /// Reads in the background, as files from elsewhere may be on a slow network volume.
    static func readInBackground(_ url: URL) async throws -> ImportedPreset {
        let text = try await Task.detached { try String(contentsOf: url, encoding: .utf8) }.value
        return try Engine.importPreset(text)
    }

    func save(_ equaliser: Equaliser, as name: String) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Engine.exportPreset(equaliser).write(to: url(for: name), options: .atomic)
    }

    func moveToBin(_ name: String) throws {
        try FileManager.default.trashItem(at: url(for: name), resultingItemURL: nil)
    }

    func rename(_ name: String, to newName: String) throws {
        try FileManager.default.moveItem(at: url(for: name), to: url(for: newName))
    }

    /// A version of the name that can be a file's, or nil if nothing is left of it.
    static func validName(_ name: String) -> String? {
        let name = name.replacing(/[\/:]/, with: "-").trimmingCharacters(in: .whitespacesAndNewlines)
        return name.isEmpty || name.hasPrefix(".") ? nil : name
    }

    func unusedName(like name: String) -> String {
        let taken = Set(names.map { $0.lowercased() })
        let candidates = [name] + (2...taken.count + 2).map { "\(name) \($0)" }
        return candidates.first { !taken.contains($0.lowercased()) }!
    }

    private func url(for name: String) -> URL { folder.appending(path: "\(name).json") }
}

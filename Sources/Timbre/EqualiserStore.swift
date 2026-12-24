import AppKit
import Observation
import ServiceManagement

@MainActor @Observable
final class EqualiserStore {
    enum Channel: Int, CaseIterable, Identifiable {
        case left, right
        var id: Self { self }
        var name: String { self == .left ? "Left" : "Right" }
    }

    struct Message: Identifiable {
        let id = UUID()
        var title: String
        var text: String
    }

    var equaliser: Equaliser {
        didSet { if equaliser != oldValue { equaliserChanged() } }
    }
    var isEnabled: Bool {
        didSet {
            engine.setEnabled(isEnabled)
            defaults?.set(isEnabled, forKey: "isEnabled")
        }
    }
    var channel = Channel.left {
        didSet { bandsRevision += 1 }
    }
    var selection: Int?
    var message: Message? {
        didSet { if message != nil { showEditor() } }
    }
    /// Changes whenever a position in `bands` may have come to mean another band.
    private(set) var bandsRevision = 0
    /// Messages appear in the editor, which may be closed.
    @ObservationIgnored var showEditor: () -> Void = {}

    private(set) var status = EngineStatus()
    private(set) var presetNames: [String]
    private(set) var presetName: String?
    /// The device whose settings these are. Stays the same while there is no output device.
    private(set) var deviceUID: String?
    @ObservationIgnored private var profileKey = ""
    private(set) var headroom = 0.0
    /// The combined response of the bands, for the left and right channels, at `ResponseScale.curve`.
    private(set) var curves: [[Double]] = [[], []]

    private var savedPreset: Equaliser?
    @ObservationIgnored private var profiles: DeviceProfiles
    @ObservationIgnored private var engine: Engine!
    @ObservationIgnored private var saving: Task<Void, Never>?
    private let defaults: UserDefaults?
    private let library: PresetLibrary

    /// Without defaults, nothing is saved.
    init(deviceUID: String? = nil, defaults: UserDefaults? = .standard, library: PresetLibrary = .standard) {
        self.defaults = defaults
        self.library = library
        profiles = DeviceProfiles(defaults: defaults)
        equaliser = Equaliser()
        isEnabled = defaults?.object(forKey: "isEnabled") as? Bool ?? (defaults != nil)
        presetNames = library.names

        engine = Engine(deviceUID: deviceUID) { [weak self] in self?.statusChanged() }
        engine.setEnabled(isEnabled)
        updateCurves()
    }

    func shutDown() {
        save()
        engine.shutDown()
    }

    // MARK: Status

    /// Permissions can change while another app is in front.
    func check() {
        engine.check()
        opensAtLogin = Self.isLoginItem
    }

    private func statusChanged() {
        let old = status
        status = engine.status
        if status.sampleRate != old.sampleRate { updateCurves() }
        if let device = status.deviceUID, device != deviceUID { switchDevice(to: device) }
    }

    func switchDevice(to device: String) {
        save()
        profileKey = DeviceIdentity.key(for: device)
        let profile = profiles.profile(for: profileKey)
        deviceUID = device
        selection = nil
        channel = .left
        presetName = profile.presetName.flatMap { presetNames.contains($0) ? $0 : nil }
        savedPreset = presetName.flatMap { try? library.load($0).settings.preset }
        var restored = profile.equaliser
        if !profile.hasUnsavedChanges, let savedPreset { restored.apply(preset: savedPreset) }
        restored.copyBypass(from: equaliser)
        equaliser = restored
        // Needed even if the settings are the same as the last device's.
        engine.configure(equaliser, for: device)
    }

    var statusText: String {
        let device = status.deviceName ?? "the output device"
        return switch status.state {
        case .off: "Off"
        case .awaitingPermission: "Waiting for permission"
        case .permissionDenied: "Needs permission"
        case .noDevice: "No output device"
        case .idle: "Ready for \(device)"
        case .flat: "Flat on \(device)"
        case .running where equaliser.bypass: "Bypassed on \(device)"
        case .running: "Equalising \(device)"
        case .failed: status.error ?? "Something went wrong"
        }
    }

    var sampleRate: Double { status.sampleRate > 0 ? status.sampleRate : 48_000 }

    func takeLevels() -> (input: [Float], output: [Float]) {
        let levels = engine.takeLevels()
        return ([levels.input.0, levels.input.1], [levels.output.0, levels.output.1])
    }

    func spectrum() -> [Float] { engine.spectrum(at: ResponseScale.spectrum, sampleRate: sampleRate) }

    // MARK: Bands

    /// The bands being edited.
    var bands: [Band] {
        get { equaliser.splitChannels && channel == .right ? equaliser.right : equaliser.left }
        set {
            if equaliser.splitChannels && channel == .right { equaliser.right = newValue } else { equaliser.left = newValue }
        }
    }

    /// Hears the original sound, either untouched or as loud as the equalised sound.
    var bypassesUntouched: Bool {
        get { equaliser.bypass && !equaliser.bypassMatchesLoudness }
        set { setBypass(newValue, matchesLoudness: false) }
    }

    var bypassesAtSameLoudness: Bool {
        get { equaliser.bypass && equaliser.bypassMatchesLoudness }
        set { setBypass(newValue, matchesLoudness: true) }
    }

    private func setBypass(_ bypass: Bool, matchesLoudness: Bool) {
        var changed = equaliser
        changed.bypass = bypass
        changed.bypassMatchesLoudness = bypass && matchesLoudness
        equaliser = changed
    }

    func addBand(_ band: Band) {
        bands.append(band)
        // Easy Effects' presets have the same number of bands on both sides.
        if equaliser.splitChannels {
            if channel == .left { equaliser.right.append(band.silent) } else { equaliser.left.append(band.silent) }
        }
        selection = bands.count - 1
    }

    func removeBand(_ index: Int) {
        guard bands.count > 1, bands.indices.contains(index) else { return }
        var changed = equaliser
        let (side, other) = channel == .left || !changed.splitChannels
            ? (\Equaliser.left, \Equaliser.right) : (\Equaliser.right, \Equaliser.left)
        changed[keyPath: side].remove(at: index)
        if changed.splitChannels {
            // The other side also loses a band, but only one that does nothing.
            let others = changed[keyPath: other]
            let isSpare = { (index: Int) in
                others.indices.contains(index) && others[index].isUnused && !others[index].solo
            }
            if let spare = isSpare(index) ? index : others.indices.last(where: isSpare) {
                changed[keyPath: other].remove(at: spare)
            }
            changed.matchSides()
        }
        equaliser = changed
        bandsMoved()
    }

    private func bandsMoved() {
        selection = nil
        bandsRevision += 1
    }

    var splitsChannels: Bool {
        get { equaliser.splitChannels }
        set {
            var changed = equaliser
            if newValue {
                if changed.right.isEmpty { changed.right = changed.left }
                changed.matchSides()
            }
            changed.splitChannels = newValue
            channel = .left
            equaliser = changed
        }
    }

    func sortBands() {
        bandsMoved()
        // Split channels keep separate frequencies, so each is sorted by itself.
        equaliser.left.sort { $0.frequency < $1.frequency }
        if equaliser.splitChannels { equaliser.right.sort { $0.frequency < $1.frequency } }
    }

    func removeUnusedBands() {
        bandsMoved()
        equaliser.removeUnusedBands()
    }

    func flatten() {
        for index in equaliser.left.indices { equaliser.left[index].gain = 0 }
        guard equaliser.splitChannels else { return }
        for index in equaliser.right.indices { equaliser.right[index].gain = 0 }
    }

    // MARK: Presets

    /// Counts a preset that cannot be read as changed, so that its file does not replace these settings later.
    var hasUnsavedChanges: Bool { presetName != nil && savedPreset != equaliser.preset }

    func loadPreset(_ name: String) {
        attempt("Could not load “\(name)”") {
            show(try library.load(name).settings, as: name)
        }
    }

    func resetToDefault() { show(Equaliser(), as: nil) }

    private func show(_ settings: Equaliser, as name: String?) {
        selection = nil
        channel = .left
        equaliser.apply(preset: settings.preset)
        savedPreset = name == nil ? nil : settings.preset
        presetName = name
        save()
    }

    func savePreset(as name: String) {
        guard let validName = PresetLibrary.validName(name) else { return }
        // Files' names usually ignore case, so this would replace the existing preset.
        let name = presetNames.first { $0.caseInsensitiveCompare(validName) == .orderedSame } ?? validName
        attempt("Could not save “\(name)”") {
            try library.save(equaliser, as: name)
            // Reading it back shows exactly what the file holds.
            show(try library.load(name).settings, as: name)
            presetNames = library.names
        }
    }

    /// Files can also be added to the folder by hand.
    func refreshPresets() { presetNames = library.names }

    /// Saves the current settings under a name that is not in use, and returns it.
    func addPreset() -> String? {
        let name = library.unusedName(like: "New Preset")
        savePreset(as: name)
        return presetNames.contains(name) ? name : nil
    }

    /// Returns the name that it now has, or nil if it could not be renamed.
    func renamePreset(_ name: String, to newName: String) -> String? {
        guard let newName = PresetLibrary.validName(newName), newName != name else { return nil }
        let isTaken = library.names.contains { $0 != name && $0.caseInsensitiveCompare(newName) == .orderedSame }
        var renamed: String?
        attempt("Could not rename “\(name)”") {
            if isTaken { throw EngineError(errorDescription: "There is already a preset called “\(newName)”.") }
            try library.rename(name, to: newName)
            presetNames = library.names
            profiles.renamePreset(name, to: newName)
            if presetName == name { presetName = newName }
            renamed = newName
        }
        return renamed
    }

    func deletePreset(_ name: String) {
        attempt("Could not delete “\(name)”") {
            try library.moveToBin(name)
            presetNames = library.names
            profiles.forgetPreset(name)
            if presetName == name {
                presetName = nil
                savedPreset = nil
            }
        }
    }

    func importPresets(_ urls: [URL]) async {
        var messages: [Message] = []
        for url in urls {
            let title = url.deletingPathExtension().lastPathComponent
            do {
                var preset = try await PresetLibrary.readInBackground(url)
                // Easy Effects' presets often have 32 bands, however few are used.
                preset.settings.removeUnusedBands()
                let name = library.unusedName(like: PresetLibrary.validName(title) ?? "Imported")
                try library.save(preset.settings, as: name)
                presetNames = library.names
                show(try library.load(name).settings, as: name)
                if !preset.warnings.isEmpty {
                    messages.append(Message(
                        title: "“\(name)” was imported with changes", text: preset.warnings.joined(separator: "\n")))
                }
            } catch {
                messages.append(Message(title: "Could not import “\(title)”", text: error.localizedDescription))
            }
        }
        if messages.count > 1 {
            let text = messages.map { "\($0.title):\n\($0.text)" }.joined(separator: "\n\n")
            message = Message(title: "Some presets had problems", text: text)
        } else if let only = messages.first {
            message = only
        }
    }

    func exportPreset(to url: URL) {
        attempt("Could not export the preset") {
            try Engine.exportPreset(equaliser).write(to: url, options: .atomic)
            let limit = 32
            if equaliser.left.count > limit {
                message = Message(
                    title: "Easy Effects will not use every band",
                    text: "The preset has \(equaliser.left.count) bands, but Easy Effects only reads the first \(limit).")
            }
        }
    }

    private func attempt(_ title: String, _ action: () throws -> Void) {
        do { try action() } catch { message = Message(title: title, text: error.localizedDescription) }
    }

    // MARK: Changes

    private func equaliserChanged() {
        if let deviceUID { engine.configure(equaliser, for: deviceUID) }
        updateCurves()
        saving?.cancel()
        saving = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            if !Task.isCancelled { self?.save() }
        }
    }

    private func save() {
        saving?.cancel()
        guard deviceUID != nil else { return }
        var saved = equaliser
        saved.copyBypass(from: Equaliser())
        profiles[profileKey] = DeviceProfile(
            equaliser: saved, presetName: presetName, hasUnsavedChanges: hasUnsavedChanges)
    }

    private func updateCurves() {
        var bandsOnly = equaliser.preset
        bandsOnly.inputGain = 0
        bandsOnly.outputGain = 0
        bandsOnly.balance = 0
        curves = [0, 1].map {
            Engine.response(of: bandsOnly, channel: $0, at: ResponseScale.curve, sampleRate: sampleRate).decibels
        }
        headroom = Engine.response(of: equaliser, channel: 0, at: [1_000], sampleRate: sampleRate).headroom
    }

    // MARK: Opening at login

    /// A copy in the Nix store changes its path with every version, which would break the login item.
    let canOpenAtLogin = !Bundle.main.bundlePath.hasPrefix("/nix/store/")

    /// A copy of the system's setting, which cannot be observed.
    private(set) var opensAtLogin = isLoginItem

    private static var isLoginItem: Bool { SMAppService.mainApp.status == .enabled }

    func setOpensAtLogin(_ opens: Bool) {
        attempt("Could not change the login item") {
            if opens { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
        }
        opensAtLogin = Self.isLoginItem
    }
}

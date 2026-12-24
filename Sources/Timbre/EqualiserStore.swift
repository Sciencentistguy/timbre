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
    var channel = Channel.left
    var selection: Int?
    var message: Message?

    private(set) var status = EngineStatus()
    private(set) var presetNames: [String]
    private(set) var presetName: String?
    private(set) var headroom = 0.0
    /// The combined response of the bands, for the left and right channels, at `ResponseScale.curve`.
    private(set) var curves: [[Double]] = [[], []]

    private var savedPreset: Equaliser?
    private var devicePresets: [String: String]
    @ObservationIgnored private var engine: Engine!
    @ObservationIgnored private var saving: Task<Void, Never>?
    private let defaults: UserDefaults?
    private let library: PresetLibrary

    /// Without defaults, nothing is saved.
    init(deviceUID: String? = nil, defaults: UserDefaults? = .standard, library: PresetLibrary = .standard) {
        self.defaults = defaults
        self.library = library
        let saved = defaults?.data(forKey: "equaliser").flatMap { try? JSONDecoder().decode(Equaliser.self, from: $0) }
        equaliser = saved ?? Equaliser()
        isEnabled = defaults?.object(forKey: "isEnabled") as? Bool ?? (defaults != nil)
        devicePresets = defaults?.dictionary(forKey: "devicePresets") as? [String: String] ?? [:]
        presetNames = library.names
        presetName = defaults?.string(forKey: "presetName").flatMap { presetNames.contains($0) ? $0 : nil }
        savedPreset = presetName.flatMap { try? library.load($0).settings.preset }

        engine = Engine(deviceUID: deviceUID) { [weak self] in self?.statusChanged() }
        equaliser.bypass = false
        engine.configure(equaliser)
        engine.setEnabled(isEnabled)
        updateCurves()
    }

    func shutDown() {
        save()
        engine.shutDown()
    }

    // MARK: Status

    /// Permissions can change while another app is in front.
    func check() { engine.check() }

    private func statusChanged() {
        let old = status
        status = engine.status
        if status.sampleRate != old.sampleRate { updateCurves() }
        if status.deviceUID != old.deviceUID, let device = status.deviceUID, let preset = devicePresets[device],
           preset != presetName, presetNames.contains(preset) {
            loadPreset(preset)
        }
    }

    var statusText: String {
        let device = status.deviceName ?? "the output device"
        return switch status.state {
        case .off: "Off"
        case .awaitingPermission: "Waiting for permission"
        case .permissionDenied: "Needs permission"
        case .noDevice: "No output device"
        case .idle: "Ready for \(device)"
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

    var canAddBand: Bool { bands.count < Equaliser.maximumBands }

    func addBand(_ band: Band) {
        guard canAddBand else { return }
        bands.append(band)
        // Easy Effects' presets have the same number of bands on both sides.
        if equaliser.splitChannels {
            var silent = band
            silent.gain = 0
            silent.kind = .bell
            if channel == .left { equaliser.right.append(silent) } else { equaliser.left.append(silent) }
        }
        selection = bands.count - 1
    }

    func removeBand(_ index: Int) {
        guard bands.count > 1, bands.indices.contains(index) else { return }
        equaliser.left.remove(at: index)
        if equaliser.right.indices.contains(index) { equaliser.right.remove(at: index) }
        selection = nil
    }

    var splitsChannels: Bool {
        get { equaliser.splitChannels }
        set {
            var changed = equaliser
            if newValue { changed.right = changed.left }
            changed.splitChannels = newValue
            channel = .left
            equaliser = changed
        }
    }

    func sortBands() {
        selection = nil
        // Split channels keep separate frequencies, so each is sorted by itself.
        equaliser.left.sort { $0.frequency < $1.frequency }
        equaliser.right.sort { $0.frequency < $1.frequency }
    }

    func flatten() {
        for index in equaliser.left.indices { equaliser.left[index].gain = 0 }
        for index in equaliser.right.indices { equaliser.right[index].gain = 0 }
    }

    // MARK: Presets

    var hasUnsavedChanges: Bool { savedPreset.map { $0 != equaliser.preset } ?? false }

    func loadPreset(_ name: String) {
        attempt("Could not load “\(name)”") {
            show(try library.load(name).settings, as: name)
        }
    }

    func resetToDefault() { show(Equaliser(), as: nil) }

    private func show(_ settings: Equaliser, as name: String?) {
        selection = nil
        channel = .left
        equaliser.apply(preset: settings)
        savedPreset = name == nil ? nil : settings.preset
        presetName = name
        defaults?.set(name, forKey: "presetName")
    }

    func savePreset(as name: String) {
        guard let name = PresetLibrary.validName(name) else { return }
        attempt("Could not save “\(name)”") {
            try library.save(equaliser, as: name)
            // Reading it back shows exactly what the file holds.
            show(try library.load(name).settings, as: name)
            presetNames = library.names
        }
    }

    func deletePreset(_ name: String) {
        attempt("Could not delete “\(name)”") {
            try library.moveToBin(name)
            presetNames = library.names
            devicePresets = devicePresets.filter { $0.value != name }
            defaults?.set(devicePresets, forKey: "devicePresets")
            if presetName == name {
                presetName = nil
                savedPreset = nil
                defaults?.removeObject(forKey: "presetName")
            }
        }
    }

    func importPresets(_ urls: [URL]) {
        for url in urls {
            let title = url.deletingPathExtension().lastPathComponent
            attempt("Could not import “\(title)”") {
                let preset = try PresetLibrary.read(url)
                let name = library.unusedName(like: PresetLibrary.validName(title) ?? "Imported")
                try library.save(preset.settings, as: name)
                presetNames = library.names
                show(try library.load(name).settings, as: name)
                if !preset.warnings.isEmpty {
                    message = Message(
                        title: "“\(name)” was imported with changes", text: preset.warnings.joined(separator: "\n"))
                }
            }
        }
    }

    func exportPreset(to url: URL) {
        attempt("Could not export the preset") { try Engine.exportPreset(equaliser).write(to: url, options: .atomic) }
    }

    /// Whether the current preset loads by itself when the current device becomes the output.
    var isDevicePreset: Bool {
        get { status.deviceUID.map { devicePresets[$0] == presetName && presetName != nil } ?? false }
        set {
            guard let device = status.deviceUID else { return }
            devicePresets[device] = newValue ? presetName : nil
            defaults?.set(devicePresets, forKey: "devicePresets")
        }
    }

    private func attempt(_ title: String, _ action: () throws -> Void) {
        do { try action() } catch { message = Message(title: title, text: error.localizedDescription) }
    }

    // MARK: Changes

    private func equaliserChanged() {
        engine.configure(equaliser)
        updateCurves()
        saving?.cancel()
        saving = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            if !Task.isCancelled { self?.save() }
        }
    }

    private func save() {
        defaults?.set(try? JSONEncoder().encode(equaliser), forKey: "equaliser")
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

    var opensAtLogin: Bool {
        get { SMAppService.mainApp.status == .enabled }
        set {
            attempt("Could not change the login item") {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            }
        }
    }
}

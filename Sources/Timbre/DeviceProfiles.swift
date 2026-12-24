import Foundation

/// What was last used on one output device.
struct DeviceProfile: Codable, Equatable {
    var equaliser = Equaliser()
    var presetName: String?
    /// Otherwise the preset's file is read again, in case it was changed while using another device.
    var hasUnsavedChanges = false
}

/// Remembers a profile for every output device, by its `DeviceIdentity` key.
struct DeviceProfiles {
    private static let key = "deviceProfiles"

    private var profiles: [String: DeviceProfile]
    /// From versions with one set of settings for all devices. Goes to the first device that is used.
    private var inherited: DeviceProfile?
    private let defaults: UserDefaults?

    /// Without defaults, nothing is saved.
    init(defaults: UserDefaults?) {
        self.defaults = defaults
        let decode = { (data: Data) in try? JSONDecoder().decode([String: DeviceProfile].self, from: data) }
        if let profiles = defaults?.data(forKey: Self.key).flatMap(decode) {
            self.profiles = profiles
            return
        }
        profiles = [:]
        if let equaliser = defaults?.data(forKey: "equaliser")
            .flatMap({ try? JSONDecoder().decode(Equaliser.self, from: $0) }) {
            let presetName = defaults?.string(forKey: "presetName")
            inherited = DeviceProfile(equaliser: equaliser, presetName: presetName, hasUnsavedChanges: true)
        }
    }

    /// Devices that have not been used before start out flat.
    mutating func profile(for device: String) -> DeviceProfile {
        if let profile = profiles[device] { return profile }
        let older = profiles.keys.sorted().first { DeviceIdentity.matches(key: device, olderKey: $0) }
        let profile = older.flatMap { profiles[$0] } ?? inherited ?? DeviceProfile()
        inherited = nil
        self[device] = profile
        return profile
    }

    subscript(device: String) -> DeviceProfile? {
        get { profiles[device] }
        set {
            guard profiles[device] != newValue else { return }
            profiles[device] = newValue
            save()
        }
    }

    /// Devices keep the sound of a deleted preset.
    mutating func forgetPreset(_ name: String) {
        for device in profiles.keys where profiles[device]?.presetName == name {
            profiles[device]?.presetName = nil
            profiles[device]?.hasUnsavedChanges = false
        }
        save()
    }

    mutating func renamePreset(_ name: String, to newName: String) {
        for device in profiles.keys where profiles[device]?.presetName == name {
            profiles[device]?.presetName = newName
        }
        save()
    }

    private func save() {
        guard let defaults, let data = try? JSONEncoder().encode(profiles) else { return }
        defaults.set(data, forKey: Self.key)
        for old in ["equaliser", "presetName", "devicePresets"] { defaults.removeObject(forKey: old) }
    }
}

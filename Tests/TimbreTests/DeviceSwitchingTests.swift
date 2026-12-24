import Foundation
import Testing
@testable import Timbre

/// Uses a device that does not exist, so that no audio is affected.
@MainActor
struct DeviceSwitchingTests {
    private let suite = "TimbreTests-\(UUID().uuidString)"
    private let folder = URL.temporaryDirectory.appending(path: "TimbreTests-\(UUID().uuidString)")

    private func withStore(_ body: (EqualiserStore) throws -> Void) rethrows {
        let defaults = UserDefaults(suiteName: suite)!
        defaults.set(false, forKey: "isEnabled")
        let store = EqualiserStore(
            deviceUID: "TimbreTests", defaults: defaults, library: PresetLibrary(folder: folder))
        defer { store.shutDown() }
        try body(store)
    }

    private func cleanUp() {
        UserDefaults.standard.removePersistentDomain(forName: suite)
        try? FileManager.default.removeItem(at: folder)
    }

    @Test func eachDeviceKeepsItsPresetAndChanges() {
        defer { cleanUp() }
        withStore { store in
            store.switchDevice(to: "headphones")
            store.equaliser.left[0].gain = 6
            store.savePreset(as: "Bass")
            store.switchDevice(to: "speakers")
            #expect(store.presetName == nil)
            #expect(store.equaliser == Equaliser())
            store.loadPreset("Bass")
            store.equaliser.left[1].gain = -3
            store.switchDevice(to: "headphones")
            #expect(store.presetName == "Bass")
            #expect(!store.hasUnsavedChanges)
            #expect(store.equaliser.left[1].gain == 0)
        }
        // Another launch, on the other device.
        withStore { store in
            store.switchDevice(to: "speakers")
            #expect(store.presetName == "Bass")
            #expect(store.hasUnsavedChanges)
            #expect(store.equaliser.left[1].gain == -3)
        }
    }

    @Test func savingAPresetUpdatesOtherDevicesThatUseIt() {
        defer { cleanUp() }
        withStore { store in
            store.switchDevice(to: "headphones")
            store.savePreset(as: "Shared")
            store.switchDevice(to: "speakers")
            store.loadPreset("Shared")
            store.equaliser.left[0].gain = 4
            store.savePreset(as: "Shared")
            store.switchDevice(to: "headphones")
            #expect(store.equaliser.left[0].gain == 4)
            #expect(!store.hasUnsavedChanges)
        }
    }

    @Test func theFirstDeviceInheritsSettingsFromOlderVersions() throws {
        defer { cleanUp() }
        let defaults = UserDefaults(suiteName: suite)!
        var old = Equaliser()
        old.left[2].gain = 5
        try PresetLibrary(folder: folder).save(old, as: "hd800")
        defaults.set(try JSONEncoder().encode(old), forKey: "equaliser")
        defaults.set("hd800", forKey: "presetName")
        withStore { store in
            store.switchDevice(to: "DAC")
            #expect(store.presetName == "hd800")
            #expect(!store.hasUnsavedChanges)
            #expect(store.equaliser.left[2].gain == 5)
            store.switchDevice(to: "speakers")
            #expect(store.presetName == nil)
            #expect(store.equaliser == Equaliser())
        }
    }

    @Test func bypassAppliesToEveryDeviceAndIsNotRemembered() {
        defer { cleanUp() }
        withStore { store in
            store.switchDevice(to: "headphones")
            store.bypassesAtSameLoudness = true
            store.switchDevice(to: "speakers")
            #expect(store.bypassesAtSameLoudness)
            #expect(!store.bypassesUntouched)
        }
        withStore { store in
            store.switchDevice(to: "headphones")
            #expect(!store.equaliser.bypass)
        }
    }

    @Test func deletingABandLeavesTheOtherSideAudible() {
        withStore { store in
            store.equaliser.left[0].gain = 6
            store.splitsChannels = true
            store.addBand(Band(frequency: 25, gain: 3))
            store.sortBands()
            let revision = store.bandsRevision
            store.removeBand(0)
            #expect(store.bandsRevision != revision)
            #expect(store.equaliser.left.map(\.frequency) == Equaliser().left.map(\.frequency))
            #expect(store.equaliser.right.count == 10)
            #expect(store.equaliser.right.contains { $0.frequency == 31.5 && $0.gain == 6 })
        }
        cleanUp()
    }

    @Test func joiningTheChannelsKeepsTheRightSide() {
        defer { cleanUp() }
        withStore { store in
            store.splitsChannels = true
            store.equaliser.right[2].gain = 5
            store.splitsChannels = false
            store.addBand(Band(frequency: 300, gain: 1))
            store.splitsChannels = true
            #expect(store.equaliser.right[2].gain == 5)
            #expect(store.equaliser.right.count == store.equaliser.left.count)
            store.resetToDefault()
            store.equaliser.left[0].gain = 2
            store.splitsChannels = true
            #expect(store.equaliser.right[0].gain == 2)
        }
    }

    @Test func readsSettingsFromBeforeBypassCouldMatchLoudness() throws {
        var old = Equaliser()
        old.left[3].gain = 4
        old.outputGain = -2
        var values = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(old)) as? [String: Any])
        values["bypassMatchesLoudness"] = nil
        let data = try JSONSerialization.data(withJSONObject: values)
        #expect(try JSONDecoder().decode(Equaliser.self, from: data) == old)
    }

    @Test func usbDevicesWithoutSerialNumbersKeepTheirSettingsOnAnotherPort() {
        let key = { (uid: String) in DeviceIdentity.key(for: uid) { $0 == 0x113000 || $0 == 0x1420_0000 } }
        #expect(key("AppleUSBAudioEngine:SMSL:SMSL USB AUDIO:113000:1") == "AppleUSBAudioEngine:SMSL:SMSL USB AUDIO::1")
        #expect(key("AppleUSBAudioEngine:SMSL:SMSL USB AUDIO:14200000:1") == "AppleUSBAudioEngine:SMSL:SMSL USB AUDIO::1")
        for other in ["AppleUSBAudioEngine:BLUE MICROPHONE:Blue Snowball:201306:1", "BuiltInSpeakerDevice"] {
            #expect(key(other) == other)
        }

        // Settings from before keys left out the port.
        var profiles = DeviceProfiles(defaults: nil)
        var profile = DeviceProfile()
        profile.equaliser.left[0].gain = 5
        profiles["AppleUSBAudioEngine:SMSL:SMSL USB AUDIO:113000:1"] = profile
        #expect(profiles.profile(for: "AppleUSBAudioEngine:SMSL:SMSL USB AUDIO::1") == profile)
        #expect(profiles.profile(for: "AppleUSBAudioEngine:SMSL:Another::1") == DeviceProfile())
    }

    @Test func unsavedChangesSurviveAnUnreadablePreset() throws {
        defer { cleanUp() }
        try withStore { store in
            store.switchDevice(to: "headphones")
            store.savePreset(as: "Bass")
            store.equaliser.left[0].gain = 7
            store.switchDevice(to: "speakers")
            #expect(!store.hasUnsavedChanges)
            let file = folder.appending(path: "Bass.json")
            let contents = try Data(contentsOf: file)
            try Data("{".utf8).write(to: file)
            store.switchDevice(to: "headphones")
            store.switchDevice(to: "speakers")
            try contents.write(to: file)
            store.switchDevice(to: "headphones")
            #expect(store.presetName == "Bass")
            #expect(store.hasUnsavedChanges)
            #expect(store.equaliser.left[0].gain == 7)
        }
    }

    @Test func presetsCanHaveAnyNumberOfBands() {
        defer { cleanUp() }
        withStore { store in
            for index in 0..<90 { store.addBand(Band(frequency: 100 + Double(index), gain: 1)) }
            store.savePreset(as: "Many")
            store.resetToDefault()
            store.loadPreset("Many")
            #expect(store.bands.count == 100)
        }
    }

    @Test func renamingAPresetKeepsItsDevices() {
        defer { cleanUp() }
        withStore { store in
            store.switchDevice(to: "headphones")
            #expect(store.addPreset() == "New Preset")
            #expect(store.addPreset() == "New Preset 2")
            store.switchDevice(to: "speakers")
            #expect(store.renamePreset("New Preset 2", to: "new preset") == nil)
            #expect(store.message != nil)
            #expect(store.renamePreset("New Preset 2", to: " ") == nil)
            #expect(store.renamePreset("New Preset 2", to: "Bass") == "Bass")
            #expect(store.renamePreset("Bass", to: "bass") == "bass")
            #expect(store.presetNames == ["bass", "New Preset"])
            store.switchDevice(to: "headphones")
            #expect(store.presetName == "bass")
        }
    }

    @Test func savingIgnoresCase() {
        defer { cleanUp() }
        withStore { store in
            store.savePreset(as: "Bass")
            store.savePreset(as: "bass")
            #expect(store.presetNames == ["Bass"])
            #expect(store.presetName == "Bass")
        }
    }

    @Test func importingReportsEveryProblem() async throws {
        defer { cleanUp() }
        let sources = folder.appending(path: "sources")
        try FileManager.default.createDirectory(at: sources, withIntermediateDirectories: true)
        let files = ["broken": "nothing", "partial": "Filter: ON PK Fc 100 Hz Gain 3 dB Q 1\nFilter: ON ZZ Fc 1 Hz"]
        for (name, text) in files {
            try text.write(to: sources.appending(path: "\(name).txt"), atomically: true, encoding: .utf8)
        }
        let store = EqualiserStore(deviceUID: "TimbreTests", defaults: nil, library: PresetLibrary(folder: folder))
        defer { store.shutDown() }
        var editorShown = 0
        store.showEditor = { editorShown += 1 }
        await store.importPresets(["broken", "partial"].map { sources.appending(path: "\($0).txt") })
        #expect(store.message?.text.contains("broken") == true)
        #expect(store.message?.text.contains("partial") == true)
        #expect(store.presetNames == ["partial"])
        #expect(editorShown == 1)
    }

    @Test func removingUnusedBandsKeepsTheSound() {
        var equaliser = Equaliser()
        equaliser.left[2].gain = 3
        equaliser.left[5].kind = .highPass
        equaliser.left[7].solo = true
        let before = Engine.response(of: equaliser, channel: 0, at: ResponseScale.curve, sampleRate: 48_000).decibels
        equaliser.removeUnusedBands()
        #expect(equaliser.left.map(\.frequency) == [125, 1_000, 4_000])
        let after = Engine.response(of: equaliser, channel: 0, at: ResponseScale.curve, sampleRate: 48_000).decibels
        #expect(before == after)

        var flat = Equaliser()
        flat.removeUnusedBands()
        #expect(flat.left.count == 1)
    }

    @Test func aBandUsedOnOneSideIsKept() {
        var equaliser = Equaliser()
        equaliser.right = equaliser.left
        equaliser.splitChannels = true
        equaliser.right[3].gain = 2
        equaliser.removeUnusedBands()
        #expect(equaliser.left.map(\.frequency) == [250])
        #expect(equaliser.right.map(\.gain) == [2])
    }
}

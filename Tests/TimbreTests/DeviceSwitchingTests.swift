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
            store.equaliser.bypass = true
            store.switchDevice(to: "speakers")
            #expect(store.equaliser.bypass)
        }
        withStore { store in
            store.switchDevice(to: "headphones")
            #expect(!store.equaliser.bypass)
        }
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

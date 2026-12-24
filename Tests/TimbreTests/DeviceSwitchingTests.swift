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
}

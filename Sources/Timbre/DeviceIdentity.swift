import Foundation
import IOKit

/// What a device's settings are saved under.
///
/// macOS identifies a USB device without a serial number by the port that it is connected to, for example
/// `AppleUSBAudioEngine:SMSL:SMSL USB AUDIO:113000:1`. Leaving that out keeps its settings when it moves to another port.
enum DeviceIdentity {
    static func key(for uid: String, isLocation: (UInt32) -> Bool = isUSBLocation) -> String {
        guard let parts = USBParts(uid), let location = UInt32(parts.serial, radix: 16), isLocation(location) else { return uid }
        return parts.withoutSerial
    }

    /// Whether the key could stand for this UID on some port, for settings saved under the whole UID by older versions.
    static func matches(key: String, olderKey uid: String) -> Bool {
        guard let parts = USBParts(uid), UInt32(parts.serial, radix: 16) != nil else { return false }
        return parts.withoutSerial == key
    }

    private static func isUSBLocation(_ location: UInt32) -> Bool {
        let matching = [
            kIOProviderClassKey: "IOUSBHostDevice", kIOPropertyMatchKey: ["locationID": location],
        ] as [String: Any]
        let service = IOServiceGetMatchingService(kIOMainPortDefault, matching as CFDictionary)
        defer { IOObjectRelease(service) }
        return service != IO_OBJECT_NULL
    }

    private struct USBParts {
        var beginning: Substring
        /// Or the location, without a serial number.
        var serial: Substring
        var end: Substring

        init?(_ uid: String) {
            // Only the names before the serial number can contain colons.
            guard uid.hasPrefix("AppleUSBAudioEngine:"), let last = uid.lastIndex(of: ":"),
                let previous = uid[..<last].lastIndex(of: ":")
            else { return nil }
            beginning = uid[...previous]
            serial = uid[uid.index(after: previous)..<last]
            end = uid[last...]
        }

        var withoutSerial: String { "\(beginning)\(end)" }
    }
}

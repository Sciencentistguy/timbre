import CEngine
import Foundation

struct EngineStatus: Codable, Equatable {
    enum State: String, Codable {
        case off, awaitingPermission, permissionDenied, noDevice, idle, flat, running, failed
    }

    var state = State.off
    var error: String?
    var deviceName: String?
    var deviceUID: String?
    var sampleRate = 0.0
}

struct ImportedPreset: Decodable {
    var settings: Equaliser
    var warnings: [String]
}

struct EngineError: LocalizedError {
    var errorDescription: String?
}

/// Filters the system's audio. Lasts as long as the app.
@MainActor
final class Engine {
    private let engine: OpaquePointer
    private let observer: Observer

    /// Receives calls from the engine's thread.
    private final class Observer: Sendable {
        let onChange: @MainActor @Sendable () -> Void

        init(onChange: @escaping @MainActor @Sendable () -> Void) { self.onChange = onChange }

        /// Written here, as a closure in the engine's initialiser would trap outside the main actor.
        static let notify: @convention(c) @Sendable (UnsafeMutableRawPointer?) -> Void = { context in
            let observer = Unmanaged<Observer>.fromOpaque(context!).takeUnretainedValue()
            Task { @MainActor in observer.onChange() }
        }
    }

    init(deviceUID: String?, onChange: @escaping @MainActor @Sendable () -> Void) {
        observer = Observer(onChange: onChange)
        engine = TimbreEngineCreate(deviceUID, Observer.notify, Unmanaged.passUnretained(observer).toOpaque())
    }

    /// Leaves the engine unusable.
    func shutDown() { TimbreEngineDestroy(engine) }

    func setEnabled(_ isEnabled: Bool) { TimbreEngineSetEnabled(engine, isEnabled) }
    func check() { TimbreEngineCheck(engine) }

    func configure(_ equaliser: Equaliser, for deviceUID: String) {
        let isValid = TimbreEngineConfigure(engine, deviceUID, Self.json(equaliser))
        assert(isValid, "The engine should understand its settings")
    }

    var status: EngineStatus {
        (try? Self.decode(EngineStatus.self, from: TimbreEngineCopyStatus(engine))) ?? EngineStatus()
    }

    func takeLevels() -> TimbreLevels { TimbreEngineTakeLevels(engine) }

    func spectrum(at frequencies: [Float], sampleRate: Double) -> [Float] {
        var levels = [Float](repeating: 0, count: frequencies.count)
        TimbreEngineReadSpectrum(engine, sampleRate, frequencies, &levels, frequencies.count)
        return levels
    }

    /// The gain in decibels at each frequency, and how many of them were taken off to prevent clipping.
    static func response(
        of equaliser: Equaliser, channel: Int, at frequencies: [Double], sampleRate: Double
    ) -> (decibels: [Double], headroom: Double) {
        var decibels = [Double](repeating: 0, count: frequencies.count)
        var headroom = 0.0
        _ = TimbreCalculateResponse(
            json(equaliser), channel, sampleRate, frequencies, &decibels, frequencies.count, &headroom)
        return (decibels, headroom)
    }

    static func importPreset(_ text: String) throws -> ImportedPreset {
        struct Failure: Decodable { var error: String }
        let data = take(TimbreImportPreset(text))
        if let failure = try? JSONDecoder().decode(Failure.self, from: data) {
            throw EngineError(errorDescription: failure.error)
        }
        return try JSONDecoder().decode(ImportedPreset.self, from: data)
    }

    static func exportPreset(_ equaliser: Equaliser) throws -> Data {
        guard let text = TimbreExportPreset(json(equaliser)) else {
            throw EngineError(errorDescription: "The preset could not be written.")
        }
        return take(text)
    }

    private static func json(_ equaliser: Equaliser) -> String {
        // Encoding only fails for infinities, which the interface does not allow.
        (try? JSONEncoder().encode(equaliser)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }

    private static func take(_ string: UnsafeMutablePointer<CChar>) -> Data {
        defer { TimbreStringFree(string) }
        return Data(String(cString: string).utf8)
    }

    private static func decode<Value: Decodable>(
        _ type: Value.Type, from string: UnsafeMutablePointer<CChar>
    ) throws -> Value {
        try JSONDecoder().decode(type, from: take(string))
    }
}

import AVFoundation
import CoreAudio

struct AudioOutput: Identifiable, Equatable {
    let id: AudioDeviceID
    let uid, name: String
    var channels = 2
    var ears = false
}

enum AudioHardware {
    private static let system = AudioObjectID(kAudioObjectSystemObject)

    static func address(_ selector: AudioObjectPropertySelector,
                        _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    }
    private static func text(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) -> String? {
        var place = address(selector), size = UInt32(MemoryLayout<CFString?>.size)
        var value: Unmanaged<CFString>?
        guard AudioObjectGetPropertyData(object, &place, 0, nil, &size, &value) == noErr else { return nil }
        return value?.takeRetainedValue() as String?
    }
    private static func number(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector,
                               _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> UInt32? {
        var place = address(selector, scope), size = UInt32(MemoryLayout<UInt32>.size), value = UInt32(0)
        return AudioObjectGetPropertyData(object, &place, 0, nil, &size, &value) == noErr ? value : nil
    }
    private static func channels(_ device: AudioDeviceID, _ side: AudioObjectPropertyScope) -> Int {
        var place = address(kAudioDevicePropertyStreamConfiguration, side), size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(device, &place, 0, nil, &size) == noErr, size > 0 else { return 0 }
        let raw = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { raw.deallocate() }
        guard AudioObjectGetPropertyData(device, &place, 0, nil, &size, raw) == noErr else { return 0 }
        return UnsafeMutableAudioBufferListPointer(raw.assumingMemoryBound(to: AudioBufferList.self))
            .reduce(0) { $0 + Int($1.mNumberChannels) }
    }
    private static func described(_ device: AudioDeviceID, _ side: AudioObjectPropertyScope) -> AudioOutput? {
        let count = channels(device, side)
        guard count > 0, number(device, kAudioDevicePropertyIsHidden) != 1,
              let uid = text(device, kAudioDevicePropertyDeviceUID), !uid.hasPrefix("CADefaultDeviceAggregate"),
              let name = text(device, kAudioObjectPropertyName) else { return nil }
        return AudioOutput(id: device, uid: uid, name: name, channels: count, ears: side == kAudioDevicePropertyScopeOutput && ears(device))
    }
    static func ears(_ device: AudioDeviceID) -> Bool {
        if number(device, kAudioDevicePropertyDataSource, kAudioDevicePropertyScopeOutput) == 0x6864_706E { return true }
        var place = address(kAudioDevicePropertyStreams, kAudioDevicePropertyScopeOutput), size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(device, &place, 0, nil, &size) == noErr, size > 0 else { return false }
        var ids = [AudioStreamID](repeating: 0, count: Int(size) / MemoryLayout<AudioStreamID>.size)
        guard AudioObjectGetPropertyData(device, &place, 0, nil, &size, &ids) == noErr else { return false }
        return ids.contains { number($0, kAudioStreamPropertyTerminalType) == kAudioStreamTerminalTypeHeadphones }
    }
    static func outputs() -> [AudioOutput] { list(kAudioDevicePropertyScopeOutput) }
    static func inputs() -> [AudioOutput] { list(kAudioDevicePropertyScopeInput) }
    private static func list(_ side: AudioObjectPropertyScope) -> [AudioOutput] {
        var place = address(kAudioHardwarePropertyDevices), size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(system, &place, 0, nil, &size) == noErr else { return [] }
        var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(system, &place, 0, nil, &size, &ids) == noErr else { return [] }
        return ids.prefix(Int(size) / MemoryLayout<AudioDeviceID>.size).compactMap { described($0, side) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
    @Sendable static func opens(_ device: AudioDeviceID) -> Bool {
        let process = Process()
        process.executableURL = studioHelper("Kernel/target/release/studio_output")
        process.arguments = ["\(device)"]
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return false }
        process.waitUntilExit()
        return process.terminationReason == .exit && process.terminationStatus == 0
    }
    static func standard() -> AudioDeviceID? { number(system, kAudioHardwarePropertyDefaultOutputDevice) }

    static func watch(_ changed: @escaping () -> Void) {
        for selector in [kAudioHardwarePropertyDevices, kAudioHardwarePropertyDefaultOutputDevice] {
            var place = address(selector)
            AudioObjectAddPropertyListenerBlock(system, &place, .main) { _, _ in changed() }
        }
    }
}

@MainActor final class AudioOutputs: ObservableObject {
    static let shared = AudioOutputs()
    nonisolated static let key = "studio.audioOutput", nameKey = "studio.audioOutputName"

    @Published private(set) var devices = [AudioOutput]()
    @Published private(set) var inputs = [AudioOutput]()
    @Published private(set) var standard = ""
    @Published private(set) var usual: AudioDeviceID?
    @Published private(set) var chosen: String
    @Published private(set) var refused = false
    var changed: (() -> Void)?
    var masterChanged: (() -> Void)?
    private let read: () -> (devices: [AudioOutput], standard: AudioDeviceID?)
    private let sources: () -> [AudioOutput]
    private let opens: @Sendable (AudioDeviceID) -> Bool
    private let patience: Double
    private var watching = false
    private var ready: AudioDeviceID?, trying: AudioDeviceID?, stuck: AudioDeviceID?
    private var attempt = 0

    init(read: @escaping () -> (devices: [AudioOutput], standard: AudioDeviceID?) = { (AudioHardware.outputs(), AudioHardware.standard()) },
         inputs: @escaping () -> [AudioOutput] = AudioHardware.inputs,
         opens: @escaping @Sendable (AudioDeviceID) -> Bool = AudioHardware.opens, patience: Double = 4) {
        self.read = read
        sources = inputs
        self.opens = opens
        self.patience = patience
        chosen = UserDefaults.standard.string(forKey: Self.key) ?? ""
    }

    var offered: [String] { [""] + devices.map(\.uid) + (missing == nil ? [] : [chosen]) }
    func called(_ uid: String) -> String {
        uid.isEmpty ? "System default" : devices.first { $0.uid == uid }?.name ?? missing ?? "Not connected"
    }
    private var found: AudioDeviceID? { chosen.isEmpty ? nil : devices.first { $0.uid == chosen }?.id }
    var wanted: AudioDeviceID? { found.flatMap { $0 == ready ? $0 : nil } }
    var playing: AudioOutput? {
        devices.first { $0.id == (wanted ?? usual) }
    }
    var missing: String? {
        guard !chosen.isEmpty, found == nil else { return nil }
        return UserDefaults.standard.string(forKey: Self.nameKey) ?? "The chosen output"
    }

    func watch() {
        guard !watching else { return }
        watching = true
        refresh()
        AudioHardware.watch { [weak self] in MainActor.assumeIsolated { self?.refresh() } }
    }
    func refresh() {
        let now = read(), before = wanted, master = playing
        if devices != now.devices { devices = now.devices }
        let heard = sources()
        if inputs != heard { inputs = heard }
        let name = now.devices.first { $0.id == now.standard }?.name ?? ""
        if usual != now.standard { usual = now.standard }
        if standard != name { standard = name }
        if wanted != before { changed?() }
        else if let master, master.id != playing?.id || master.ears != playing?.ears { masterChanged?() }
        test()
    }
    private func test() {
        guard let device = found else { stuck = nil; return }
        guard device != ready, device != trying, device != stuck else { return }
        attempt += 1
        let run = attempt, opens = opens
        trying = device
        Thread.detachNewThread { [weak self] in
            let good = opens(device)
            DispatchQueue.main.async { self?.settle(device, good, run) }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + patience) { [weak self] in self?.settle(device, false, run) }
    }
    private func settle(_ device: AudioDeviceID, _ good: Bool, _ run: Int) {
        guard run == attempt, trying == device else { return }
        trying = nil
        if good { ready = device } else { stuck = device }
        if refused == good { refused = !good }
        changed?()
    }
    func giveUp() {
        stuck = ready
        ready = nil
        refused = true
    }
    func choose(_ uid: String) {
        guard uid != chosen else { return }
        let saved = UserDefaults.standard
        chosen = uid
        refused = false
        ready = nil
        trying = nil
        stuck = nil
        if uid.isEmpty {
            for key in [Self.key, Self.nameKey] { saved.removeObject(forKey: key) }
        } else {
            saved.set(uid, forKey: Self.key)
            if let name = devices.first(where: { $0.uid == uid })?.name { saved.set(name, forKey: Self.nameKey) }
        }
        if uid.isEmpty { changed?() } else { watch(); test() }
    }

    func route(_ engine: AVAudioEngine) -> AudioDeviceID? {
        guard !chosen.isEmpty else { return nil }
        watch()
        guard let wanted else { return nil }
        do {
            try engine.outputNode.auAudioUnit.setDeviceID(wanted)
            if refused { refused = false }
        } catch { giveUp(); return nil }
        return wanted
    }
}

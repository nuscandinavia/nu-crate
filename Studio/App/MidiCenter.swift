import AppKit
import CoreMIDI
import Foundation

struct MidiAct {
    var time: UInt64, value: Double, command: UInt16, deck: UInt8, gesture: UInt8

    static let press: UInt8 = 0, release: UInt8 = 1, value: UInt8 = 2, step: UInt8 = 3, scratch: UInt8 = 4, bend: UInt8 = 5, search: UInt8 = 6
}

@_silgen_name("nu_midi_open")
private func midiOpen(_ builtin: UnsafePointer<UInt8>?, _ builtinCount: Int, _ user: UnsafePointer<UInt8>?, _ userCount: Int,
                      _ wake: @convention(c) (UnsafeMutableRawPointer?) -> Void,
                      _ value: @convention(c) (UnsafeMutableRawPointer?, UInt16, UInt8) -> Double, _ context: UnsafeMutableRawPointer?)
@_silgen_name("nu_midi_power")
private func midiPower(_ on: Bool)
@_silgen_name("nu_midi_drain")
private func midiDrain(_ active: UInt8, _ decks: UInt8, _ acts: UnsafeMutablePointer<UnsafePointer<MidiAct>?>, _ count: UnsafeMutablePointer<Int>) -> UInt32
@_silgen_name("nu_midi_lights")
private func midiLights(_ active: UInt8, _ decks: UInt8)
@_silgen_name("nu_midi_inject")
private func midiInject(_ uid: Int32, _ time: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int) -> Bool
@_silgen_name("nu_midi_ask")
private func midiAsk(_ ask: UnsafePointer<UInt8>?, _ count: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?

@MainActor final class MidiCenter: ObservableObject {
    static let shared = MidiCenter()
    nonisolated static let key = "studio.midi", chosenKey = "studio.midi.mappings", offKey = "studio.midi.off", metKey = "studio.midi.met", usedKey = "studio.midi.used", wheelKey = "studio.midi.wheels"
    static let gap = 0.008

    struct Device: Decodable, Identifiable, Equatable {
        let uid: Int32, name: String
        let mapping, suggest: String?
        var id: Int32 { uid }
    }
    struct Mapping: Decodable, Identifiable, Equatable {
        let id, name, about, from: String
        let builtin, own: Bool
    }
    struct Wheel: Codable, Equatable {
        var on: String?, turn: Double?
        var feel = 1
    }
    struct Control: Decodable, Equatable {
        let on, text, command, label, kind, steps: String
        let layer: String?
        let invert, takeover: Bool
        let speed: Double
        enum CodingKeys: String, CodingKey { case on, text, command = "do", label, kind = "as", steps, layer, invert, takeover, speed }
    }
    struct Page: Decodable, Equatable { let id, name, about, from: String; let builtin, own: Bool; let stray, unknown: Int; let controls: [Control] }
    struct Command: Decodable, Identifiable, Equatable {
        let name, label, group, shape: String
        let deck: Bool
        var id: String { name }
    }
    struct Learning: Decodable, Equatable {
        struct Goal: Decodable, Equatable { let id, command: String; let layer: String? }
        let stage: String
        let clash: [String]?
        let goal: Goal?
        enum CodingKeys: String, CodingKey { case stage, clash, goal = "for" }
        static let off = Learning(stage: "off", clash: nil, goal: nil)
        var on: Bool { stage != "off" }
    }
    struct Last: Decodable, Equatable {
        var text, label, command: String?
        var value: Int?
        var waiting: Bool?
    }
    private struct Devices: Decodable { let devices: [Device]; let trouble, fresh: Bool }
    private struct Mappings: Decodable { let mappings: [Mapping]; let notes: [String]; let undo: Bool }
    private struct Made: Decodable { let id: String?, error: String?, unknown: Int? }
    private struct Used: Decodable { let uid: Int32, mapping: String }
    private struct Measured: Decodable { let on: String?, turn: Double? }

    @Published private(set) var on = false
    @Published private(set) var trouble = false
    @Published private(set) var devices: [Device] = []
    @Published private(set) var mappings: [Mapping] = []
    @Published private(set) var undoable = false
    @Published private(set) var learning = Learning.off
    @Published private(set) var last = Last()
    @Published private(set) var revision = 0
    @Published private(set) var measuring: Device?
    @Published private(set) var measureNote = ""
    @Published private(set) var used: Set<String> = []
    @Published var note = ""

    private(set) weak var lib: Library?
    private(set) var commands: [Command] = []
    private(set) var hands: MidiCommands?
    private var opened = false, settled = false
    private var source: CFRunLoopSource?
    private var later: Timer?, lamps: Timer?, showing: Timer?
    private var streamed = 0.0
    private var awake: NSObjectProtocol?
    private var watchers = 0
    var onActs: ((UnsafeBufferPointer<MidiAct>) -> Void)?

    private let store = UserDefaults.standard
    var enabled: Bool { store.object(forKey: Self.key) as? Bool ?? true }
    private var chosen: [String: String] { store.dictionary(forKey: Self.chosenKey) as? [String: String] ?? [:] }
    private var off: Set<String> { Set(store.stringArray(forKey: Self.offKey) ?? []) }

    func start(_ lib: Library) {
        open(lib)
        if enabled { power(true) }
    }

    func open(_ lib: Library, builtin: URL = studioURL("Controllers")) {
        if opened, self.lib === lib { return }
        if on { power(false) }
        self.lib = lib
        opened = true
        used = Set(store.stringArray(forKey: Self.usedKey) ?? [])
        if source == nil {
            var context = CFRunLoopSourceContext()
            context.perform = { _ in MainActor.assumeIsolated { MidiCenter.shared.woken() } }
            source = CFRunLoopSourceCreate(nil, 0, &context)
            CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        }
        let own = Array(lib.data.appendingPathComponent("controllers").path.utf8), given = Array(builtin.path.utf8)
        midiOpen(given, given.count, own, own.count, { line in
            guard let line else { return }
            CFRunLoopSourceSignal(Unmanaged<CFRunLoopSource>.fromOpaque(line).takeUnretainedValue())
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }, { _, command, deck in
            MainActor.assumeIsolated { MidiCenter.shared.hands?.value(Int(command), Int(deck)) ?? .nan }
        }, source.map { Unmanaged.passUnretained($0).toOpaque() })
        commands = ask(["ask": "commands"], as: [Command].self) ?? []
        hands = MidiCommands(lib, commands.map(\.name))
        list()
    }

    func setEnabled(_ next: Bool) {
        store.set(next, forKey: Self.key)
        power(next)
    }

    private func power(_ next: Bool) {
        guard opened, next != on else { return }
        on = next
        settled = false
        learning = .off
        measuring = nil
        midiPower(next)
        if !next {
            drain()
            hands?.quiet()
            devices = []
            trouble = false
            lights()
        }
    }

    private func woken() {
        let now = ProcessInfo.processInfo.systemUptime
        guard now - streamed < Self.gap else { return drain() }
        wait(Self.gap - (now - streamed))
    }

    private func wait(_ seconds: Double) {
        guard later == nil else { return }
        let timer = Timer(timeInterval: max(0.001, seconds), repeats: false) { _ in
            MainActor.assumeIsolated {
                MidiCenter.shared.later = nil
                MidiCenter.shared.drain()
            }
        }
        later = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func drain() {
        guard let lib else { return }
        var acts: UnsafePointer<MidiAct>?, count = 0
        let flags = midiDrain(UInt8(lib.active), UInt8(lib.count), &acts, &count)
        if count > 0 {
            let list = UnsafeBufferPointer(start: acts, count: count)
            hands?.run(list)
            onActs?(list)
            if list.contains(where: { $0.gesture >= MidiAct.value && $0.gesture != MidiAct.scratch && $0.gesture != MidiAct.bend }) { streamed = ProcessInfo.processInfo.systemUptime }
            if lamps != nil, list.contains(where: { $0.gesture < MidiAct.value }) { shine() }
        }
        if flags & 1 != 0 { wait(0.002) }
        if flags & 2 != 0 { refresh() }
        if flags & 4 != 0 { learned() }
        if flags & 8 != 0, watchers > 0 { showLast() }
        if flags & 32 != 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in self?.keep() } }
    }

    private func refresh() {
        guard on, let found = ask(["ask": "devices"], as: Devices.self) else { return }
        trouble = found.trouble
        if found.fresh { list() }
        let before = Set(devices.map(\.name)), off = off, chosen = chosen
        let known = Set(mappings.map(\.id))
        let wanted = found.devices.compactMap { device -> [String: Any]? in
            guard !off.contains(device.name), let id = chosen[device.name].flatMap({ known.contains($0) ? $0 : nil }) ?? device.suggest else { return nil }
            var row: [String: Any] = ["uid": Int(device.uid), "mapping": id]
            let wheel = wheels[device.name] ?? Wheel()
            row["on"] = wheel.on
            row["turn"] = wheel.turn
            row["feel"] = wheel.feel
            return row
        }
        if let measuring, !found.devices.contains(measuring) { self.measuring = nil }
        tell(["ask": "connect", "devices": wanted])
        devices = ask(["ask": "devices"], as: Devices.self)?.devices ?? []
        greet(devices.filter { !before.contains($0.name) })
        settled = true
        lights()
        drain()
    }

    private func greet(_ fresh: [Device]) {
        guard let lib, lib.panel == nil, lib.message.isEmpty else { return }
        var met = store.stringArray(forKey: Self.metKey) ?? []
        let disabled = off
        guard let device = fresh.first(where: { !disabled.contains($0.name) && !met.contains($0.name) && ($0.mapping != nil || settled) }) else { return }
        met.append(device.name)
        store.set(met, forKey: Self.metKey)
        lib.hint(device.mapping == nil ? "\(device.name) is connected. Set it up in Settings › Controls › Controllers." : "\(device.name) is ready.")
    }

    private func lights() {
        let wanted = on && devices.contains { $0.mapping != nil }
        guard wanted != (lamps != nil) else { return }
        lamps?.invalidate()
        lamps = nil
        if let awake { ProcessInfo.processInfo.endActivity(awake) }
        awake = nil
        guard wanted else { return }
        awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiatedAllowingIdleSystemSleep, .latencyCritical], reason: "A MIDI controller is connected")
        let timer = Timer(timeInterval: 0.05, repeats: true) { _ in MainActor.assumeIsolated { MidiCenter.shared.shine() } }
        timer.tolerance = 0.02
        lamps = timer
        RunLoop.main.add(timer, forMode: .common)
    }
    private func shine() {
        if let lib { midiLights(UInt8(lib.active), UInt8(lib.count)) }
    }

    private func keep() {
        guard let list = ask(["ask": "used"], as: [Used].self) else { return }
        for one in list {
            guard let device = devices.first(where: { $0.uid == one.uid }) else { continue }
            tell(["ask": "keep", "id": one.mapping, "name": device.name])
            if !used.contains(one.mapping) {
                used.insert(one.mapping)
                store.set(used.sorted(), forKey: Self.usedKey)
            }
        }
    }

    private var wheels: [String: Wheel] {
        get { store.data(forKey: Self.wheelKey).flatMap { try? JSONDecoder().decode([String: Wheel].self, from: $0) } ?? [:] }
        set { store.set(try? JSONEncoder().encode(newValue), forKey: Self.wheelKey) }
    }
    func wheel(for device: Device) -> Wheel { wheels[device.name] ?? Wheel() }
    func feel(_ feel: Int, for device: Device) {
        var all = wheels
        all[device.name, default: Wheel()].feel = feel
        wheels = all
        refresh()
        revision += 1
    }
    func measure(_ device: Device) {
        stopLearning()
        measureNote = ""
        if ask(["ask": "measure", "uid": Int(device.uid)], as: Made.self)?.error == nil { measuring = device }
    }
    func measured(_ keep: Bool) {
        guard let device = measuring else { return }
        measuring = nil
        let found = ask(["ask": "measured"], as: Measured.self)
        guard keep else { return }
        guard let on = found?.on, let turn = found?.turn else { return measureNote = "The wheel did not move. Try again." }
        var all = wheels
        all[device.name, default: Wheel()].on = on
        all[device.name, default: Wheel()].turn = turn
        wheels = all
        refresh()
        revision += 1
    }

    func use(_ mapping: String, for device: Device) {
        var all = chosen
        all[device.name] = mapping
        store.set(all, forKey: Self.chosenKey)
        switchDevice(device, true)
    }
    func switchDevice(_ device: Device, _ on: Bool) {
        var names = off
        if on { names.remove(device.name) } else { names.insert(device.name) }
        store.set(names.sorted(), forKey: Self.offKey)
        refresh()
    }
    func mapping(for device: Device) -> String? { device.mapping ?? chosen[device.name].flatMap { id in mappings.contains { $0.id == id } ? id : nil } ?? device.suggest }

    func watch(_ watching: Bool) {
        watchers += watching ? 1 : -1
        if watchers == 0 {
            stopLearning()
            measured(false)
        } else { showLast() }
    }
    private func showLast() {
        guard showing == nil else { return }
        read()
        let timer = Timer(timeInterval: 0.08, repeats: false) { _ in
            MainActor.assumeIsolated {
                MidiCenter.shared.showing = nil
                MidiCenter.shared.read()
            }
        }
        showing = timer
        RunLoop.main.add(timer, forMode: .common)
    }
    private func read() {
        let next = ask(["ask": "last"], as: Last.self) ?? Last()
        if next != last { last = next }
    }

    func page(_ id: String) -> Page? { ask(["ask": "mapping", "id": id], as: Page.self) }

    func learn(_ command: String, layer: String?, in mapping: String) {
        measured(false)
        var words: [String: Any] = ["ask": "learn", "id": mapping, "command": command]
        words["layer"] = layer
        learning = ask(words, as: Learning.self) ?? .off
        drain()
    }
    private func learned() {
        let next = ask(["ask": "learning"], as: Learning.self) ?? .off
        if next.stage == "found" { bind() } else if next != learning { learning = next }
    }
    func bind() {
        learning = .off
        change(["ask": "bind"])
    }
    func stopLearning() {
        guard learning.on else { return }
        tell(["ask": "stop"])
        learning = .off
    }
    func unbind(_ command: String, layer: String?, in mapping: String) {
        var words: [String: Any] = ["ask": "unbind", "id": mapping, "command": command]
        words["layer"] = layer
        change(words)
    }
    func tune(_ control: Control, in mapping: String, _ field: String, _ value: Any) {
        var words: [String: Any] = ["ask": "tune", "id": mapping, "command": control.command, field: value]
        words["layer"] = control.layer
        change(words)
    }
    func reset(_ mapping: String) { change(["ask": "reset", "id": mapping]) }
    func undo() { change(["ask": "undo"]) }
    func create(_ name: String, match: String? = nil) -> String? {
        var words: [String: Any] = ["ask": "create", "name": name]
        words["match"] = match
        return change(words)
    }
    func bring(_ file: URL) -> String? { change(["ask": "import", "path": file.path]) }
    func export(_ mapping: String, to file: URL) { change(["ask": "export", "id": mapping, "path": file.path]) }

    @discardableResult private func change(_ words: [String: Any]) -> String? {
        note = ""
        let made = ask(words, as: Made.self)
        list()
        if let error = made?.error { note = error }
        else if let left = made?.unknown, left > 0 { note = "\(left) functions that NU CRATE does not have were left out." }
        if on { refresh() }
        return made?.id
    }
    private func list() {
        guard let found = ask(["ask": "mappings"], as: Mappings.self) else { return }
        mappings = found.mappings
        undoable = found.undo
        if !found.notes.isEmpty { note = found.notes.joined(separator: " ") }
        revision += 1
    }

    @discardableResult func inject(_ uid: Int32, _ bytes: [UInt8], at time: UInt64 = 0) -> Bool { midiInject(uid, time, bytes, bytes.count) }

    #if STUDIO_PLAYER_TESTS
    func lend(_ rekordbox: URL?, _ djay: URL?) {
        var words: [String: Any] = ["ask": "stores"]
        words["rekordbox"] = rekordbox?.path
        words["djay"] = djay?.path
        tell(words)
        if on { refresh() }
    }
    #endif

    private func tell(_ words: [String: Any]) { _ = ask(words, as: Made.self) }
    private func ask<Reply: Decodable>(_ words: [String: Any], as: Reply.Type) -> Reply? {
        guard let bytes = try? JSONSerialization.data(withJSONObject: words) else { return nil }
        var size = 0
        guard let reply = bytes.withUnsafeBytes({ midiAsk($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }), size > 0 else { return nil }
        return try? JSONDecoder().decode(Reply.self, from: Data(bytes: reply, count: size))
    }
}

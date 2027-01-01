import AppKit
import CoreMIDI
import SwiftUI
import StudioKit

@_silgen_name("nu_studio_midi_guest") private func midiGuest(_ source: UInt32, _ target: UInt32, _ stays: Bool)
private func hide(_ end: MIDIEndpointRef, _ name: String) {
    MIDIObjectSetIntegerProperty(end, kMIDIPropertyPrivate, 1)
    MIDIObjectSetStringProperty(end, kMIDIPropertyName, name as CFString)
}

final class Gear: @unchecked Sendable {
    private var client = MIDIClientRef(), source = MIDIEndpointRef(), target = MIDIEndpointRef()
    private let lock = NSLock()
    private var heard = [UInt8]()

    init?(_ name: String) {
        guard MIDIClientCreateWithBlock("NU CRATE bench" as CFString, &client, nil) == 0, MIDISourceCreate(client, "NU CRATE test" as CFString, &source) == 0 else { return nil }
        hide(source, name)
        MIDIDestinationCreateWithBlock(client, "NU CRATE test" as CFString, &target) { [weak self] list, _ in
            guard let self else { return }
            lock.lock()
            defer { lock.unlock() }
            for packet in list.unsafeSequence() { heard += packet.bytes() }
        }
        hide(target, name)
        midiGuest(source, target, true)
    }
    func play(_ bytes: [UInt8]) {
        var list = MIDIPacketList()
        withUnsafeMutablePointer(to: &list) { list in
            let first = MIDIPacketListInit(list)
            _ = MIDIPacketListAdd(list, 260, first, 0, bytes.count, bytes)
            MIDIReceived(source, list)
        }
    }
    var lit: [UInt8] { lock.lock(); defer { lock.unlock() }; return heard }
    func remove() {
        midiGuest(source, 0, false)
        MIDIEndpointDispose(source)
        MIDIEndpointDispose(target)
        MIDIClientDispose(client)
    }
}

final class Flag: @unchecked Sendable {
    private let lock = NSLock()
    private var held = 0.0
    var value: Double { lock.withLock { held } }
    func set(_ next: Double) { lock.withLock { held = next } }
}

func burned() -> Double { Double(clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)) / 1e9 }
func since(_ time: UInt64) -> Double {
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    let now = mach_absolute_time()
    return now < time ? 0 : Double(now - time) * Double(base.numer) / Double(base.denom) / 1e6
}

@MainActor func says(_ stand: Stand, _ words: String) -> Bool {
    func walk(_ e: Any, _ depth: Int) -> Bool {
        guard depth < 80, let o = e as? NSObject else { return false }
        for name in ["accessibilityValue", "accessibilityLabel"] {
            let s = NSSelectorFromString(name)
            if o.responds(to: s), let text = o.perform(s)?.takeUnretainedValue() as? String, [words, words.capitals].contains(text) { return true }
        }
        let s = NSSelectorFromString("accessibilityChildren")
        guard o.responds(to: s), let children = o.perform(s)?.takeUnretainedValue() as? [Any] else { return false }
        return children.contains { walk($0, depth + 1) }
    }
    return walk(stand.rig.root, 0)
}

func shelves(_ f: Fixture) throws -> (builtin: URL, djay: URL) {
    let builtin = f.folder.appendingPathComponent("built-in"), djay = f.folder.appendingPathComponent("djay")
    try FileManager.default.createDirectory(at: djay, withIntermediateDirectories: true)
    try FileManager.default.copyItem(at: studioURL("Controllers").resolvingSymlinksInPath(), to: builtin)
    var rows = [String]()
    func row(_ on: String, _ to: String, _ more: String = "") { rows.append(#"{"on": "\#(on)", "do": "\#(to)"\#(more)}"#) }
    for d in 1...2 {
        for (note, name) in [(11, "play"), (12, "cue"), (54, "jog.touch"), (16, "loop.beats.4"), (81, "loop.half"), (83, "loop.double"), (77, "loop"), (88, "sync"), (84, "quantize")] { row("note \(d) \(note)", "\(name).\(d)") }
        for (cc, name) in [(0, "tempo"), (19, "fader"), (7, "high"), (11, "mid"), (15, "low"), (4, "trim")] { row("cc \(d) \(cc)+\(cc + 32)", "\(name).\(d)") }
        row("cc \(d) 34", "jog.\(d)", #", "steps": "offset", "turn": 720"#)
        for (n, letter) in "abcdefgh".enumerated() { row("note \(6 + d * 2) \(n)", "hotcue.\(letter).\(d)"); row("note \(7 + d * 2) \(n)", "hotcue.clear.\(letter).\(d)") }
        row("cc 7 \(22 + d)+\(54 + d)", "filter.\(d)")
        row("note 7 \(69 + d)", "load.\(d)")
    }
    row("cc 7 31+63", "crossfader")
    row("cc 7 64", "browse", #", "steps": "twos""#)
    row("note 1 63", "layer.shift")
    row("note 3 58", "bend.faster.3")
    row("note 4 21", "slip.reverse.4")
    row("note 4 54", "jog.touch.4")
    let text = #"{"schema": 1, "name": "Pioneer DDJ-400", "about": "For the bench.", "match": ["DDJ-400"], "controls": ["# + rows.joined(separator: ",") + "]}"
    try Data(text.utf8).write(to: builtin.appendingPathComponent("ddj-400.json"))

    let index: [[String: Any]] = [["name": "Bench Wheel", "endpointNames": ["BENCH WHEEL"], "USBIDs": [1]]]
    try PropertyListSerialization.data(fromPropertyList: index, format: .binary, options: 0).write(to: djay.appendingPathComponent("index.plist"))
    func control(_ path: String, _ kind: Int, _ number: Int, _ more: [String: Any] = [:]) -> [String: Any] {
        ["keyPath": path, "midiMessageType": kind, "midiChannel": 0, "midiData": number].merging(more) { $1 }
    }
    let profile: [String: Any] = ["endpointName": ["BENCH WHEEL"], "controls": [
        control("turntable1.playPause", 1, 1), control("turntable1.cuePositionOrJumpConsideringPlayState1", 1, 2), control("turntable1.scratchingMode", 1, 3),
        control("turntable1.scratchingMove", 3, 4, ["controlType": "rotary-64", "rotarySensitivity": 20.0]), control("mixer.lineVolume1", 3, 5), control("turntable1.key", 1, 6),
        control("turntable1.somethingElse", 1, 7), control("sampler.play", 1, 8), control("application.modifier", 1, 9), control("turntable1.gotoZero", 1, 2, ["modifier": true]),
    ]]
    try PropertyListSerialization.data(fromPropertyList: profile, format: .xml, options: 0).write(to: djay.appendingPathComponent("Bench Wheel.djayMidiMapping"))
    return (builtin, djay)
}

@main struct Controllers {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!, f = try Fixture(60), lib = try f.library(), center = MidiCenter.shared
        lib.setCount(2)
        lib.choose("all")
        let one = lib.units[0], two = lib.units[1]
        let name = "DDJ-400 bench \(getpid())", other = "Bench box \(getpid())"

        saved.set(false, forKey: MidiCenter.key)
        if CommandLine.arguments.contains("labels") {
            center.open(lib, builtin: studioURL("Controllers"))
            let picture = MidiPicture(commands: center.commands, controls: [], moved: nil, learning: false, pick: .constant(MidiPick(name: "keylock")))
            let desk = Stand(picture.padding(20).background(.black), NSSize(width: 690, height: 310))
            f.check("Master tempo is labeled by deck", desk.find("Master tempo, deck 1") != nil && !center.on)
            let frames = ["Master", "Master tempo", "Quantize"].compactMap { (desk.find($0 + ", deck 1") as? NSAccessibilityElementProtocol)?.accessibilityFrame() }
            f.check("Master tempo has room between the other controls", frames.count == 3 && frames[0].maxX < frames[1].minX && frames[1].width >= 92 && frames[1].maxX < frames[2].minX)
            desk.shot(out, "labels")
            f.finish()
        }
        let shelves = try shelves(f)
        center.open(lib, builtin: shelves.builtin)
        center.lend(nil, shelves.djay)
        center.start(lib)
        f.wait(0.3) { false }
        f.check("off opens nothing", !center.on && center.devices.isEmpty && center.mappings.count == 30, "\(center.mappings)")
        f.check("every command has a hand", center.commands.allSatisfy { center.hands!.connected($0.name) },
                center.commands.filter { !center.hands!.connected($0.name) }.map(\.name).joined(separator: " "))
        func ask(_ name: String, _ gesture: UInt8, _ value: Double = 1, deck: UInt8 = 1) {
            let command = UInt16(center.commands.firstIndex { $0.name == name }!)
            [MidiAct(time: 0, value: value, command: command, deck: deck, gesture: gesture)].withUnsafeBufferPointer(center.hands!.run)
        }
        func read(_ name: String, deck: Int = 1) -> Double { center.hands!.value(center.commands.firstIndex { $0.name == name }!, deck) }
        ask("headphone.toggle", MidiAct.press)
        f.check("headphone cue from a controller", Headphones.shared.cued == [1] && read("headphone.toggle") == 1 && read("headphone.toggle", deck: 2) == 0)
        ask("headphone.toggle", MidiAct.press)
        ask("headphone.mix", MidiAct.value, 0.2)
        ask("headphone.level", MidiAct.value, 0.3)
        f.check("headphone mix and level", Headphones.shared.cued.isEmpty && read("headphone.mix") == 0.2 && read("headphone.level") == 0.3)
        let unit = Effects.shared.unit(2)!
        ask("effect.kind", MidiAct.step, -1, deck: 2)
        f.check("effect type goes round", unit.kind == .gate)
        ask("effect.kind", MidiAct.step, 1, deck: 2)
        ask("effect.beats", MidiAct.step, -20, deck: 2)
        f.check("effect length stops at the end", unit.kind == .echo && unit.beats == 0.125)
        ask("effect.beats", MidiAct.step, 3, deck: 2)
        ask("effect.amount", MidiAct.value, 0.7, deck: 2)
        ask("effect.toggle", MidiAct.press, deck: 2)
        f.check("effect on and amount", unit.on && unit.beats == 1 && read("effect.toggle", deck: 2) == 1 && read("effect.amount", deck: 2) == 0.7)
        ask("effect.toggle", MidiAct.press, deck: 2)
        f.check("effect off, not recording", !unit.on && read("record.toggle") == 0)
        var start = now()
        center.setEnabled(true)
        print(String(format: "turning on holds the main thread for %.2f ms", Double(now() - start) / 1e6))
        f.wait(0.5) { false }
        f.check("on without a controller", center.on && !center.trouble && !center.devices.contains { $0.name == name })
        var used = burned()
        f.wait(3) { false }
        let quietOn = burned() - used
        center.setEnabled(false)
        f.wait(0.3) { false }
        used = burned()
        f.wait(3) { false }
        print(String(format: "3 s idle: %.1f ms CPU on, %.1f ms CPU off", quietOn * 1000, (burned() - used) * 1000))
        center.setEnabled(true)
        f.wait(0.3) { false }

        guard var gear = Gear(name) else { f.check("virtual ports", false); f.finish() }
        f.wait { center.devices.contains { $0.name == name && $0.mapping == "ddj-400" } }
        f.check("a known controller works at once", center.devices.first { $0.name == name }?.mapping == "ddj-400", "\(center.devices)")
        f.check("one quiet hint", lib.message == "\(name) is ready.", lib.message)
        f.wait(0.3) { false }

        lib.load("1000", to: 1)
        lib.load("1001", to: 2)
        f.wait(10) { one.waveReady && two.waveReady }
        lib.setCount(2)
        func send(_ bytes: [UInt8], _ seconds: Double = 1, until done: @escaping () -> Bool) -> Bool {
            gear.play(bytes)
            f.wait(seconds, done)
            return done()
        }
        func rest(_ seconds: Double = 0.06) { f.wait(seconds) { false } }
        func near(_ a: Double, _ b: Double, _ by: Double = 0.02) -> Bool { abs(a - b) <= by }

        f.check("play", send([0x90, 11, 127, 0x90, 11, 0]) { one.playing } && !two.playing)
        f.check("play again pauses", send([0x90, 11, 127, 0x90, 11, 0]) { !one.playing })
        one.seek(10)
        f.check("cue sets where it is", send([0x90, 12, 127, 0x90, 12, 0]) { near(one.position, 10, 0.3) && !one.playing })
        f.check("cue plays while held", send([0x90, 12, 127]) { one.playing } && one.held == "Cue")
        f.check("and returns", send([0x90, 12, 0]) { !one.playing } && one.held == nil)
        one.seek(20)
        f.check("an empty pad sets a cue", send([0x97, 0, 127, 0x97, 0, 0]) { one.hot["A"] != nil } && near(one.hot["A"] ?? 0, 20, 0.3), "\(one.hot)")
        one.seek(2)
        f.check("a set pad plays while held", send([0x97, 0, 127]) { one.playing } && one.held == "A")
        f.check("and lets go", send([0x97, 0, 0]) { !one.playing } && near(one.position, 20, 0.3))
        f.check("shift with a pad clears", send([0x98, 0, 127, 0x98, 0, 0]) { one.hot["A"] == nil })
        f.check("loop 4 beats", send([0x90, 16, 127, 0x90, 16, 0]) { one.loopRange != nil } && one.loopBeats == 4)
        f.check("loop half", send([0x90, 81, 127, 0x90, 81, 0]) { one.loopBeats == 2 })
        f.check("loop double", send([0x90, 83, 127, 0x90, 83, 0]) { one.loopBeats == 4 })
        f.check("loop off", send([0x90, 77, 127, 0x90, 77, 0]) { one.loopRange == nil })
        let linked = two.syncOn
        f.check("sync, deck 2", send([0x91, 88, 127, 0x91, 88, 0]) { two.syncOn != linked })
        f.check("sync back", send([0x91, 88, 127, 0x91, 88, 0]) { two.syncOn == linked })
        if two.syncOn { two.toggleSync() }

        saved.set(false, forKey: Deck.tempoSnapKey)
        f.check("a tempo fader away from the value waits", !send([0xb0, 0, 100, 0xb0, 32, 0], 0.1) { one.rate != 1 })
        rest()
        f.check("and shows that it waits", { center.watch(true); rest(0.15); defer { center.watch(false) }; return center.last.waiting == true }(), "\(center.last)")
        f.check("tempo to the middle", !send([0xb0, 0, 64, 0xb0, 32, 0], 0.1) { one.rate != 1 })
        rest()
        f.check("tempo to the end", send([0xb0, 0, 127, 0xb0, 32, 127]) { near(one.rate, 1.1, 1e-6) }, "\(one.rate)")
        saved.set(true, forKey: Deck.tempoSnapKey)
        rest()
        f.check("tempo snaps to a whole BPM", send([0xb0, 0, 100, 0xb0, 32, 3]) { near(one.rate * 120, (one.rate * 120).rounded(), 1e-6) && near(one.rate, 1.056, 0.005) }, "\(one.rate)")
        rest()
        f.check("and keeps following", send([0xb0, 0, 101, 0xb0, 32, 3, 0xb0, 0, 110, 0xb0, 32, 0]) { near(one.rate, 1.071, 0.006) }, "\(one.rate)")
        rest()
        gear.play([0xb0, 0, 64, 0xb0, 32, 0])
        f.wait(1) { one.rate == 1 }
        f.check("the middle is exact", one.rate == 1, "\(one.rate)")

        func sweep(_ status: UInt8, _ high: UInt8, _ to: UInt8) {
            for step in stride(from: 0, through: 127, by: 4) { gear.play([status, high, UInt8(step), status, high + 32, 0]) }
            gear.play([status, high, 127, status, high + 32, 127])
            for step in stride(from: 124, through: Int(to), by: -4) { gear.play([status, high, UInt8(step), status, high + 32, 0]) }
            gear.play([status, high, to, status, high + 32, to == 127 ? 127 : 0])
            rest(0.12)
        }
        sweep(0xb0, 19, 0)
        f.check("channel fader down", one.volume == 0, "\(one.volume)")
        sweep(0xb0, 19, 127)
        f.check("channel fader up", one.volume == 1, "\(one.volume)")
        sweep(0xb0, 7, 0)
        f.check("high to the bottom", one.eq.high == -24, "\(one.eq)")
        sweep(0xb0, 11, 127)
        f.check("mid to the top", one.eq.mid == 6, "\(one.eq)")
        sweep(0xb0, 15, 64)
        f.check("low in the middle", one.eq.low == 0 && one.eq.high == -24, "\(one.eq)")
        sweep(0xb0, 4, 127)
        f.check("trim", one.trim == 12, "\(one.trim)")
        sweep(0xb6, 23, 0)
        f.check("filter, deck 1", one.filter == -1 && two.filter == 0, "\(one.filter)")
        sweep(0xb6, 31, 127)
        f.check("crossfader", lib.current.crossfader == 1, "\(lib.current.crossfader)")
        one.resetMixer(); one.volume = 1; lib.current.setCrossfader(0)

        one.seek(30)
        rest(0.1)
        let before = one.position
        f.check("a touched jog moves a paused deck", send([0x90, 54, 127] + (0..<36).flatMap { _ in [0xb0, 34, 74] as [UInt8] }) { near(one.position - before, 0.9, 0.05) }, "\(one.position - before)")
        one.player?.setMeter(true)
        var peak: Float = 0
        for _ in 0..<60 {
            gear.play([0xb0, 34, 67])
            f.wait(0.005) { false }
            peak = max(peak, one.player?.reading.left.peak ?? 0)
        }
        f.check("and sounds under the hand", one.gripped && !one.playing && peak > 0.01, "\(peak)")
        gear.play([0x90, 54, 0])
        f.wait(1) { !one.gripped }
        f.check("a paused deck comes to rest", { f.wait(3) { !one.moving }; return !one.moving && !one.playing }())
        rest(0.3)

        lib.select(lib.entries[4])
        f.check("browse", send([0xb6, 64, 3]) { lib.selectedIndex == 7 } && send([0xb6, 64, 126]) { lib.selectedIndex == 5 }, "\(lib.selectedIndex ?? -1)")
        f.check("browse stops at the end", send([0xb6, 64, 63]) { lib.selectedIndex == lib.rows.count - 1 })
        lib.select(lib.entries[9])
        f.check("load, deck 2", send([0x96, 71, 127, 0x96, 71, 0]) { two.id == lib.rows[9] })
        f.wait(10) { two.waveReady }
        lib.panel = .settings
        gear.play([0x96, 70, 127, 0x96, 70, 0, 0xb6, 64, 1])
        rest(0.1)
        f.check("an open panel keeps the browser still", one.id == "1000" && lib.selectedIndex == 9)
        f.check("while the decks still answer", send([0x90, 11, 127, 0x90, 11, 0]) { one.playing })
        gear.play([0x90, 11, 127, 0x90, 11, 0])
        rest(0.1)
        lib.panel = nil

        func light(_ status: UInt8, _ note: UInt8) -> UInt8? {
            let all = gear.lit
            return Array(stride(from: 0, to: all.count - 2, by: 3)).last { all[$0] == status && all[$0 + 1] == note }.map { all[$0 + 2] }
        }
        f.check("the play light follows", light(0x90, 11) == 0 && { one.playPause(); f.wait(1) { light(0x90, 11) == 127 }; return light(0x90, 11) == 127 }(), "\(String(describing: light(0x90, 11)))")
        one.pause()
        f.wait(1) { light(0x90, 11) == 0 }
        let count = gear.lit.count
        rest(0.4)
        f.check("lights are sent only when they change", gear.lit.count == count)

        final class Heard { var list = [MidiAct]() }
        let heard = Heard()
        center.onActs = { heard.list += $0 }
        var waits = Stat()
        for n in 0..<400 {
            let was = one.keyLock
            heard.list = []
            _ = was
            gear.play([0x90, 84, n % 2 == 0 ? 127 : 0])
            f.wait(1) { !heard.list.isEmpty }
            if let act = heard.list.first { waits.v.append(since(act.time)) }
            if n % 7 == 0 { rest(0.003) }
        }
        report("button to the deck command", waits)

        let home = Rig(StudioHome(lib: lib), NSSize(width: 1480, height: 946))
        home.window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        rest(1)
        final class Beat { var last = now(), worst = 0.0, all = Stat() }
        func flood(_ seconds: Double, _ silent: Bool) -> (Beat, Stat, Double, Double) {
            let beat = Beat()
            let timer = Timer(timeInterval: 0.004, repeats: true) { _ in
                let time = now(), gap = Double(time - beat.last) / 1e6
                beat.last = time
                beat.all.v.append(gap)
                beat.worst = max(beat.worst, gap)
            }
            RunLoop.main.add(timer, forMode: .common)
            var presses = Stat()
            heard.list = []
            center.onActs = { for act in $0 where act.gesture == MidiAct.press { presses.v.append(since(act.time)) } }
            beat.last = now()
            let cpu = burned()
            let sent = Flag()
            if !silent {
                let gear = gear
                Thread.detachNewThread {
                    Thread.current.qualityOfService = .userInteractive
                    let begin = now()
                    for n in 0..<Int(seconds * 1000) {
                        let v = Double(n) / (seconds * 1000), wave = UInt8(64 + 60 * sin(v * 60))
                        gear.play([0xb0, 19, wave, 0xb0, 51, 0, 0xb0, 7, wave, 0xb0, 39, 0, 0xb1, 19, wave, 0xb1, 51, 0, 0xb6, 31, wave, 0xb6, 63, 0, 0xb6, 64, n % 40 < 20 ? 1 : 127,
                                   n % 100 < 50 ? 0x98 : 0x88, 0, 127])
                        let next = begin + UInt64(n + 1) * 1_000_000, time = now()
                        if next > time { usleep(UInt32((next - time) / 1000)) }
                    }
                    for wave in 60...127 { gear.play([0xb0, 19, UInt8(wave), 0xb0, 51, 0]) }
                    gear.play([0xb0, 19, 127, 0xb0, 51, 127, 0xb6, 31, 62, 0xb6, 63, 0, 0xb6, 31, 66, 0xb6, 63, 0, 0xb6, 31, 64, 0xb6, 63, 0])
                    sent.set(Double(Int(seconds * 1000) * 11) / (Double(now() - begin) / 1e9))
                }
            }
            let end = Date().addingTimeInterval(seconds + 0.3), limit = end.addingTimeInterval(10)
            while Date() < end || !silent && sent.value == 0 && Date() < limit {
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.004))
                home.root.layoutSubtreeIfNeeded()
                CATransaction.flush()
            }
            timer.invalidate()
            if !silent {
                rest(0.2)
                print(String(format: "the controller sent %.0f messages a second", sent.value))
            }
            return (beat, presses, (burned() - cpu) / (seconds + 0.3) * 100, sent.value)
        }
        func plug() {
            gear.remove()
            f.wait { !center.devices.contains { $0.name == name } }
            gear = Gear(name)!
            f.wait { center.devices.contains { $0.name == name && $0.mapping != nil } }
        }
        let calm = flood(3, true)
        var storm = flood(3, false)
        for _ in 0..<6 where storm.3 < 9_900 {
            plug()
            storm = flood(3, false)
        }
        f.check("at least 10,000 messages a second", storm.3 >= 9_900, "\(storm.3)")
        report("main loop, nothing moving", calm.0.all)
        report("main loop, 10,000 messages a second", storm.0.all)
        report("buttons during the flood", storm.1)
        print(String(format: "CPU %.0f%% calm, %.0f%% in the flood", calm.2, storm.2))
        f.check("the last fader position wins", one.volume == 1 && abs(lib.current.crossfader) < 0.02, "\(one.volume) \(lib.current.crossfader)")
        let held = calm.0.all.at(0.5) > 20
        if held { print("timers are held back in the background, the frame check does not count") }
        f.check("the interface stays responsive", held || storm.0.all.at(0.95) < 34 && storm.0.worst < 150, "\(storm.0.worst)")
        f.check("no button is lost", storm.1.v.count >= 1500, "\(storm.1.v.count)")
        center.onActs = nil

        plug()
        let three = lib.units[2], four = lib.units[3], keys = MidiCommands(lib, ["loop.in"])
        func hideHeldDecks() {
            lib.setCount(4)
            three.seek(20)
            f.check("bend, reverse and jog touch are held", send([0x92, 58, 127, 0x93, 21, 127, 0x93, 54, 127]) {
                three.position > 20 && four.reversal == .held && four.gripped
            })
            keys.key(0, 3, down: true)
            lib.setCount(2)
            f.check("hiding the decks drops the hold and touch immediately", four.reversal == .off && !four.gripped)
            f.check("a hidden loop button is up and its mark remains", three.handLoop.start != nil && !three.holdLoop(4))
            keys.key(0, 3, down: false)
            ask("slip.reverse", MidiAct.press, deck: 4)
            f.check("hidden decks ignore new presses", four.reversal == .off)
            let at = three.position
            rest(0.1)
            f.check("the hidden bend stops before the button comes up", three.position == at)
        }
        hideHeldDecks()
        four.slipReverse(true)
        f.check("note off reaches the hidden deck", send([0x82, 58, 0, 0x83, 21, 0, 0x83, 54, 0]) { four.reversal == .off })
        let released = three.position
        rest(0.1)
        f.check("the hidden bend stays off after note off", three.position == released)
        one.seek(10)
        rest(0.1)
        gear.play([0x90, 12, 127, 0x90, 12, 0])
        rest(0.1)
        gear.play([0x90, 12, 127])
        f.wait(1) { one.held == "Cue" }
        f.check("cue is held", one.held == "Cue" && one.playing)
        hideHeldDecks()
        f.check("a visible deck keeps its hold", one.held == "Cue" && one.playing)
        four.slipReverse(true)
        gear.remove()
        f.wait { !center.devices.contains { $0.name == name } }
        f.check("a pulled cable lets go", one.held == nil && !one.playing && !center.devices.contains { $0.name == name })
        let unplugged = three.position
        lib.setCount(4)
        rest(0.1)
        f.check("disconnect releases the hidden deck and the bend never resumes", four.reversal == .off && !four.gripped && three.position == unplugged)
        lib.setCount(2)
        lib.message = ""
        gear = Gear(name)!
        f.wait { center.devices.contains { $0.name == name && $0.mapping != nil } }
        f.check("back again without a word", center.devices.contains { $0.name == name && $0.mapping == "ddj-400" } && lib.message.isEmpty, lib.message)
        f.check("and it plays", send([0x90, 11, 127, 0x90, 11, 0]) { one.playing })
        one.pause()

        lib.panel = .settings
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let stand = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        stand.open(.controllers, wait: 0.6)
        stand.shot(out, "device")
        f.check("nothing cut off", stand.cut().isEmpty, stand.cut().joined(separator: ", "))
        f.check("play shows its control", stand.value("Play / pause, deck 1") == "Note 11, channel 1".capitals, stand.value("Play / pause, deck 1") ?? "none")
        gear.play([0xb0, 19, 90, 0xb0, 51, 0])
        stand.pump(0.2)
        stand.shot(out, "moved")
        stand.press("Master tempo, deck 1")
        f.check("not set yet", stand.value("Master tempo, deck 1") == "Not set".capitals)
        stand.press("Learn")
        f.check("learning", center.learning.stage == "move")
        let locked = one.keyLock
        stand.shot(out, "learn")
        gear.play([0x90, 11, 127, 0x90, 11, 0])
        stand.pump(0.3)
        f.check("a control in use asks first", center.learning.stage == "clash" && !one.playing && one.keyLock == locked, "\(center.learning)")
        stand.shot(out, "clash")
        func escape() {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                     windowNumber: stand.rig.window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
            if !stand.rig.window.performKeyEquivalent(with: e) { stand.rig.window.sendEvent(e) }
            stand.pump(0.2)
        }
        escape()
        f.check("Escape stops learning only", !center.learning.on && lib.panel == .settings)
        stand.press("Learn")
        gear.play([0x90, 40, 127, 0x90, 40, 0])
        stand.pump(0.3)
        f.check("learned", stand.value("Master tempo, deck 1") == "Note 40, channel 1".capitals, stand.value("Master tempo, deck 1") ?? "none")
        f.check("saved in the data folder", f.file("controllers/ddj-400.json").map { String(decoding: $0, as: UTF8.self).contains(#"{"on": "note 1 40", "do": "keylock.1"}"#) } == true)
        f.check("and used", send([0x90, 40, 127, 0x90, 40, 0]) { one.keyLock != locked })
        stand.press("Undo")
        f.check("undo", stand.value("Master tempo, deck 1") == "Not set".capitals && f.file("controllers/ddj-400.json") == nil)
        stand.press("Browse"); stand.press("Learn")
        f.check("an encoder asks for two turns", center.learning.stage == "right")
        for _ in 0..<5 { gear.play([0xb6, 80, 65]) }
        stand.pump(0.3)
        f.check("then left", center.learning.stage == "left", center.learning.stage)
        stand.shot(out, "encoder")
        for _ in 0..<5 { gear.play([0xb6, 80, 63]) }
        stand.pump(0.3)
        f.check("offset steps found", center.page("ddj-400")?.controls.first { $0.command == "browse" }?.steps == "offset")
        stand.shot(out, "encoder-set")
        stand.press("Remove")
        f.check("removed", stand.value("Browse") == "Not set".capitals)
        let sent = f.folder.appendingPathComponent("sent.json")
        center.export("ddj-400", to: sent)
        let made = center.bring(sent)
        f.check("export and import", made == "pioneer-ddj-400" && center.mappings.count == 31, "\(made ?? "none") \(center.note)")
        center.reset(made ?? "")
        center.reset("ddj-400")
        f.check("reset to the original", center.page("ddj-400")?.own == false && center.page("ddj-400")?.controls.contains { $0.command == "browse" } == true && center.mappings.count == 30)
        try Data("{".utf8).write(to: sent)
        f.check("a wrong file is refused", center.bring(sent) == nil && center.note == "That file is not a controller mapping.", center.note)

        let box = Gear(other)!
        f.wait { center.devices.contains { $0.name == other } }
        stand.pump(0.3)
        f.check("an unknown controller waits for you", center.devices.first { $0.name == other }.map { $0.mapping == nil } == true)
        stand.shot(out, "unknown")
        f.check("still nothing cut off", stand.cut().isEmpty, stand.cut().joined(separator: ", "))
        stand.press("Set up", wait: 0.4)
        f.check("set up makes a mapping", center.devices.first { $0.name == other }?.mapping?.hasPrefix("bench-box") == true, "\(center.devices)")
        let plain = center.devices.first { $0.name == other }?.mapping.flatMap { center.page($0) }
        f.check("with a personal copy of the plain layout", plain?.own == true && plain?.builtin == false, "\(String(describing: plain?.about))")
        f.check("and it says so", says(stand, "Unknown controller · generic layout · corrections below with Learn"))
        f.check("the plain layout is whole", plain?.controls.count == center.page("generic")?.controls.count && (plain?.controls.count ?? 0) > 40)
        stand.press("Play / pause, deck 1"); stand.press("Learn")
        box.play([0x93, 5, 127, 0x83, 5, 0])
        stand.pump(0.3)
        box.play([0x93, 5, 127, 0x83, 5, 0])
        f.wait(1) { one.playing }
        f.check("and learns at once", one.playing)
        one.pause()
        stand.shot(out, "new")
        stand.press(name)
        f.check("a device can be off", center.devices.first { $0.name == name }?.mapping == nil)
        gear.play([0x90, 11, 127, 0x90, 11, 0])
        rest(0.15)
        f.check("and is not heard", !one.playing)
        box.remove()

        let wheel = Gear("Bench Wheel")!
        f.wait { center.devices.contains { $0.name == "Bench Wheel" && $0.mapping == "djay-bench-wheel" } }
        f.check("a layout from djay is taken at once", center.devices.first { $0.name == "Bench Wheel" }?.mapping == "djay-bench-wheel", "\(center.devices)")
        let lent = center.page("djay-bench-wheel")
        f.check("with what it knows and no more", lent?.from == "djay" && lent?.controls.count == 8 && lent?.unknown == 2, "\(String(describing: lent))")
        f.check("nothing written yet", f.file("controllers/djay-bench-wheel.json") == nil && !center.used.contains("djay-bench-wheel"))
        gear.remove()
        f.wait { center.devices.allSatisfy { $0.name == "Bench Wheel" || !$0.name.contains("bench") } }
        lib.panel = nil
        lib.panel = .settings
        let second = Stand(StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), stand.rig.root.bounds.size)
        second.open(.controllers, wait: 0.6)
        second.shot(out, "borrowed")
        f.check("the borrowed layout has its name", center.mappings.contains { $0.id == "djay-bench-wheel" && $0.name == "Bench Wheel (djay)" }, "\(center.mappings.map(\.name))")
        f.check("still nothing cut off here", second.cut().isEmpty, second.cut().joined(separator: ", "))
        f.check("untested until used", says(second, "Untested · Layout from djay · Corrections below with Learn"))
        wheel.play([0x90, 1, 127, 0x90, 1, 0])
        f.wait(1) { one.playing }
        f.check("the borrowed play button plays", one.playing)
        wheel.play([0x90, 1, 127, 0x90, 1, 0])
        f.wait(2) { f.file("controllers/djay-bench-wheel.json") != nil }
        second.pump(0.3)
        f.check("kept once it has been used", f.file("controllers/djay-bench-wheel.json").map { String(decoding: $0, as: UTF8.self).contains(#""kept": true"#) } == true)
        f.check("no longer untested", says(second, "Layout from djay") && !says(second, "Untested · Layout from djay · Corrections below with Learn") && center.page("djay-bench-wheel")?.own == false)
        second.press("Calibrate")
        second.shot(out, "calibrate")
        f.check("calibrating", center.measuring?.name == "Bench Wheel")
        func away() {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                     windowNumber: second.rig.window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
            if !second.rig.window.performKeyEquivalent(with: e) { second.rig.window.sendEvent(e) }
            second.pump(0.2)
        }
        away()
        f.check("Escape stops calibrating only", center.measuring == nil && lib.panel == .settings && center.measureNote.isEmpty)
        second.press("Calibrate"); second.press("Done")
        f.check("a still wheel says so", center.measureNote == "The wheel did not move. Try again.", center.measureNote)
        second.press("Calibrate")
        one.seek(30)
        let still = one.position
        wheel.play([0x90, 3, 127])
        for _ in 0..<100 { wheel.play([0xb0, 4, 74]) }
        second.pump(0.2)
        f.check("the deck rests while measuring", one.position == still && !one.gripped)
        wheel.play([0x90, 3, 0])
        second.press("Done")
        let box2 = center.devices.first { $0.name == "Bench Wheel" }!
        f.check("one turn is measured", center.wheel(for: box2).turn == 1000 && center.wheel(for: box2).on == "cc 1 4", "\(center.wheel(for: box2))")
        second.press("Feel of the jog wheels Heavy")
        f.check("the feel is kept with the device", center.wheel(for: box2).feel == 2)
        wheel.play([0x90, 3, 127])
        for _ in 0..<50 { wheel.play([0xb0, 4, 74]) }
        f.wait(1) { near(one.position - still, 0.9, 0.001) }
        f.check("and moves the song like a record", near(one.position - still, 0.9, 0.001), "\(one.position - still)")
        wheel.play([0x90, 3, 0])
        f.wait(2) { !one.gripped }
        second.shot(out, "calibrated")
        second.press("Master tempo, deck 1"); second.press("Learn")
        wheel.play([0x90, 20, 127, 0x90, 20, 0])
        second.pump(0.4)
        f.check("a change becomes your own mapping", center.page("djay-bench-wheel")?.own == true && says(second, "Layout from djay, modified"))
        center.reset("djay-bench-wheel")
        second.pump(0.3)
        f.check("reset goes back to theirs", center.page("djay-bench-wheel")?.own == false && center.page("djay-bench-wheel")?.controls.contains { $0.on == "note 1 6" } == true)
        let theirs = center.bring(shelves.djay.appendingPathComponent("Bench Wheel.djayMidiMapping"))
        f.check("their file can be imported", theirs == "bench-wheel" && center.note == "2 functions that NU CRATE does not have were left out.", "\(theirs ?? "none") \(center.note)")
        center.reset(theirs ?? "")
        wheel.remove()
        f.check("no failures there", second.failed == 0)
        lib.panel = nil
        lib.panel = .settings
        gear = Gear(name)!
        stand.pump(0.4)

        stand.press("MIDI controllers", wait: 0.4)
        f.check("off closes everything", !center.on && center.devices.isEmpty)
        stand.shot(out, "off")
        stand.press("Reset this page", wait: 0.4)
        f.check("reset turns it on again", center.on)
        gear.remove()
        f.wait { center.devices.allSatisfy { !$0.name.contains("bench") } }
        stand.pump(0.3)
        stand.shot(out, "none")
        escape()
        f.check("Escape closes Settings", lib.panel == nil)
        center.lend(nil, nil)
        let flxName = "DDJ-FLX4 bench \(getpid())"
        guard let flx = Gear(flxName) else { f.check("FLX4 test port", false); f.finish() }
        f.wait { center.devices.contains { $0.name == flxName && $0.mapping == "ddj-flx4" } }
        f.check("the built-in FLX4 needs no other software", center.devices.contains { $0.name == flxName && $0.mapping == "ddj-flx4" })
        one.pause()
        one.seek(15)
        flx.play([0x90, 11, 127, 0x90, 11, 0])
        f.wait(2) { one.playing }
        f.check("the built-in layout plays the deck", one.playing)
        one.pause()
        flx.remove()
        center.setEnabled(false)
        rest(0.2)
        print("stand failures", stand.failed)
        saved.removePersistentDomain(forName: domain)
        f.check("no stand failures", stand.failed == 0)
        f.finish()
    }
}

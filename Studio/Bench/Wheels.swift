import AppKit
import CoreMIDI
import SwiftUI
import StudioKit

@_silgen_name("nu_studio_midi_guest") private func midiGuest(_ source: UInt32, _ target: UInt32, _ stays: Bool)
private func hide(_ end: MIDIEndpointRef, _ name: String) {
    MIDIObjectSetIntegerProperty(end, kMIDIPropertyPrivate, 1)
    MIDIObjectSetStringProperty(end, kMIDIPropertyName, name as CFString)
}

final class Hand: @unchecked Sendable {
    private var client = MIDIClientRef(), source = MIDIEndpointRef()
    private let lock = NSLock()
    private var released: UInt64 = 0
    private var places = [Form: Int](), gone = [(t: Double, turns: Double)](), behind = 0.0, finished = true

    enum Form: String, CaseIterable { case offset = "65 / 63, 720 a turn", twos = "1 / 127, 1000 a turn", position = "position, 2944 a turn", fine = "14-bit position, 8192 a turn" }

    init?(_ name: String) {
        guard MIDIClientCreateWithBlock("NU CRATE bench" as CFString, &client, nil) == 0, MIDISourceCreate(client, "NU CRATE test" as CFString, &source) == 0 else { return nil }
        hide(source, name)
        midiGuest(source, 0, true)
    }
    func play(_ bytes: [UInt8]) {
        guard !bytes.isEmpty else { return }
        var list = MIDIPacketList()
        withUnsafeMutablePointer(to: &list) { list in
            let first = MIDIPacketListInit(list)
            _ = MIDIPacketListAdd(list, 260, first, mach_absolute_time(), bytes.count, bytes)
            MIDIReceived(source, list)
        }
    }
    func remove() {
        midiGuest(source, 0, false)
        MIDIEndpointDispose(source)
        MIDIClientDispose(client)
    }

    static func code(_ form: Form, _ from: Int, _ to: Int) -> [UInt8] {
        let by = max(-60, min(60, to - from))
        switch form {
        case .offset: return by == 0 ? [] : [0xb0, 34, UInt8(64 + by)]
        case .twos: return by == 0 ? [] : [0xb0, 35, UInt8(by < 0 ? 128 + by : by)]
        case .position: return by == 0 ? [] : [0xb0, 36, UInt8(((to % 128) + 128) % 128)]
        case .fine:
            let raw = ((to % 16384) + 16384) % 16384
            return to == from ? [] : [0xb0, 37, UInt8(raw >> 7), 0xb0, 69, UInt8(raw & 127)]
        }
    }
    static func turn(_ form: Form) -> Double {
        switch form { case .offset: 720; case .twos: 1000; case .position: 2944; case .fine: 8192 }
    }

    struct Case {
        let name: String, seconds: Double
        var angle: (Double) -> Double
        var lift: Double?
        var flicker = false, rough = false
    }

    func run(_ one: Case, _ form: Form, _ start: UInt64) {
        let turn = Self.turn(form)
        Thread.detachNewThread { [self] in
            Thread.current.qualityOfService = .userInteractive
            let from = place(form), first = Int((one.angle(0) * turn).rounded(.down))
            var lost = 0, late = 0.0, sent = first, n = 0, seed: UInt32 = 5, held = [UInt8](), touching = true
            func code(_ a: Int, _ b: Int) -> [UInt8] { Self.code(form, from + a - first, from + b - first) }
            while true {
                n += 1
                let next = start + AVAudioTimeTicks(Double(n) * 0.001)
                while mach_absolute_time() < next { usleep(150) }
                late = max(late, seconds(mach_absolute_time(), next))
                let t = min(one.seconds, Double(n) * 0.001)
                if one.flicker {
                    let off = t.truncatingRemainder(dividingBy: 0.2) > 0.185
                    if off == touching { play([off ? 0x80 : 0x90, 54, off ? 0 : 127]); touching = !off }
                }
                let now = Int((one.angle(t) * turn).rounded(.down)), bytes = code(sent, now)
                if !bytes.isEmpty {
                    let was = sent
                    sent = form == .offset || form == .twos ? sent + max(-60, min(60, now - sent)) : now
                    seed = seed &* 1_664_525 &+ 1_013_904_223
                    if !one.rough || (seed >> 16) % 50 != 0 { held += bytes }
                    else if form == .offset || form == .twos {
                        lost += sent - was
                        lock.withLock { gone.append((t, Double(lost) / turn)) }
                    }
                }
                if !one.rough || n % 15 == 0 || t >= one.seconds {
                    for at in stride(from: 0, to: held.count, by: 60) { play(Array(held[at..<min(held.count, at + 60)])) }
                    held = []
                }
                if t >= one.seconds { break }
            }
            if one.lift != nil {
                lock.withLock { released = mach_absolute_time() }
                play([0x80, 54, 0])
            }
            lock.withLock { places[form] = from + sent - first; behind = late; finished = true }
        }
    }
    func place(_ form: Form) -> Int { lock.withLock { places[form] ?? 0 } }
    var lifted: UInt64 { lock.withLock { released } }
    var late: Double { lock.withLock { behind } }
    var done: Bool { lock.withLock { finished } }
    var lost: [(t: Double, turns: Double)] { lock.withLock { gone } }
    func clear() { lock.withLock { released = 0; gone = []; behind = 0; finished = false } }
}

private let base: mach_timebase_info_data_t = { var base = mach_timebase_info_data_t(); mach_timebase_info(&base); return base }()
func AVAudioTimeTicks(_ seconds: Double) -> UInt64 { UInt64(seconds * 1e9 * Double(base.denom) / Double(base.numer)) }
func seconds(_ now: UInt64, _ start: UInt64) -> Double { (Double(now) - Double(start)) * Double(base.numer) / Double(base.denom) / 1e9 }

@main struct Wheels {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        let f = try Fixture(10), lib = try f.library(), center = MidiCenter.shared
        lib.setCount(2)
        let one = lib.units[0], name = "Wheel bench \(getpid())"
        let folder = f.folder.appendingPathComponent("built-in")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(#"""
        {"schema": 1, "name": "Wheel", "about": "Bench", "match": ["Wheel bench"], "controls": [
        {"on": "note 1 54", "do": "jog.touch.1"}, {"on": "cc 1 34", "do": "jog.1", "steps": "offset", "turn": 720}, {"on": "cc 1 35", "do": "jog.1", "steps": "twos", "turn": 1000},
        {"on": "cc 1 36", "do": "jog.1", "steps": "position", "turn": 2944}, {"on": "cc 1 37+69", "do": "jog.1", "steps": "position", "turn": 8192}]}
        """#.utf8).write(to: folder.appendingPathComponent("wheel.json"))
        center.open(lib, builtin: folder)
        center.lend(nil, nil)
        center.setEnabled(true)
        f.wait(0.3) { false }
        guard let hand = Hand(name) else { f.check("virtual ports", false); f.finish() }
        f.wait { center.devices.contains { $0.name == name && $0.mapping == "wheel" } }
        f.check("the wheel is connected", center.devices.contains { $0.name == name && $0.mapping == "wheel" })
        lib.load("1000", to: 1)
        f.wait(10) { one.waveReady }
        f.wait(1) { false }
        hand.play([0xb0, 36, 0, 0xb0, 37, 0, 0xb0, 69, 0])
        f.wait(0.3) { false }
        let turn = 1.8, slow = 0.12
        func place() -> Double { one.now(mach_absolute_time()) }

        let cases: [Hand.Case] = [
            .init(name: "steady turn", seconds: 1.8, angle: { $0 / turn }),
            .init(name: "slow drag", seconds: 1.5, angle: { $0 * 0.1 }),
            .init(name: "fast scratch", seconds: 1.5, angle: { 0.2 * sin(2 * .pi * 4 * $0) }),
            .init(name: "touch flicker", seconds: 1.5, angle: { $0 / turn }, flicker: true),
            .init(name: "lost and bunched", seconds: 1.5, angle: { $0 * 1.2 }, rough: true),
            .init(name: "back spin, let go", seconds: 0.5, angle: { -1.5 * $0 }, lift: -1.5),
            .init(name: "stopped, let go", seconds: 0.5, angle: { _ in 0 }, lift: 0),
        ]
        for form in Hand.Form.allCases {
            print("--", form.rawValue)
            var spread = Stat(), usual = 0.0
            defer { report("main loop", spread) }
            for one_ in cases { var tries = 0; while true {
                one.seek(50)
                if !one.playing { one.playPause() }
                f.wait(0.25) { false }
                hand.clear()
                var seen = [(t: Double, at: Double, held: Bool)]()
                let before = one.now(mach_absolute_time())
                hand.play([0x90, 54, 127])
                f.wait(0.1) { false }
                let from = place(), start = mach_absolute_time() + AVAudioTimeTicks(0.03)
                f.wait(0.02) { false }
                f.check("\(one_.name): the hand stops the record", one.gripped && abs(from - before) < 0.06 && place() == from, "\(from - before) \(place() - from)")
                hand.run(one_, form, start)
                let end = one_.seconds + (one_.lift == nil ? 0.12 : 1.2)
                while seconds(mach_absolute_time(), start) < end {
                    RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.002))
                    let now = mach_absolute_time()
                    if let last = seen.last { spread.v.append((seconds(now, start) - last.t) * 1000) }
                    seen.append((seconds(now, start), place(), one.gripped))
                }
                f.wait(5) { hand.done }
                if hand.late > 0.02, tries < 8 {
                    tries += 1
                    print(String(format: "   %@: the whole process stood still for %.0f ms, again", one_.name, hand.late * 1000))
                    hand.play([0x80, 54, 0])
                    f.wait(2) { !one.gripped }
                    continue
                }
                let lost = hand.lost
                func ideal(_ t: Double) -> Double { from + turn * (one_.angle(max(0, min(one_.seconds, t))) - (lost.last { $0.t <= t }?.turns ?? 0)) }
                let touched = seen.filter { $0.t > 0.05 && $0.t < one_.seconds + (one_.lift == nil ? 0.12 : 0) }
                var best = (delay: 0.0, worst: Double.infinity, rms: Double.infinity)
                for step in 0...80 {
                    let delay = Double(step) / 1000, errors = touched.map { abs($0.at - ideal($0.t - delay)) }
                    let rms = (errors.map { $0 * $0 }.reduce(0, +) / Double(max(1, errors.count))).squareRoot()
                    if rms < best.rms { best = (delay, errors.max() ?? 0, rms) }
                }
                if one_.name == "steady turn" { usual = best.delay }
                if one_.lift == 0 { best.delay = usual }
                let last = touched.last.map { $0.at - ideal($0.t) } ?? .nan
                var line = String(format: "%@: delay %.0f ms, error %.1f ms rms, %.1f ms worst, %.2f ms at the end", one_.name, best.delay * 1000, best.rms * 1000, best.worst * 1000, last * 1000)
                f.check("\(one_.name): follows", best.rms < 0.02 && best.delay < 0.04, line)
                if let all = lost.last?.turns { line += String(format: "; %.0f ms of turning never sent", all * turn * 1000) }
                if one_.lift == nil { f.check("\(one_.name): ends in the right place", abs(last) < 0.006, line) }
                if let lift = one_.lift {
                    let gone = seconds(hand.lifted, start), v = lift * turn, base = ideal(one_.seconds)
                    func record(_ t: Double) -> Double { base + t + (v - 1) * slow * (1 - exp(-t / slow)) }
                    let after = seen.filter { $0.t > gone + best.delay }
                    let back = after.first { !$0.held }?.t ?? .nan
                    let errors = after.map { ($0.t - gone, $0.at - record($0.t - gone - best.delay)) }
                    let settled = errors.last { abs($0.1) > 0.008 }?.0 ?? 0
                    var jump = 0.0
                    for (a, b) in zip(after, after.dropFirst()) where !a.held && !b.held && a.t > gone + 0.7 { jump = max(jump, abs(b.at - a.at - (b.t - a.t))) }
                    line += String(format: "; sound back after %.0f ms, within 8 ms of a record after %.0f ms, %.1f ms at the end, largest step while playing %.1f ms",
                                   (back - gone) * 1000, settled * 1000, (errors.last?.1 ?? .nan) * 1000, jump * 1000)
                    f.check("\(one_.name): plays on like a record", !one.gripped && one.playing && abs(errors.last?.1 ?? 1) < (lift == 0 ? 0.012 : 0.03) && jump < 0.01, line)
                } else {
                    hand.play([0x80, 54, 0])
                    f.wait(1) { !one.gripped }
                    f.check("\(one_.name): plays on", !one.gripped && one.playing)
                }
                print("  ", line)
                break
            } }
        }

        one.seek(50)
        f.wait(0.3) { false }
        let at = one.now(mach_absolute_time()), started = mach_absolute_time()
        for _ in 0..<72 { hand.play([0xb0, 34, 69]); f.wait(0.004) { false } }
        f.wait(0.4) { false }
        let moved = one.now(mach_absolute_time()) - at - seconds(mach_absolute_time(), started)
        f.check("half a turn without touch bends by a tenth of a second", abs(moved - 0.1) < 0.01 && one.playing && !one.gripped, "\(moved)")
        one.pause()
        one.seek(20)
        hand.play([0x90, 54, 127])
        for _ in 0..<72 { hand.play([0xb0, 34, 69]) }
        f.wait(0.2) { false }
        f.check("half a turn moves a paused deck by 0.9 s", abs(one.position - 20.9) < 0.001, "\(one.position)")
        one.playPause()
        f.wait(0.1) { false }
        f.check("play under the hand waits", one.playing && one.gripped && abs(one.position - 20.9) < 0.05, "\(one.position)")
        hand.play([0x80, 54, 0])
        f.wait(1) { !one.gripped }
        f.wait(0.2) { false }
        f.check("and starts when it lets go", one.playing && one.position > 20.95, "\(one.position)")
        one.loop(4)
        f.wait(0.1) { false }
        hand.play([0x90, 54, 127])
        for _ in 0..<720 { hand.play([0xb0, 34, 69]) }
        f.wait(0.2) { false }
        f.check("a scratch stays in its loop", one.loopRange.map { $0.contains(one.position) } == true, "\(one.position) \(String(describing: one.loopRange))")
        hand.remove()
        f.wait(2) { !one.gripped }
        f.check("a pulled cable lets the record go", !one.gripped && one.playing)
        one.pause()
        center.setEnabled(false)
        f.wait(0.2) { false }
        saved.removePersistentDomain(forName: domain)
        f.finish()
    }
}

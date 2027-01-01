import AVFoundation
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
    private var lamps = [Int: UInt8]()

    init?(_ name: String) {
        guard MIDIClientCreateWithBlock("NU CRATE bench" as CFString, &client, nil) == 0, MIDISourceCreate(client, "NU CRATE test" as CFString, &source) == 0 else { return nil }
        hide(source, name)
        MIDIDestinationCreateWithBlock(client, "NU CRATE test" as CFString, &target) { [weak self] list, _ in
            guard let self else { return }
            lock.lock()
            defer { lock.unlock() }
            for packet in list.unsafeSequence() {
                let bytes = packet.bytes()
                for at in stride(from: 0, to: bytes.count - 2, by: 3) where bytes[at] & 0xf0 == 0x90 { lamps[Int(bytes[at] & 15) << 8 | Int(bytes[at + 1])] = bytes[at + 2] }
            }
        }
        hide(target, name)
        midiGuest(source, target, true)
    }
    func play(_ bytes: [UInt8], at time: UInt64 = 0) {
        var list = MIDIPacketList()
        withUnsafeMutablePointer(to: &list) { list in
            let first = MIDIPacketListInit(list)
            _ = MIDIPacketListAdd(list, 260, first, time, bytes.count, bytes)
            MIDIReceived(source, list)
        }
    }
    func lit(_ deck: Int, _ note: Int) -> Bool { lock.withLock { lamps[(deck - 1) << 8 | note] ?? 0 } > 0 }
    func remove() {
        midiGuest(source, 0, false)
        MIDIEndpointDispose(source)
        MIDIEndpointDispose(target)
        MIDIClientDispose(client)
    }
}

private enum Note { static let start: UInt8 = 16, end: UInt8 = 17, endExit: UInt8 = 18, both: UInt8 = 19, reloop: UInt8 = 20, half: UInt8 = 21, double: UInt8 = 22, four: UInt8 = 23, back: UInt8 = 24, forward: UInt8 = 25, touch: UInt8 = 54, pad: UInt8 = 40 }

@main struct LoopHand {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        guard CommandLine.arguments.last == "hands" else {
            try looks(CommandLine.arguments.last!)
            saved.removePersistentDomain(forName: domain)
            exit(0)
        }
        let f = try Fixture(12)
        try hands(f)
        saved.removePersistentDomain(forName: domain)
        f.finish()
    }

    @MainActor static func hands(_ f: Fixture) throws {
        let lib = try f.library(), center = MidiCenter.shared, name = "Loop bench \(getpid())"
        lib.setCount(2)
        let one = lib.units[0], two = lib.units[1]
        let folder = f.folder.appendingPathComponent("built-in")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var rows = [String]()
        for d in 1...2 {
            for (note, word) in [(Note.start, "loop.in"), (Note.end, "loop.out"), (Note.endExit, "loop.out.exit"), (Note.both, "loop.in.out"), (Note.reloop, "reloop"), (Note.half, "loop.half"),
                                 (Note.double, "loop.double"), (Note.four, "loop.beats.4"), (Note.back, "seek.back"), (Note.forward, "seek.forward"), (Note.touch, "jog.touch")] {
                rows.append(#"{"on": "note \#(d) \#(note)", "do": "\#(word).\#(d)"}"#)
            }
            for (n, letter) in "abcdefgh".enumerated() { rows.append(#"{"on": "note \#(d) \#(Int(Note.pad) + n)", "do": "hotcue.\#(letter).\#(d)"}"#) }
            rows.append(#"{"on": "cc \#(d) 34", "do": "jog.\#(d)", "steps": "offset", "turn": 720}"#)
        }
        try Data((#"{"schema": 1, "name": "Loop box", "about": "Bench", "match": ["Loop bench"], "controls": ["# + rows.joined(separator: ",\n") + "]}").utf8).write(to: folder.appendingPathComponent("loopbox.json"))
        center.open(lib, builtin: folder)
        center.lend(nil, nil)
        center.setEnabled(true)
        f.wait(0.3) { false }
        guard let gear = Gear(name) else { f.check("hidden controller", false); f.finish() }
        f.wait { center.devices.contains { $0.name == name && $0.mapping == "loopbox" } }
        f.check("the hidden controller is connected", center.devices.contains { $0.name == name && $0.mapping == "loopbox" })
        lib.load("1000", to: 1)
        lib.load("1001", to: 2)
        f.wait(10) { one.waveReady && two.waveReady }
        f.wait(0.5) { false }

        func ticks(_ s: Double) -> UInt64 { AVAudioTime.hostTime(forSeconds: s) }
        func rest(_ s: Double) { f.wait(s) { false } }
        func down(_ note: UInt8, _ deck: Int = 1, late: Double = 0) -> UInt64 {
            let time = mach_absolute_time() - ticks(late)
            gear.play([0x90 | UInt8(deck - 1), note, 127], at: time)
            return time
        }
        func up(_ note: UInt8, _ deck: Int = 1) { gear.play([0x80 | UInt8(deck - 1), note, 0]) }
        func tap(_ note: UInt8, _ deck: Int = 1, late: Double = 0) -> UInt64 {
            let time = down(note, deck, late: late)
            rest(0.03)
            up(note, deck)
            rest(0.07)
            return time
        }
        func turn(_ by: Double) {
            var left = Int((by * 720).rounded())
            while left != 0 { let step = max(-12, min(12, left)); gear.play([0xb0, 34, UInt8(64 + step)]); left -= step; rest(0.003) }
            rest(0.05)
        }
        func state(_ deck: Deck) -> String {
            "loop \(deck.loopRange.map { "\($0.lowerBound)..\($0.upperBound)" } ?? "none") beats \(deck.loopBeats) says \(deck.loopSize.long) mark \(String(describing: deck.handLoop.start)) edge \(deck.handLoop.edge) at \(deck.current()) playing \(deck.playing) sync \(deck.syncState) error \(deck.error ?? "-")"
        }
        func near(_ a: Double?, _ b: Double, _ slack: Double = 0.0002) -> Bool { a.map { abs($0 - b) < slack } == true }
        struct Line { let time: UInt64, at: Double }
        func line(_ deck: Deck) -> Line {
            func read() -> Line { let now = mach_absolute_time(); return Line(time: now, at: deck.now(now)) }
            var last = read()
            f.wait(2) {
                let next = read(), span = AVAudioTime.seconds(forHostTime: next.time - last.time)
                let calm = span > 0.004 && abs(next.at - last.at - span * deck.rate) < 0.00005
                if span > 0.004 { last = next }
                return calm
            }
            return last
        }
        func least(_ limit: Double, _ error: () -> Double) -> Double {
            var found = error()
            f.wait(1) { found = error(); return abs(found) < limit }
            return found
        }
        func lamps(_ start: Bool, _ end: Bool? = nil) -> Bool {
            let fits = { gear.lit(1, 16) == start && (end == nil || gear.lit(1, 17) == end) }
            f.wait(1, fits)
            return fits()
        }
        func value(_ line: Line, _ time: UInt64, _ rate: Double = 1) -> Double {
            time >= line.time ? line.at + AVAudioTime.seconds(forHostTime: time - line.time) * rate : line.at - AVAudioTime.seconds(forHostTime: line.time - time) * rate
        }
        func wrapped(_ at: Double, _ range: Range<Double>) -> Double {
            at < range.upperBound ? at : range.lowerBound + (at - range.lowerBound).truncatingRemainder(dividingBy: range.upperBound - range.lowerBound)
        }
        func off(_ deck: Deck, _ line: Line, _ range: Range<Double>, _ rate: Double = 1) -> Double {
            let length = range.upperBound - range.lowerBound
            return least(0.0003) { let now = mach_absolute_time(); return (deck.now(now) - wrapped(value(line, now, rate), range)).remainder(dividingBy: length) }
        }
        func drift(_ deck: Deck, _ line: Line) -> Double { least(0.0003) { let now = mach_absolute_time(); return deck.now(now) - value(line, now) } }
        func fresh(_ at: Double, quantize: Bool, play: Bool = true) {
            for deck in [one, two] {
                if deck.playing { deck.pause() }
                if deck.silent.on { deck.toggleSlip() }
                if deck.loopRange != nil { deck.toggleBeats() }
                deck.forgetHand()
            }
            one.setTempo(1)
            if one.quantize != quantize { one.toggleQuantize() }
            one.seek(at)
            if play { one.playPause(); rest(0.35) }
        }

        fresh(20, quantize: false)
        var song = line(one)
        let start = tap(Note.start, late: 0.03)
        f.check("In marks the moment of the press, not of the next frame", near(one.handLoop.start, value(song, start)) && one.loopRange == nil, state(one) + " wanted \(value(song, start))")
        f.check("In is the cue as well", one.cueTimes.value == one.handLoop.start, "\(one.cueTimes.value)")
        f.check("its lamp is on, Out is off", lamps(true, false))
        rest(1.1)
        song = line(one)
        let end = tap(Note.end, late: 0.04)
        var range = one.loopRange ?? 0..<1
        f.check("Out ends at the moment of the press", near(range.lowerBound, value(song, start)) && near(range.upperBound, value(song, end)), state(one) + " wanted \(value(song, start)) \(value(song, end))")
        f.check("the late press comes back to the right place", abs(off(one, song, range)) < 0.0005, "\(off(one, song, range)) \(state(one))")
        rest(2.5)
        f.check("and stays there round after round", abs(off(one, song, range)) < 0.001 && range.contains(one.current()), "\(off(one, song, range))")
        print(String(format: "   start %.3f ms and end %.3f ms from the press, place %.3f ms from the ideal", (range.lowerBound - value(song, start)) * 1000, (range.upperBound - value(song, end)) * 1000, off(one, song, range) * 1000))
        f.check("both lamps are on", lamps(true, true))
        f.check("the length is told in seconds", one.loopSize.long == String(format: "%.1f s", range.upperBound - range.lowerBound) && one.runningLoop?.beats == 0, state(one))

        _ = tap(Note.half)
        f.check("halve keeps the start and stays free", near(one.loopRange?.upperBound, (range.lowerBound + range.upperBound) / 2, 1e-9) && one.runningLoop?.beats == 0, state(one))
        _ = tap(Note.double)
        f.check("double is the same loop again", near(one.loopRange?.upperBound, range.upperBound, 1e-9) && one.loopRange?.lowerBound == range.lowerBound, state(one))
        range = one.loopRange ?? range
        _ = tap(Note.reloop)
        f.check("exit plays on", one.loopRange == nil && one.playing && lamps(false, false), state(one))
        rest(0.6)
        _ = tap(Note.reloop)
        f.check("reloop goes back", one.loopRange == range && one.runningLoop?.beats == 0, state(one))

        let before = range
        _ = tap(Note.start)
        f.check("In while looping moves the start", one.adjustsLoop && one.handLoop.edge == .start && one.loopRange == range && lamps(true, false), state(one))
        turn(0.05)
        f.check("a twentieth of a turn is 90 ms", near(one.loopRange?.lowerBound, before.lowerBound + 0.09, 0.0015) && one.loopRange?.upperBound == before.upperBound, state(one))
        gear.play([0x90, Note.touch, 127])
        turn(-0.05)
        f.check("a hand on the wheel does not stop the song", !one.gripped && one.playing && near(one.loopRange?.lowerBound, before.lowerBound, 0.0015), state(one))
        up(Note.touch)
        _ = tap(Note.back)
        f.check("search moves it by 10 ms", near(one.loopRange?.lowerBound, before.lowerBound - 0.01, 0.0015), state(one))
        _ = tap(Note.end)
        f.check("Out switches to the end", one.handLoop.edge == .end && lamps(false, true), state(one))
        turn(-0.1)
        f.check("and moves it", near(one.loopRange?.upperBound, before.upperBound - 0.18, 0.0015) && one.loopRange!.contains(one.current()), state(one))
        _ = tap(Note.end)
        range = one.loopRange ?? range
        turn(0.02)
        f.check("a second press ends it, the wheel bends again", !one.adjustsLoop && one.loopRange == range && lamps(true, true), state(one))
        _ = down(Note.end)
        rest(0.05)
        turn(0.05)
        up(Note.end)
        rest(0.05)
        f.check("held and turned, it ends with the release", !one.adjustsLoop && near(one.loopRange?.upperBound, range.upperBound + 0.09, 0.0015), state(one))

        range = one.loopRange ?? range
        _ = tap(Note.pad + 3)
        f.check("an empty pad saves it as a free loop", one.loops.hot["D"].map { near($0.end, range.upperBound, 1e-6) && $0.beats == 0 } == true && near(one.hot["D"], range.lowerBound, 1e-6)
            && lib.tracks["1000"]?.loops.hot["D"]?.beats == 0, "\(one.loops) \(state(one))")
        _ = tap(Note.reloop)
        rest(0.3)
        _ = tap(Note.pad + 3)
        f.check("the pad brings it back", near(one.loopRange?.lowerBound, range.lowerBound, 1e-6) && near(one.loopRange?.upperBound, range.upperBound, 1e-6) && one.runningLoop?.beats == 0, state(one))
        let again = try f.library()
        f.check("it is there after a restart", again.tracks["1000"]?.loops.hot["D"].map { near($0.end, range.upperBound, 0.001) && $0.beats == 0 } == true, "\(String(describing: again.tracks["1000"]?.loops))")

        fresh(40.02, quantize: true)
        _ = tap(Note.start)
        f.check("with quantize In sits on the beat", one.handLoop.start.map { abs($0 * 2 - ($0 * 2).rounded()) < 1e-9 && abs($0 - 40.5) < 0.6 } == true, state(one))
        let mark = one.handLoop.start ?? 0
        f.wait(5) { one.current() > mark + 1.56 }
        song = line(one)
        _ = tap(Note.end)
        f.check("a late Out gives whole beats", one.loopRange == mark..<(mark + 1.5) && one.loopBeats == 3 && one.loopSize.long == "3 beats", state(one))
        f.check("and lands on the beat", abs(off(one, song, mark..<(mark + 1.5))) < 0.0005, "\(off(one, song, mark..<(mark + 1.5)))")
        _ = tap(Note.pad + 4)
        f.check("three beats are saved as three beats", one.loops.hot["E"]?.beats == 3, "\(one.loops)")
        _ = tap(Note.half)
        f.check("half of it is one and a half", one.loopBeats == 1.5 && one.loopSize.long == "1.5 beats", state(one))
        _ = tap(Note.double)
        _ = tap(Note.double)
        f.check("twice as long is six", one.loopBeats == 6 && one.loopSize.long == "6 beats", state(one))

        fresh(50.1, quantize: true)
        let held = down(Note.start)
        rest(0.8)
        f.check("holding In waits", one.loopRange == nil && one.handLoop.start != nil, state(one))
        rest(0.4)
        f.check("then loops 4 beats from there", one.loopBeats == 4 && one.loopRange.map { near($0.upperBound - $0.lowerBound, 2, 1e-9) } == true, state(one) + " \(held)")
        _ = tap(Note.four)
        f.check("a long press sent by the device itself changes nothing", one.loopRange != nil && one.loopBeats == 4, state(one))
        up(Note.start)
        rest(0.05)
        f.check("the release leaves it running", one.loopRange != nil && !one.adjustsLoop, state(one))

        fresh(60, quantize: true)
        _ = tap(Note.start)
        _ = tap(Note.reloop)
        f.check("exit clears a waiting In", one.handLoop.start == nil && one.loopRange == nil && lamps(false), state(one))
        _ = tap(Note.start)
        one.pause()
        lib.load("1002", to: 1)
        rest(0.1)
        f.check("a new song clears it", one.handLoop.start == nil && lamps(false), state(one))
        lib.load("1000", to: 1)
        f.wait(10) { one.waveReady }
        fresh(20, quantize: true)
        _ = tap(Note.start)
        one.seek(100)
        rest(0.8)
        f.check("far away it goes without a trace", one.handLoop.start == nil && one.loopRange == nil && lamps(false), state(one))
        one.trigger("C")
        one.release("C")
        f.wait(4) { (32.95..<40).contains(one.current()) }
        _ = tap(Note.end)
        f.check("Out alone loops from the cue", one.loopRange == 32..<33 && one.loopBeats == 2, state(one))

        fresh(20, quantize: false)
        _ = tap(Note.both)
        rest(0.7)
        _ = tap(Note.both)
        f.check("one button for both starts and ends", one.loopRange != nil && one.runningLoop?.beats == 0, state(one))
        _ = tap(Note.both)
        f.check("and leaves", one.loopRange == nil && one.playing, state(one))
        _ = tap(Note.start)
        rest(0.5)
        _ = tap(Note.endExit)
        f.check("Out / exit ends the loop", one.loopRange != nil, state(one))
        _ = tap(Note.endExit)
        f.check("then leaves it", one.loopRange == nil, state(one))
        rest(0.2)
        _ = tap(Note.endExit)
        f.check("then goes back", one.loopRange != nil, state(one))

        fresh(30, quantize: false)
        one.toggleSlip()
        rest(0.1)
        song = line(one)
        _ = tap(Note.start)
        rest(0.4)
        _ = tap(Note.end, late: 0.03)
        range = one.loopRange ?? range
        f.check("slip: the loop runs", abs(off(one, song, range)) < 0.0005, "\(off(one, song, range))")
        rest(1.3)
        _ = tap(Note.reloop)
        f.check("slip: the exit is where the song would be", abs(drift(one, song)) < 0.001, "\(drift(one, song))")

        fresh(30, quantize: false)
        one.setTempo(1.04)
        rest(0.2)
        song = line(one)
        _ = tap(Note.start)
        rest(0.6)
        let last = tap(Note.end, late: 0.05)
        range = one.loopRange ?? range
        f.check("at another tempo with master tempo", near(range.upperBound, value(song, last, 1.04), 0.0004) && abs(off(one, song, range, 1.04)) < 0.001, "\(off(one, song, range, 1.04)) \(state(one))")
        gear.play([0x90, Note.touch, 127])
        rest(0.05)
        turn(1)
        f.check("a scratch stays in the loop", one.gripped && range.contains(one.position), state(one))
        up(Note.touch)
        rest(0.4)
        f.check("and plays on in it", !one.gripped && one.loopRange == range && range.contains(one.current()), state(one))
        lib.load("1000", to: 2)
        two.double(from: one)
        rest(0.2)
        f.check("instant double takes the loop along", two.loopRange == range && two.runningLoop?.beats == 0 && two.playing, state(two))

        for deck in [one, two] { deck.connect([one, two]) }
        for lead in [two, one] {
            fresh(20, quantize: false)
            lib.load("1001", to: 2)
            f.wait(10) { two.waveReady }
            if !lead.isMaster { lead.setMaster() }
            let tail = lead === two ? one : two
            if !tail.syncOn { tail.toggleSync() }
            if !lead.syncOn { lead.toggleSync() }
            if one.quantize { one.toggleQuantize() }
            two.seek(20)
            two.playPause()
            rest(0.6)
            let who = lead === two ? "a following deck" : "the leading deck"
            let other = line(two), rate = two.rate
            _ = tap(Note.start)
            rest(0.73)
            _ = tap(Note.end)
            rest(1.6)
            f.check("\(who) is linked", tail.synced && lead.isMaster, "\(tail.synced) \(lead.isMaster) \(state(two))")
            f.check("a free loop on \(who) leaves the other deck alone", abs(drift(two, other)) < 0.0005 && two.rate == rate && two.playing, "\(drift(two, other)) \(state(two))")
            one.toggleQuantize()
            _ = tap(Note.reloop)
            rest(0.5)
            let phase = least(0.001) { let now = mach_absolute_time(); return ((one.now(now) - one.first) / one.beat - (two.now(now) - two.first) / two.beat).remainder(dividingBy: 1) }
            f.check("  and the exit is back on its beat", one.loopRange == nil && abs(phase) < 0.002 && abs(drift(two, other)) < 0.0005, "\(phase) beats \(state(one)) \(state(two))")
        }

        fresh(20, quantize: false, play: false)
        _ = tap(Note.start)
        one.seek(23.3)
        _ = tap(Note.end)
        f.check("on a paused deck", one.loopRange == 20..<23.3 && one.position == 20 && !one.playing, state(one))
        _ = tap(Note.end)
        turn(-0.5)
        f.check("the end moves on a paused deck", near(one.loopRange?.upperBound, 22.4, 0.0015) && one.position == 20, state(one))
        one.bend(by: 0.1)
        f.check("bend keys move it too", near(one.loopRange?.upperBound, 22.5, 0.0015) && one.position == 20, state(one))
        gear.remove()
        rest(0.2)
        center.setEnabled(false)
        for deck in [one, two] where deck.playing { deck.pause() }
        rest(0.1)
    }

    @MainActor static func looks(_ out: String) throws {
        let lib = try Library()
        lib.setCount(4)
        for (n, (deck, song)) in zip(lib.visible, lib.visible.compactMap { lib.tracks[$0.id] }).enumerated() {
            deck.load(id: song.id, title: "Track \(n + 1)", artist: "Artist", key: song.key, genre: "", path: song.path, duration: song.duration, bpm: song.bpm, first: song.first,
                      hot: song.hot, memory: song.memory, pinkHot: song.pinkHot, pinkMemory: song.pinkMemory, colors: song.cueColors, loops: CueLoops(), protected: true, analysis: song.anlz)
        }
        let end = Date().addingTimeInterval(20)
        while !lib.visible.allSatisfy({ $0.waveReady || $0.error != nil }) && Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        let d = lib.visible
        func shot(_ name: String, _ count: Int, _ width: Double) throws {
            struct Host: View {
                let decks: [Deck]
                @State private var active = 1
                var body: some View { DeckPanel(decks: decks, active: $active).background(.black).studioFocusBoundary {} }
            }
            let rig = Rig(Host(decks: Array(d.prefix(count))).preferredColorScheme(.dark), NSSize(width: width, height: DeckPanel.height))
            let end = Date().addingTimeInterval(1.2)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)); rig.root.layoutSubtreeIfNeeded(); CATransaction.flush() }
            let area = rig.root.bounds.size
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(area.width * 2), pixelsHigh: Int(area.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = area
            rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
            print("wrote", name, Int(area.width), Int(area.height))
        }
        func press(_ deck: Deck, _ end: Bool) { if end { deck.loopEnd(true); deck.loopEnd(false) } else { deck.loopStart(true); deck.loopStart(false) } }
        func ready(_ order: [Int]) {
            for (n, state) in order.enumerated() {
                let deck = d[n]
                if deck.loopRange != nil { deck.toggleBeats() }
                deck.forgetHand()
                if deck.quantize { deck.toggleQuantize() }
                let at = (deck.hot["C"] ?? 60) + 1.5 * deck.beat, long = 6.37 * deck.beat
                deck.seek(at)
                press(deck, false)
                deck.seek(at + long)
                guard state > 0 else { continue }
                press(deck, true)
                deck.seek(at + long * 0.6)
                if state > 1 { press(deck, state == 3) }
            }
        }
        for (name, shape) in [("full", WaveShape.full), ("half", .half)] {
            UserDefaults.standard.set(shape.rawValue, forKey: WaveShape.key)
            ready([0, 1, 2, 3])
            try shot("four-\(name)", 4, 1500)
            ready([0, 3])
            try shot("two-waiting-end-\(name)", 2, 1500)
            ready([1, 2])
            try shot("two-loop-start-\(name)", 2, 1100)
        }
        UserDefaults.standard.removeObject(forKey: WaveShape.key)
    }
}

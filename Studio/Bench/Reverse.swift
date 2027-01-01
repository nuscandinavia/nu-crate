import AppKit
import AVFoundation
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
    func lamp(_ status: UInt8, _ note: UInt8) -> UInt8? {
        let all = lock.withLock { heard }
        return Array(stride(from: 0, to: all.count - 2, by: 3)).last { all[$0] == status && all[$0 + 1] == note }.map { all[$0 + 2] }
    }
    func remove() {
        midiGuest(source, 0, false)
        MIDIEndpointDispose(source)
        MIDIEndpointDispose(target)
        MIDIClientDispose(client)
    }
}

@main struct Reverse {
    static let rate = 44_100.0
    static func hiss(_ i: Int) -> Float {
        guard i >= 0 else { return 0 }
        var x = UInt64(i) ^ (9 << 40)
        x = (x ^ (x >> 30)) &* 0xbf58476d1ce4e5b9
        x = (x ^ (x >> 27)) &* 0x94d049bb133111eb
        return Float((x ^ (x >> 31)) >> 40) / Float(1 << 23) * 0.25 - 0.25
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        StudioRack.stepping = true
        StudioRack.shared.send(0, .limiter, -1)
        StudioFrames.shared.watched = false
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        saved.setVolatileDomain([EQMode.key: "EQ"], forName: UserDefaults.argumentDomain)
        let f = try Fixture(20), lib = try f.library()
        saved.set(false, forKey: MidiCenter.key)
        lib.setCount(2)
        let desk = Desk(lib.visible)
        for deck in desk.decks { deck.connect(desk.decks) }
        try sound(f, desk)
        try beats(f, desk)
        for deck in desk.decks { empty(deck) }
        try gear(f, lib, desk, CommandLine.arguments.last!)
        saved.removePersistentDomain(forName: domain)
        print("a second ahead not read yet", desk.short)
        f.check("no part of a song came late", desk.late == 0, "\(desk.late)")
        f.finish()
    }

    @MainActor final class Desk {
        let decks: [Deck]
        var out = [Float](), late = 0, short = 0, states = Set<Int>(), watched: Deck?
        init(_ decks: [Deck]) { self.decks = decks }
        func run(_ seconds: Double) {
            for _ in 0..<Int((seconds * rate / 512).rounded()) {
                for deck in decks where deck.moving {
                    guard let player = deck.player, let reel = player.reel else { continue }
                    let at = player.seconds(at: StudioRack.host), ahead = deck.turned ? -1.0 : 1
                    func ready(_ t: Double) -> Bool { reel.ready(min(max(0, t), deck.duration - 0.1)) }
                    if !ready(at) || !ready(at + 0.05 * ahead) { late += 1 }
                    if !ready(at + ahead) { short += 1 }
                    if let home = player.home(at: StudioRack.host), !ready(home + 0.05) { late += 1 }
                }
                out += StudioRack.shared.render(512, block: 512)[0]
                for deck in decks where deck.moving { deck.tick(host: StudioRack.host) }
                if let watched { states.insert(watched.syncState.rawValue) }
            }
        }
        func off(_ index: (Int) -> Int) -> Double {
            let count = 8192, heard = out.suffix(count)
            var top: Float = 0, low: Float = 0
            for (i, x) in heard.enumerated() { let want = hiss(index(count - i)); top += x * want; low += want * want }
            let gain = low > 0 ? top / low : 0
            guard gain > 0.1 else { return 9 }
            var most: Float = 0
            for (i, x) in heard.enumerated() { most = max(most, abs(x - gain * hiss(index(count - i)))) }
            return Double(most / gain)
        }
        func forward(_ at: Int) -> Double { off { at - $0 } }
        func back(_ at: Int) -> Double { off { at + $0 } }
        func level(_ seconds: Double) -> Double {
            let part = out.suffix(Int(seconds * rate))
            return 10 * log10(Double(part.reduce(0) { $0 + $1 * $1 }) / Double(part.count) + 1e-12)
        }
    }

    @MainActor static func song(_ f: Fixture, _ name: String, _ seconds: Int, _ fill: (Int) -> Float) throws -> String {
        let url = f.folder.appendingPathComponent(name + ".wav"), format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2)!
        try autoreleasepool {
            let file = try AVAudioFile(forWriting: url, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: rate, AVNumberOfChannelsKey: 2,
                                                                   AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false])
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for second in 0..<seconds {
                for i in 0..<44_100 { let x = fill(second * 44_100 + i); block.floatChannelData![0][i] = x; block.floatChannelData![1][i] = x }
                try file.write(from: block)
            }
        }
        return url.path
    }
    @MainActor static func empty(_ deck: Deck) {
        deck.cueUp()
        if deck.playing { deck.pause() }
        deck.eject()
    }

    @MainActor static func load(_ deck: Deck, _ path: String, _ seconds: Int, bpm: Double = 120, hot: [String: Double] = ["A": 20, "B": 40, "C": 60.5], id: String? = nil) {
        deck.load(id: id ?? "\(deck.number)", title: "Track", artist: "Artist", key: "8A", genre: "", path: path, duration: Double(seconds), bpm: bpm, first: 0, hot: hot, memory: [0, 80], protected: true)
        precondition(deck.error == nil)
    }

    @MainActor static func sound(_ f: Fixture, _ desk: Desk) throws {
        let long = 300, noise = try song(f, "noise", long, hiss), a = desk.decks[0], b = desk.decks[1], beat = 22_050
        var began = 0, start = 0
        func fresh(_ at: Int = 10, quantize: Bool = false, slip: Bool = false, first: Double = 1.1) {
            empty(a)
            load(a, noise, long)
            if a.quantize != quantize { a.toggleQuantize() }
            if slip { a.toggleSlip() }
            a.seek(Double(at))
            desk.out.removeAll(keepingCapacity: true)
            desk.run(0.1)
            (began, start) = (desk.out.count, at * 44_100)
            a.playPause()
            desk.run(first)
        }
        var there: Int { start + desk.out.count - began }
        func near(_ at: Int, _ deck: Deck? = nil) -> Bool { abs((deck ?? a).position * rate - Double(at)) < 900 }
        func check(_ name: String, _ off: Double, _ at: Int, _ more: Bool = true) {
            f.check(name, off < 1e-3 && near(at) && more, "off \(off) at \(a.position) want \(Double(at) / rate) \(a.reversal) turned \(a.turned) plays \(a.playing)")
        }

        fresh()
        var from = there, mark = desk.out.count
        var gone: Int { desk.out.count - mark }
        a.toggleReverse(); desk.run(1.7)
        check("reverse plays the song backwards", desk.back(from - gone), from - gone, a.reversal == .on && a.turned && a.clock.under.value == nil)
        (from, mark) = (from - gone, desk.out.count)
        a.toggleReverse(); desk.run(0.8)
        check("and on from there", desk.forward(from + gone), from + gone, a.reversal == .off && !a.turned)

        for slip in [false, true] {
            fresh(slip: slip)
            (from, mark) = (there, desk.out.count)
            a.slipReverse(true); desk.run(1.3)
            check("slip reverse, slip \(slip ? "on" : "off")", desk.back(from - gone), from - gone, a.reversal == .held && a.silent.on == slip)
            f.check("the silent line only with Slip", a.clock.under.value.map { abs($0 * rate - Double(there)) < 900 } ?? !slip, "\(String(describing: a.clock.under.value))")
            a.slipReverse(false); desk.run(0.4)
            check("then on where the song would be", desk.forward(there), there, a.reversal == .off && a.silent.on == slip && a.clock.under.value == nil)
            a.slipReverse(false); desk.run(0.2)
            check("a second release does nothing", desk.forward(there), there)
        }
        fresh(slip: true)
        (from, mark) = (there, desk.out.count)
        a.toggleReverse(); desk.run(2.2)
        check("reverse with Slip on", desk.back(from - gone), from - gone, a.reversal == .on)
        a.toggleReverse(); desk.run(0.4)
        check("comes back too", desk.forward(there), there, a.clock.under.value == nil)

        fresh(); a.slipReverse(true); desk.run(0.5)
        a.toggleReverse(); a.slipReverse(false)
        (from, mark) = (Int((a.position * rate).rounded()), desk.out.count)
        desk.run(0.7)
        f.check("Reverse in the hold stays", a.reversal == .on && a.turned && near(from - gone), "\(a.position)")
        a.toggleReverse(); desk.run(0.3)
        f.check("and then goes on from there", !a.turned && near(from - 2 * Int(0.7 * rate) + gone), "\(a.position)")

        fresh(quantize: true)
        from = 23 * beat
        a.toggleReverse(); desk.run(0.1)
        f.check("quantized, it waits for the beat", a.reversal == .on && !a.turned && desk.forward(there) < 1e-3)
        desk.run(1.4)
        check("and turns on it", desk.back(2 * from - there), 2 * from - there, a.turned)
        let last = 2 * from - there, turn = last / beat * beat, more = last - turn
        mark = desk.out.count
        a.toggleReverse(); desk.run(1.2)
        check("forward on the beat too", desk.forward(turn + gone - more), turn + gone - more)
        fresh(quantize: true, first: 1.53)
        from = there
        (from, mark) = (2 * 23 * beat - from, desk.out.count)
        a.toggleReverse(); desk.run(0.5)
        check("pressed just after the beat, it turns at once and sits on it", desk.back(from - gone), from - gone)
        fresh(quantize: true)
        a.slipReverse(true); desk.run(1.3); a.slipReverse(false); desk.run(0.4)
        check("a quantized slip reverse comes back", desk.forward(there), there)
        fresh(quantize: true)
        a.slipReverse(true); desk.run(0.1); a.slipReverse(false); desk.run(0.6)
        check("let go before the beat, nothing happened", desk.forward(there), there)

        fresh(quantize: true); a.loop(4); desk.run(2.6)
        a.toggleReverse(); desk.run(1); mark = desk.out.count; from = Int((a.position * rate).rounded()); desk.run(6.3)
        let low = Int(a.loopRange!.lowerBound * rate), size = 4 * beat
        f.check("a loop goes on backwards", a.turned && a.loopRange?.contains(a.position) == true && near(low + ((from - gone - low) % size + size) % size), "\(a.position) in \(String(describing: a.loopRange))")
        a.toggleReverse(); desk.run(1); f.check("and forwards again", !a.turned && a.loopRange?.contains(a.position) == true)
        a.toggleLoop(); desk.run(3); f.check("and can be left", a.loopRange == nil && a.position > Double(low + size) / rate)
        fresh(quantize: true); a.toggleReverse(); desk.run(1); a.loop(4)
        let set = a.loopRange ?? 0..<0, here = a.position
        f.check("a loop set in reverse lies ahead of the needle", abs(set.upperBound - here) <= 0.26 && set.lowerBound >= 0, "\(set) at \(here)")
        desk.run(5.1); f.check("and holds", a.turned && set.contains(a.position), "\(a.position)")
        a.resizeLoop(0.25); desk.run(1.3); f.check("and can be made shorter", a.loopRange?.contains(a.position) == true && a.loopBeats == 1, "\(a.position)")
        a.toggleLoop(); desk.run(3); f.check("and left backwards", a.loopRange == nil && a.position < set.lowerBound, "\(a.position)")
        for slip in [false, true] {
            fresh(quantize: true, slip: slip); a.loop(4); desk.run(2.6); a.slipReverse(true); desk.run(1.5); a.slipReverse(false); desk.run(0.5)
            f.check("slip reverse in a loop, slip \(slip ? "on" : "off")", a.loopRange?.contains(a.position) == true && near(low + (there - low) % size), "\(a.position)")
            a.toggleLoop(); desk.run(0.5)
            if slip { check("and out of it", desk.forward(there), there) }
        }

        fresh(1); a.toggleReverse(); desk.run(3)
        f.check("at the start it stops", !a.playing && a.position == 0 && a.reversal == .on && desk.out.suffix(20_000).allSatisfy { $0 == 0 }, "\(a.position)")
        a.playPause(); desk.run(0.2); f.check("and stays there", !a.playing && a.position == 0)
        a.toggleReverse(); a.playPause(); desk.run(1); f.check("until it is off", a.playing && near(44_100), "\(a.position)")
        fresh(1); a.slipReverse(true); desk.run(3.5)
        f.check("slip reverse waits at the start", a.playing && a.position == 0 && desk.out.suffix(20_000).allSatisfy { $0 == 0 }, "\(a.position)")
        a.slipReverse(false); desk.run(0.4); check("and comes back from there", desk.forward(there), there)
        fresh(298); a.slipReverse(true); desk.run(1.5); f.check("the song may end under the hold", a.playing && a.reversal == .held)
        a.slipReverse(false); desk.run(0.3); f.check("then it is over", !a.playing && a.position == 0, "\(a.position)")

        fresh(); a.toggleReverse(); desk.run(0.5); a.trigger("B"); mark = desk.out.count; desk.run(0.7)
        check("a hot cue plays backwards from it", desk.back(40 * 44_100 - gone), 40 * 44_100 - gone)
        fresh(quantize: true); a.toggleReverse(); desk.run(1.2); a.trigger("B"); desk.run(1)
        f.check("a waiting hot cue too", a.turned && a.queued == nil && a.position < 40 && a.position > 38.9, "\(a.position)")
        fresh(); a.slipReverse(true); desk.run(0.5); a.trigger("B"); mark = desk.out.count; desk.run(0.7)
        a.slipReverse(false); desk.run(0.4)
        check("a hot cue in the hold moves the song", desk.forward(40 * 44_100 + gone), 40 * 44_100 + gone)
        fresh(slip: true); a.toggleReverse(); desk.run(0.4); a.trigger("C"); desk.run(0.5); a.release("C"); desk.run(0.2); a.toggleReverse(); desk.run(0.4)
        check("a held cue under slip and reverse", desk.forward(there), there)
        fresh(); a.toggleReverse(); desk.run(0.5); let where_ = a.position; a.jump(8); desk.run(0.2)
        f.check("a beat jump goes the way of the song", abs(a.position - where_ - 4 + 0.2) < 0.03 && a.turned, "\(where_) \(a.position)")

        fresh(); a.toggleReverse(); desk.run(0.5); a.playPause(); let rest = a.position; desk.run(0.3)
        f.check("paused in reverse", !a.playing && a.position == rest && a.reversal == .on && desk.out.suffix(8000).allSatisfy { $0 == 0 })
        mark = desk.out.count; from = Int((rest * rate).rounded()); a.playPause(); desk.run(0.6)
        f.check("goes on backwards", a.turned && near(from - gone), "\(a.position) from \(rest)")
        a.playPause(); a.toggleReverse(); let stop = a.position; a.playPause(); desk.run(0.5)
        f.check("turned in the pause", !a.turned && abs(a.position - stop - 0.5) < 0.02, "\(a.position) from \(stop)")
        fresh(); a.slipReverse(true); desk.run(0.5); a.playPause(); let held = a.position; desk.run(0.3); a.slipReverse(false); desk.run(0.1)
        f.check("a pause ends the hold where it is", !a.playing && abs(a.position - held) < 1e-6 && a.reversal == .off, "\(a.position) \(held)")
        a.playPause(); desk.run(0.5); f.check("and plays on from there", abs(a.position - held - 0.5) < 0.02 && !a.turned, "\(a.position)")
        fresh(); a.pause(); a.slipReverse(true); desk.run(0.2); a.slipReverse(false); desk.run(0.2)
        f.check("a slip reverse on a paused deck does nothing", !a.playing && !a.turned && near(there - Int(0.4 * rate)) , "\(a.position)")
        fresh(); a.toggleReverse(); desk.run(0.3); a.cueDown(); desk.run(0.1); f.check("CUE goes to the cue", !a.playing && a.position == a.cueTimes.value); a.cueUp()
        a.seek(30); a.cueDown(); a.cueUp(); a.cueDown(); desk.run(0.4)
        f.check("a held CUE plays backwards", a.playing && abs(a.position - 29.6) < 0.03, "\(a.position)"); a.cueUp(); f.check("and returns to it", !a.playing && a.position == 30, "\(a.position)")

        fresh(); a.toggleReverse(); desk.run(0.4)
        load(a, noise, long, id: "new"); f.check("a new song plays forwards", a.reversal == .off && a.position == 0)
        a.playPause(); desk.run(0.5); f.check("from the start", !a.turned && abs(a.position - 0.5) < 0.02, "\(a.position)")
        fresh(); a.slipReverse(true); desk.run(0.3); load(a, noise, long, id: "new"); a.slipReverse(false); a.playPause(); desk.run(0.5)
        f.check("also with a finger on it", a.reversal == .off && !a.turned && abs(a.position - 0.5) < 0.02, "\(a.position)")

        for held in [false, true] {
            fresh(); load(b, noise, long, id: a.id)
            if held { a.slipReverse(true) } else { a.toggleReverse() }
            desk.run(0.6); b.double(from: a); desk.run(0.3)
            if held {
                f.check("a double of a slip reverse is the song itself", b.reversal == .off && !b.turned && near(there, b), "\(b.position) \(there)")
                a.slipReverse(false); desk.run(0.3); f.check("and they meet", abs(a.position - b.position) < 1e-6, "\(a.position) \(b.position)")
            } else {
                f.check("a double plays backwards along", b.reversal == .on && b.turned && abs(a.position - b.position) < 1e-6, "\(b.position) \(a.position)")
                b.toggleReverse(); desk.run(0.3); f.check("and turns by itself", !b.turned && a.turned)
            }
            empty(b)
        }

        fresh(); a.toggleReverse(); desk.run(0.5)
        var before = a.position
        for _ in 0..<50 { a.hasten(by: 0.0008); desk.run(0.02) }
        let long_ = Double(50 * Int((0.02 * rate / 512).rounded()) * 512) / rate
        f.check("bend faster is faster backwards", abs(before - a.position - long_ - 0.04) < 0.012, "\(before - a.position - long_)")
        fresh(); a.toggleReverse(); desk.run(0.5); a.grip(at: StudioRack.host); desk.run(0.3); before = a.position; desk.run(0.2)
        f.check("a hand stops it", abs(a.position - before) < 1e-3)
        a.ungrip(at: StudioRack.host); desk.run(0.5); f.check("and it goes on backwards", a.turned && before - a.position > 0.4, "\(before) \(a.position)")
        fresh(); a.slipReverse(true); desk.run(0.4); a.grip(at: StudioRack.host); desk.run(0.3); a.ungrip(at: StudioRack.host); desk.run(0.3); a.slipReverse(false); desk.run(0.4)
        check("a scratch in the hold", desk.forward(there), there)

        for engine in PitchEngine.allCases {
            UserDefaults.standard.set(engine.rawValue, forKey: PitchEngine.key)
            NotificationCenter.default.post(name: UserDefaults.didChangeNotification, object: nil)
            f.wait(0.05) { false }
            fresh(); a.setTempo(1.08); a.setKey(semitones: 2); desk.run(2)
            let way = desk.level(1), top = a.position
            a.toggleReverse(); desk.run(1.5)
            let past = Double(Int((1.5 * rate / 512).rounded()) * 512) / rate * 1.08
            f.check("key lock \(engine.rawValue) runs backwards at the tempo", abs(top - a.position - past) < 0.02 && abs(desk.level(1) - way) < 1, "\(top - a.position) \(past), level \(way) \(desk.level(1))")
            a.toggleReverse(); desk.run(1); f.check("and as loud after", abs(desk.level(0.5) - way) < 1, "\(desk.level(0.5)) \(way)")
        }
        UserDefaults.standard.removeObject(forKey: PitchEngine.key)
        empty(a)
    }

    @MainActor static func beats(_ f: Fixture, _ desk: Desk) throws {
        let long = 300, noise = try song(f, "beats", long, hiss), a = desk.decks[0], b = desk.decks[1]
        for deck in [a, b] where !deck.quantize { deck.toggleQuantize() }
        for (name, act, end) in [("reverse", { $0.toggleReverse() }, { $0.toggleReverse() }), ("slip reverse", { $0.slipReverse(true) }, { $0.slipReverse(false) })] as [(String, (Deck) -> Void, (Deck) -> Void)] {
            for lead in [false, true] {
                empty(a); empty(b)
                load(a, noise, long); load(b, noise, long, bpm: 126)
                a.setMaster()
                if !b.synced { b.toggleSync() }
                a.seek(20); b.seek(24)
                a.playPause(); desk.run(0.6); b.playPause(); desk.run(1.5)
                let one = lead ? a : b, other = lead ? b : a, title = "\(name) of the \(lead ? "master" : "follower")"
                f.check("\(title): locked at first", b.syncState == .locked, "\(b.syncState)")
                (desk.states, desk.watched) = ([], b)
                act(one); desk.run(0.6)
                let place = other.position, from = desk.out.count
                desk.run(1.7)
                let went = other.position - place, want = Double(desk.out.count - from) / rate * other.rate
                f.check("\(title): the other deck goes on", abs(went - want) < 1e-6 && !other.turned && a.isMaster, "\(went) \(want)")
                f.check("\(title): backwards", one.turned, "\(one.position)")
                a.setTempo(1.02); desk.run(1); f.check("\(title): the tempo is shared", abs(b.rate * 126 - 122.4) < 1e-9)
                end(one); desk.run(1.4)
                let gap = ((b.song / b.beat) - (a.song / a.beat)).remainder(dividingBy: 1)
                f.check("\(title): on the beat after it", b.syncState == .locked && abs(gap) < 1e-3 && !desk.states.contains(StudioLock.drift.rawValue) && !one.turned, "gap \(gap) state \(b.syncState) seen \(desk.states)")
                desk.watched = nil
                a.pause(); b.pause()
            }
        }
        empty(a); empty(b)
        load(a, noise, long); load(b, noise, long, bpm: 126)
        a.setMaster()
        if !b.synced { b.toggleSync() }
        a.seek(20); a.playPause(); desk.run(1); a.toggleReverse(); desk.run(1)
        b.seek(30); b.playPause(); desk.run(1)
        f.check("a song started beside a reversed master starts where you put it", abs(b.position - 30 - 86 * 512 / rate * b.rate) < 1e-6 && a.turned, "\(b.position)")
        a.pause(); b.pause()
    }

    @MainActor static func gear(_ f: Fixture, _ lib: Library, _ desk: Desk, _ out: String) throws {
        let center = MidiCenter.shared, name = "Reverse bench \(getpid())", one = lib.units[0], two = lib.units[1]
        let builtin = f.folder.appendingPathComponent("built-in"), none = f.folder.appendingPathComponent("none")
        try FileManager.default.copyItem(at: studioURL("Controllers"), to: builtin)
        try FileManager.default.createDirectory(at: none, withIntermediateDirectories: true)
        try Data(#"""
        {"schema": 1, "name": "Reverse", "about": "Bench", "match": ["Reverse bench"], "lights": true, "controls": [
        {"on": "note 1 11", "do": "play.1"}, {"on": "note 2 11", "do": "play.2"}, {"on": "note 2 30", "do": "reverse.2", "as": "hold"}]}
        """#.utf8).write(to: builtin.appendingPathComponent("bench.json"))
        center.open(lib, builtin: builtin)
        center.lend(none, none)
        center.start(lib)
        center.setEnabled(true)
        guard let gear = Gear(name) else { return f.check("a hidden controller", false) }
        f.wait { center.devices.contains { $0.name == name && $0.mapping != nil } }
        f.check("the controller is there", center.devices.contains { $0.name == name && $0.mapping == "bench" }, "\(center.devices)")
        f.check("both commands have a hand", center.hands!.connected("reverse") && center.hands!.connected("slip.reverse"))
        let words = center.commands.map(\.name)
        f.check("they stand under Slip", words.firstIndex(of: "slip").map { Array(words[($0 + 1)...($0 + 2)]) } == ["reverse", "slip.reverse"])
        f.check("in the list of the deck", center.commands.filter { $0.name.hasSuffix("reverse") }.map { "\($0.group) \($0.label)" } == ["deck Reverse", "deck Slip reverse"])
        lib.load("1000", to: 1); lib.load("1001", to: 2)
        f.wait(10) { one.waveReady && two.waveReady }
        lib.setCount(2)

        lib.panel = .settings
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let stand = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        stand.open(.controllers, wait: 0.6)
        for (command, note) in [("reverse.1", UInt8(40)), ("slip.reverse.1", 41)] {
            func text() -> String? { center.page("bench")?.controls.first { $0.command == command }?.text }
            f.check("\(command): not set yet", text() == nil)
            center.learn(command, layer: nil, in: "bench")
            stand.pump(0.1)
            f.check("\(command): learning", center.learning.stage == "move" && stand.find("Cancel") != nil, center.learning.stage)
            gear.play([0x90, note, 127, 0x90, note, 0])
            stand.pump(0.3)
            f.check("\(command): learned", !center.learning.on && text() == "Note \(note), channel 1", text() ?? "none")
        }
        f.check("nothing happened while learning", one.reversal == .off)
        lib.panel = nil

        func send(_ bytes: [UInt8], _ done: @escaping () -> Bool) -> Bool { gear.play(bytes); f.wait(1, done); return done() }
        func lit(_ status: UInt8, _ note: UInt8, _ on: Bool) -> Bool { f.wait(1) { gear.lamp(status, note) == (on ? 127 : 0) }; return gear.lamp(status, note) == (on ? 127 : 0) }
        one.seek(20)
        f.check("play", send([0x90, 11, 127, 0x90, 11, 0]) { one.playing })
        desk.run(1.2)
        f.check("Reverse from the controller", send([0x90, 40, 127, 0x90, 40, 0]) { one.reversal == .on })
        desk.run(0.8)
        f.check("runs backwards with its lamp", one.turned && lit(0x90, 40, true) && gear.lamp(0x90, 41) != 127)
        f.check("a second press ends it", send([0x90, 40, 127, 0x90, 40, 0]) { one.reversal == .off })
        desk.run(0.8)
        f.check("and its lamp", !one.turned && lit(0x90, 40, false))
        one.toggleQuantize()
        let from = one.position, mark = desk.out.count
        f.check("Slip reverse is held", send([0x90, 41, 127]) { one.reversal == .held })
        desk.run(0.9)
        f.check("backwards with its lamp", one.turned && one.position < from && lit(0x90, 41, true) && gear.lamp(0x90, 40) == 0, "\(one.position) \(from)")
        f.check("let go", send([0x90, 41, 0]) { one.reversal == .off })
        desk.run(0.5)
        f.check("on where the song would be", !one.turned && abs(one.position - from - Double(desk.out.count - mark) / rate) < 1e-6 && lit(0x90, 41, false), "\(one.position)")
        two.seek(30); two.playPause(); desk.run(0.5)
        f.check("a lever down", send([0x91, 30, 127]) { two.reversal == .on } && lit(0x91, 30, true))
        desk.run(1)
        f.check("a lever up", two.turned && send([0x91, 30, 0]) { two.reversal == .off } && lit(0x91, 30, false))
        desk.run(0.8)
        f.check("each deck by itself", !two.turned && one.reversal == .off)
        gear.play([0x90, 41, 127])
        f.wait(1) { one.reversal == .held }
        desk.run(0.3)
        gear.remove()
        f.wait(3) { one.reversal == .off }
        f.check("a pulled plug lets go", one.reversal == .off, "\(one.reversal)")
        desk.run(0.3)

        let home = Stand(StudioHome(lib: lib), NSSize(width: 1480, height: 946))
        one.toggleReverse(); desk.run(0.8); home.pump(0.3)
        f.check("the decks show no word about it", one.turned && home.find("Reverse") == nil && home.find("Slip reverse") == nil)
        home.shot(out, "decks", scale: 1)
        one.pause(); two.pause()
        center.setEnabled(false)
        f.check("no failures in the windows", stand.failed == 0 && home.failed == 0)
    }
}

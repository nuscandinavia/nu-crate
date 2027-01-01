import AppKit
import AVFoundation
import SwiftUI
import StudioKit

final class SlipWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

extension NSApplication {
    nonisolated(unsafe) static var slipBench: NSWindow?
    @objc func slipMain() -> NSWindow? { Self.slipBench }
}

@MainActor final class SlipRig {
    static let rate = 44_100.0
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("slip-\(getpid())")
    let decks: [Deck]
    var out = [Float](), failures = 0, late = 0, states = Set<Int>(), watched: Deck?

    init(_ decks: [Deck]) throws {
        self.decks = decks
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }
    func check(_ name: String, _ pass: Bool, _ note: @autoclosure () -> String = "") {
        if !pass { failures += 1 }
        print(pass ? "ok  " : "FAIL", name, pass ? "" : note())
    }
    func run(_ seconds: Double) {
        for _ in 0..<Int((seconds * Self.rate / 512).rounded()) {
            for deck in decks {
                if let under = deck.player?.under(at: StudioRack.host), under < deck.duration, deck.player?.reel?.ready(min(under + 1, deck.duration - 0.1)) == false { late += 1 }
            }
            out += StudioRack.shared.render(512, block: 512)[0]
            for deck in decks where deck.moving { deck.tick(host: StudioRack.host) }
            if let watched { states.insert(watched.syncState.rawValue) }
        }
    }
    func song(_ name: String, _ seconds: Int, _ fill: (Int, UnsafeMutablePointer<Float>, Int) -> Void) throws -> String {
        let url = folder.appendingPathComponent(name + ".wav"), format = AVAudioFormat(standardFormatWithSampleRate: Self.rate, channels: 2)!
        try autoreleasepool {
            let file = try AVAudioFile(forWriting: url, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: Self.rate, AVNumberOfChannelsKey: 2,
                                                                   AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false])
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for second in 0..<seconds {
                fill(second * 44_100, block.floatChannelData![0], 44_100)
                block.floatChannelData![1].update(from: block.floatChannelData![0], count: 44_100)
                try file.write(from: block)
            }
        }
        return url.path
    }
    func load(_ deck: Deck, _ path: String, _ seconds: Double, bpm: Double = 120, key: String = "8A", hot: [String: Double] = ["A": 20, "B": 40, "C": 60.5], loops: CueLoops? = nil, title: String = "Track") {
        deck.load(id: "\(deck.number)", title: title, artist: "Artist \(deck.number)", key: key, genre: "", path: path, duration: seconds, bpm: bpm, first: 0, hot: hot, memory: [0, 80], loops: loops, protected: true)
        precondition(deck.error == nil)
    }
}

@main struct Slip {
    static func hiss(_ i: Int) -> Float {
        var x = UInt64(i) ^ (9 << 40)
        x = (x ^ (x >> 30)) &* 0xbf58476d1ce4e5b9
        x = (x ^ (x >> 27)) &* 0x94d049bb133111eb
        return Float((x ^ (x >> 31)) >> 40) / Float(1 << 23) * 0.25 - 0.25
    }
    static func bar(_ bpm: Double, _ kind: Int, _ base: Double) -> [Float] {
        let beat = 60 / bpm, count = Int((4 * beat * 44_100).rounded())
        var seed = UInt32(kind + 7)
        return (0..<count).map { i in
            let t = Double(i) / 44_100, at = t.truncatingRemainder(dividingBy: beat), half = t.truncatingRemainder(dividingBy: beat / 2), n = Int(t / beat)
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5
            let noise = Double(seed) / Double(UInt32.max) - 0.5
            let kick = kind < 2 ? 0.7 * exp(-at * 14) * sin(2 * .pi * (50 * at + 6 * (1 - exp(-at * 40)))) : 0
            let snare = kind < 2 && n % 2 == 1 ? 0.45 * noise * exp(-at * 16) : 0
            let hat = kind != 3 ? 0.22 * noise * exp(-half * 45) : 0
            let bass = kind == 0 ? 0.3 * sin(2 * .pi * base * t) * (1 - exp(-at * 12)) : 0
            let pad = 0.12 * (sin(2 * .pi * base * 4 * t) + sin(2 * .pi * base * 6 * t)) * (kind >= 2 ? 1.4 : 0.6)
            return Float(kick + snare + hat + bass + pad)
        }
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        StudioRack.stepping = true
        StudioFrames.shared.watched = false
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        UserDefaults.standard.setVolatileDomain([EQMode.key: "EQ"], forName: UserDefaults.argumentDomain)
        let home = try Fixture(20), lib = try home.library()
        lib.setCount(4)
        let decks = lib.visible
        for deck in decks { deck.connect(decks) }
        let rig = try SlipRig(decks)
        try sound(rig)
        try keys(rig)
        for deck in decks { deck.eject() }
        try looks(rig, lib, CommandLine.arguments.last!)
        try? FileManager.default.removeItem(at: home.folder)
        try? FileManager.default.removeItem(at: rig.folder)
        UserDefaults.standard.removePersistentDomain(forName: domain)
        print("late chunks", rig.late)
        print(rig.failures == 0 ? "ALL PASS" : "\(rig.failures) FAILED")
        exit(rig.failures == 0 ? 0 : 1)
    }

    @MainActor static func sound(_ rig: SlipRig) throws {
        let long = 300, noise = try rig.song("noise", long) { from, to, count in for i in 0..<count { to[i] = hiss(from + i) } }
        let a = rig.decks[0], b = rig.decks[1]
        var gain: Float = 0
        func off(_ at: Double) -> Double {
            let count = 8192, first = Int((at * 44_100).rounded()) - count, heard = rig.out.suffix(count)
            var top: Float = 0, low: Float = 0
            for (i, x) in heard.enumerated() { let want = hiss(first + i); top += x * want; low += want * want }
            gain = top / low
            var most: Float = 0
            for (i, x) in heard.enumerated() { most = max(most, abs(x - gain * hiss(first + i))) }
            return gain > 0.1 ? Double(most / gain) : 9
        }
        var began = 0, start = 0.0
        func fresh(_ at: Double = 10, quantize: Bool = true, waits: Bool = true, loops: CueLoops? = nil) {
            a.eject()
            rig.load(a, noise, Double(long), loops: loops)
            UserDefaults.standard.set(waits, forKey: "studio.cueWaits")
            if a.quantize != quantize { a.toggleQuantize() }
            a.toggleSlip()
            a.seek(at)
            rig.out.removeAll(keepingCapacity: true)
            rig.run(0.1)
            began = rig.out.count
            start = at
            a.playPause()
            rig.run(1.1)
        }
        let lag = Int((0.00125 * 44_100).rounded())
        var there: Double { start + Double(rig.out.count - began - lag) / 44_100 }
        func back(_ name: String, settle: Double = 0.4) {
            rig.run(settle)
            let far = off(there)
            rig.check("\(name): back on the sample", far < 1e-3 && abs(a.position - there) < 0.02 && a.clock.under.value == nil && a.sounds,
                      "off \(far) at \(a.position) want \(there) under \(String(describing: a.clock.under.value)) plays \(a.sounds) loop \(String(describing: a.loopRange))")
        }
        func away(_ name: String) {
            rig.check("\(name): the silent song shows", a.clock.under.value.map { abs($0 - there) < 0.02 } == true && off(there) > 0.1, "under \(String(describing: a.clock.under.value)) want \(there) off \(off(there))")
        }

        fresh(); back("plain song", settle: 0.1)

        a.playPause(); rig.run(1.3)
        away("pause")
        rig.check("pause is silent and the deck shows play", a.playing && !a.sounds && rig.out.suffix(20_000).allSatisfy { $0 == 0 } && a.isMaster)
        a.playPause(); back("pause")

        for (name, start, stop) in [("4 beat loop", { a.loop(4) }, { a.toggleLoop() }), ("roll", { a.loop(0.5) }, { a.toggleLoop() }), ("loop button", { a.toggleBeats() }, { a.toggleBeats() })] as [(String, () -> Void, () -> Void)] {
            fresh(); a.resizeLoop(0.125); start(); rig.run(3.3); away(name)
            rig.check("\(name) loops", a.loopRange?.contains(a.position) == true)
            stop(); back(name)
        }
        fresh(); a.loop(4); rig.run(2.4); a.loop(1); rig.run(0.7); a.loop(0.5); rig.run(0.9); a.resizeLoop(2); rig.run(0.6); a.loop(a.loopBeats); back("resized loop")
        fresh(); a.loop(4); rig.run(1); a.loop(4); back("loop left before it turned")

        for (name, quantize, waits) in [("cue that waits", true, true), ("cue at once", true, false), ("cue without quantize", false, true)] {
            fresh(10.013, quantize: quantize, waits: waits); a.trigger("C"); rig.run(1.37); away(name)
            rig.check("\(name) plays the cue", a.silent.pad == "C" && abs(a.position - 60.5) < 1.6 && a.position > 60.4, "\(a.position)")
            a.release("C"); back(name)
        }
        fresh(10.013); a.trigger("C"); rig.run(0.02); a.release("C"); rig.check("a short tap leaves nothing waiting", a.queued == nil); back("short tap")
        fresh(); a.trigger("C"); rig.run(0.9); a.trigger("B"); rig.run(0.9); a.release("C"); rig.run(0.3)
        rig.check("the first pad does not end the second", a.silent.pad == "B" && a.position > 39 && a.position < 43, "\(a.position)")
        a.release("B"); back("two pads")
        let saved = CueLoops(hot: ["B": .init(end: 42, beats: 4)])
        fresh(loops: saved); a.trigger("B"); rig.run(5); away("saved loop")
        rig.check("saved loop runs", a.loopRange == 40..<42 && (40..<42).contains(a.position), "\(String(describing: a.loopRange)) \(a.position)")
        a.release("B"); rig.check("the loop ends with the pad", a.loopRange == nil); back("saved loop")
        fresh(loops: CueLoops(active: .init(at: 12, end: 13, beats: 2))); rig.run(4.2); away("active loop"); a.toggleLoop(); back("active loop")
        fresh(); a.loop(4); rig.run(2.5); a.toggleLoop(); rig.run(3); a.reloop(); rig.run(2.2); away("reloop"); a.reloop(); back("reloop")
        fresh(); a.loop(4); rig.run(3); a.playPause(); rig.run(1); rig.check("a pause in a loop rests", !a.sounds && a.loopRange != nil)
        a.playPause(); rig.run(1.3); rig.check("and goes on in the loop", a.loopRange?.contains(a.position) == true && a.clock.under.value != nil); a.toggleLoop(); back("pause in a loop")
        fresh(); a.playPause(); rig.run(0.7); a.trigger("C"); rig.run(0.8)
        rig.check("a pad plays out of the pause", a.sounds && abs(a.position - 61.3) < 0.05, "\(a.position)"); a.release("C"); back("pad out of a pause")
        fresh(); a.playPause(); rig.run(0.5); a.loop(2); rig.run(0.5); a.playPause(); rig.run(1.7)
        rig.check("a loop set in the pause runs", a.loopRange?.contains(a.position) == true, "\(a.position) \(String(describing: a.loopRange))"); a.toggleLoop(); back("loop set in a pause")
        fresh(); a.trigger("C"); rig.run(0.8); a.playPause(); rig.run(0.5); a.release("C"); rig.run(0.5); rig.check("still paused after the pad", !a.sounds); a.playPause(); back("pause with a pad")

        func swing(_ speed: Double, _ seconds: Double) {
            for _ in 0..<Int(seconds * 44_100 / 512) { a.roll(by: speed * 512 / 44_100, at: StudioRack.host); rig.run(512 / 44_100) }
        }
        fresh(); a.grip(at: StudioRack.host); swing(-1.6, 1.2); away("scratch"); a.ungrip(throwing: 0.4, within: 0.03, at: StudioRack.host); back("scratch")
        fresh(); a.grip(at: StudioRack.host); swing(-5, 0.4); a.ungrip(throwing: -6, within: 0.12, thrown: true, at: StudioRack.host); rig.run(0.1)
        rig.check("a thrown platter spins out first", a.clock.under.value != nil); back("backspin", settle: 1.6)
        fresh(); a.loop(4); rig.run(3); a.grip(at: StudioRack.host); swing(2, 0.5); a.ungrip(at: StudioRack.host); rig.run(0.5)
        rig.check("a scratch in a loop goes back into the loop", a.loopRange?.contains(a.position) == true && a.clock.under.value != nil); a.toggleLoop(); back("scratch in a loop")

        fresh(); a.loop(4); rig.run(200); away("200 s loop")
        let under = a.clock.under.value ?? 0
        rig.check("the return point and 20 s after it are in memory", [0.0, 1, 5, 10, 20].allSatisfy { a.player?.reel?.ready(under + $0) == true })
        a.toggleLoop(); back("200 s loop", settle: 0.2)
        fresh(); a.playPause(); rig.run(120)
        let before = a.clock.under.value ?? 0
        RunLoop.main.run(until: Date().addingTimeInterval(9.5))
        rig.run(1)
        rig.check("the sound engine stays awake in a long pause", (a.clock.under.value ?? 0) - before > 0.95, "\((a.clock.under.value ?? 0) - before)")
        a.playPause(); back("long pause", settle: 0.2)

        fresh(); a.jump(8); rig.run(0.5); rig.check("a beat jump moves the song", abs(a.position - there - 4) < 0.02 && a.clock.under.value == nil, "\(a.position)")
        fresh(); a.loop(4); rig.run(3); a.jump(32); rig.run(0.5); let moved = a.position; rig.run(1)
        rig.check("a jump out of a loop moves the song", a.loopRange == nil && a.clock.under.value == nil && abs(a.position - moved - 1) < 0.02 && moved > 26, "\(moved) \(a.position)")
        fresh(); a.playPause(); rig.run(0.5); a.seek(50); rig.run(0.2); rig.check("a jump in the pause is a real pause", !a.playing && a.position == 50 && a.clock.under.value == nil, "\(a.playing) \(a.position)")
        fresh(); a.loop(4); rig.run(3); a.toggleSlip(); rig.run(1); rig.check("slip off stays where it sounds", a.loopRange?.contains(a.position) == true && a.clock.under.value == nil && a.playing)
        a.toggleLoop(); rig.run(0.5); rig.check("and leaves the loop as usual", a.position < 15, "\(a.position)")
        fresh(); a.playPause(); rig.run(0.5); a.toggleSlip(); rig.check("slip off in the pause is a real pause", !a.playing && !a.silent.on)
        fresh(); a.cueDown(); rig.check("CUE ends the song", !a.playing && a.clock.under.value == nil && a.silent.on); a.cueUp()
        fresh(); a.pause(); a.seek(20); a.trigger("B"); rig.run(0.6); rig.check("a held pad on a paused deck previews as before", a.held == "B" && a.silent.pad == nil && a.playing)
        a.release("B"); rig.check("and returns to the cue", !a.playing && a.position == 40)
        fresh(298.2); a.loop(1); rig.run(3); rig.check("a loop holds while the song ends underneath", a.sounds); a.toggleLoop(); rig.run(0.2); rig.check("then the song is over", !a.playing && a.position == 0, "\(a.position)")
        fresh(298.2); a.playPause(); rig.run(3); a.playPause(); rig.run(0.2); rig.check("the same after a pause", !a.playing && a.position == 0)
        rig.load(a, noise, Double(long)); rig.check("a new song turns slip off", !a.silent.on)

        fresh(); a.loop(4); rig.run(2.6)
        rig.load(b, noise, Double(long)); b.load(id: a.id, title: "", artist: "", key: "8A", genre: "", path: noise, duration: Double(long), bpm: 120, first: 0, hot: ["A": 20], memory: [0])
        b.double(from: a); rig.run(0.5)
        rig.check("a double takes slip and the silent song along", b.silent.on && b.clock.under.value.map { abs($0 - there) < 0.02 } == true && abs(b.position - a.position) < 0.001, "\(String(describing: b.clock.under.value)) \(there)")
        a.pause(); b.toggleLoop(); rig.run(0.5); rig.check("the double returns by itself", abs(b.position - there) < 0.02 && b.clock.under.value == nil, "\(b.position) \(there)")
        b.eject()

        for (name, act, end) in [("pause", { b.playPause() }, { b.playPause() }), ("loop", { b.loop(4) }, { b.toggleLoop() }), ("half beat loop", { b.loop(0.5) }, { b.toggleLoop() }),
                                 ("pad", { b.trigger("C") }, { b.release("C") }), ("scratch", { b.grip(at: StudioRack.host) }, { b.ungrip(at: StudioRack.host) })] as [(String, () -> Void, () -> Void)] {
            for lead in [false, true] {
                a.eject(); b.eject()
                rig.load(a, noise, Double(long)); rig.load(b, noise, Double(long), bpm: 126, hot: ["C": 60 * 60 / 126.0])
                a.setMaster()
                if !b.synced { b.toggleSync() }
                b.toggleSlip()
                a.seek(10); b.seek(12)
                a.playPause(); rig.run(0.6); b.playPause(); rig.run(1.5)
                if lead { b.setMaster(); rig.run(0.5) }
                let other = lead ? a : b
                rig.check("\(name) \(lead ? "as master" : "as follower"): locked at first", other.synced && other.syncState == .locked, "\(other.syncState)")
                (rig.states, rig.watched) = ([], name == "scratch" && !lead ? nil : other)
                act(); rig.run(1.2)
                a.setTempo(a.rate * 1.02); rig.run(1.6); a.setTempo(a.rate / 1.05); rig.run(1.3)
                let still = b.isMaster == lead && (name != "pause" || !b.sounds)
                end(); rig.run(0.6)
                rig.watched = nil
                let gap = ((b.song / b.beat) - (a.song / a.beat)).remainder(dividingBy: 1)
                rig.check("\(name) \(lead ? "as master" : "as follower"): on the beat through two tempo changes", still && other.syncState == .locked && abs(gap) < 1e-3 && !rig.states.contains(StudioLock.drift.rawValue) && b.clock.under.value == nil,
                          "gap \(gap) state \(other.syncState) seen \(rig.states) under \(String(describing: b.clock.under.value)) still \(still)")
                a.pause(); b.pause()
            }
        }
        UserDefaults.standard.removeObject(forKey: "studio.cueWaits")
    }

    @MainActor static func keys(_ rig: SlipRig) throws {
        let path = try rig.song("keys", 60) { from, to, count in for i in 0..<count { to[i] = hiss(from + i) } }
        let d = rig.decks
        for deck in d { deck.eject() }
        rig.load(d[0], path, 60)
        d[0].setMaster()
        d[0].toggleKeySync()
        rig.check("the master says so", !d[0].keySynced && d[0].error == "This deck is the master")
        rig.load(d[1], path, 60, bpm: 126, key: "")
        d[1].toggleKeySync()
        rig.check("no light on the master or without a key", d[0].keyFit == .unknown && d[1].keyFit == .unknown)
        rig.check("a song without a key says so", !d[1].keySynced && d[1].error == "This track has no key" && d[1].keyShift == 0)
        d[0].updateInfo(key: "", genre: "")
        d[1].updateInfo(key: "3B", genre: "")
        d[1].toggleKeySync()
        rig.check("a master without a key says so", !d[1].keySynced && d[1].error == "The master track has no key")
        let names = (1...12).flatMap { ["\($0)A", "\($0)B"] }
        func near(_ x: String, _ y: String) -> Bool { [0, 1, 11].contains(((Int(x.dropLast()) ?? 0) - (Int(y.dropLast()) ?? 5) + 12) % 12) }
        var wrong = [String](), dim = [String](), most = 0.0
        for lead in names { for own in names {
            d[0].updateInfo(key: lead, genre: "")
            d[1].updateInfo(key: own, genre: "")
            d[1].setKey(semitones: 0)
            if d[1].keyFit != (near(own, lead) ? .fits : .apart) || d[0].keyFit != .unknown { dim.append("\(own) to \(lead) \(d[1].keyFit)") }
            d[1].toggleKeySync()
            if d[1].keyFit != .locked { dim.append("\(own) to \(lead) not locked") }
            let sounds = CueKernel.camelot(own, shift: d[1].semitones) ?? ""
            most = max(most, abs(d[1].keyShift))
            if !d[1].keySynced || !near(sounds, lead) || near(own, lead) && d[1].keyShift != 0 { wrong.append("\(own) to \(lead) \(d[1].keyShift)") }
            d[1].toggleKeySync()
            if d[1].keyFit != .fits { dim.append("\(own) to \(lead) not lit after") }
        } }
        rig.check("the light is right for 576 pairs", dim.isEmpty, "\(dim.prefix(5))")
        rig.check("576 pairs fit within 2 semitones", wrong.isEmpty && most == 2, "\(wrong.prefix(5)) \(most)")
        func set(_ lead: String, _ own: String) {
            d[0].updateInfo(key: lead, genre: ""); d[1].updateInfo(key: own, genre: "")
            for deck in d.prefix(2) { deck.setKey(semitones: 0); deck.setTempo(1); if !deck.keyLock { deck.toggleKeyLock() } }
        }
        set("8A", "3A")
        d[1].toggleKeyLock(); d[1].toggleKeySync()
        rig.check("key sync turns master tempo on", d[1].keyLock && d[1].keySynced && d[1].keyShift == 1 && d[1].sounding == "10A" || d[1].keyShift == -1, "\(d[1].keyShift) \(d[1].sounding)")
        d[1].toggleKeySync()
        rig.check("a second press keeps the key", !d[1].keySynced && d[1].keyShift != 0)
        d[1].setKey(semitones: 0)
        d[1].toggleKeySync(); d[1].setKey(semitones: 0)
        rig.check("the key set by hand lets go", !d[1].keySynced && d[1].keyShift == 0)
        d[1].toggleKeySync(); d[1].toggleKeyLock()
        rig.check("master tempo off lets go", !d[1].keySynced && !d[1].keyLock)
        set("8A", "8A"); d[1].toggleKeySync(); d[0].setKey(semitones: 3)
        rig.check("it follows a shifted master", d[1].keySynced && d[1].keyShift != 0 && near(d[1].sounding, d[0].sounding), "\(d[1].sounding) \(d[0].sounding)")
        d[0].setKey(semitones: 0); let kept = d[1].keyShift
        rig.check("and the master back again", near(d[1].sounding, "8A"), "\(kept) \(d[1].sounding)")
        set("8A", "8A"); d[1].toggleKeySync(); d[0].toggleKeyLock(); d[0].setTempo(1.13)
        rig.check("tempo without master tempo counts", d[0].semitones == 2 && near(d[1].sounding, d[0].sounding), "\(d[1].sounding) \(d[0].sounding)")
        set("8A", "9A")
        rig.check("a fitting song is lit", d[1].keyFit == .fits)
        d[0].setKey(semitones: 3)
        rig.check("the light goes out when the master's key moves", d[1].keyFit == .apart)
        d[0].setKey(semitones: 0); d[1].toggleKeyLock(); d[1].setTempo(1.13)
        rig.check("and when the tempo moves the key", d[1].keyFit == .apart, "\(d[1].sounding) \(d[1].keyFit)")
        d[1].setTempo(1); d[1].toggleKeyLock(); d[1].setMaster()
        rig.check("the light goes to the other deck with the master", d[0].keyFit == .fits && d[1].keyFit == .unknown, "\(d[0].keyFit) \(d[1].keyFit)")
        d[0].setMaster(); d[1].toggleKeySync(); d[1].setMaster()
        rig.check("a locked deck that leads keeps a quiet lock", d[1].keySynced && d[1].keyFit == .waits && d[0].keyFit == .fits, "\(d[1].keyFit) \(d[0].keyFit)")
        d[0].setMaster()
        rig.check("and locks again behind the next master", d[1].keyFit == .locked)
        d[1].toggleKeySync()
        rig.load(d[2], path, 60, key: "9B"); d[1].eject()
        rig.check("the other decks keep their light", d[2].keyFit == .fits && d[0].keyFit == .unknown, "\(d[2].keyFit)")
        d[2].eject(); rig.load(d[1], path, 60, key: "3A")
        rig.check("a new song sets the light", d[1].keyFit == .apart)
        set("8A", "8A")
        rig.load(d[2], path, 60, key: "2A"); rig.load(d[3], path, 60, key: "5B")
        for deck in d[1...] where !deck.keySynced { deck.toggleKeySync() }
        rig.check("four decks fit the master", d[1...].allSatisfy { $0.keySynced && near($0.sounding, "8A") }, "\(d.map(\.sounding))")
        d[2].setMaster()
        rig.check("a new master is followed", d[2].isMaster && [d[1], d[3]].allSatisfy { near($0.sounding, d[2].sounding) }, "\(d.map(\.sounding))")
        rig.load(d[3], path, 60, key: "11B")
        rig.check("the next song on the deck is matched", d[3].keySynced && near(d[3].sounding, d[2].sounding), "\(d.map(\.sounding))")
    }

    @MainActor static func looks(_ rig: SlipRig, _ lib: Library, _ out: String) throws {
        let kinds = [2, 1, 0, 0, 3, 2, 0, 0, 1, 2]
        func music(_ name: String, _ base: Double) throws -> String {
            let bars = (0...3).map { bar(174, $0, base) }, size = bars[0].count, total = 232 * 44_100
            return try rig.song(name, 232) { from, to, count in
                for i in 0..<count { let at = from + i, part = min(9, at * 10 / total); to[i] = bars[kinds[part]][at % size] }
            }
        }
        let d = rig.decks
        for deck in d where deck.keySynced { deck.toggleKeySync() }
        for (n, deck) in d.enumerated() {
            let drop = Double(Int((232.0 / 10 * 2) * 174 / 240)) * 240 / 174
            rig.load(deck, try music("song\(n)", 46 + Double(n) * 9), 232, bpm: 174, key: ["8A", "3B", "9A", "5A"][n],
                     hot: ["A": 0, "B": drop / 2, "C": drop, "D": drop + 60, "E": drop + 88], title: "Track \(n + 1)")
        }
        rig.check("waveforms", { let end = Date().addingTimeInterval(30); while !d.allSatisfy(\.waveReady) && Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }; return d.allSatisfy(\.waveReady) }())
        struct Host: View {
            let decks: [Deck]
            @State private var active = 1
            var body: some View { DeckPanel(decks: decks, active: $active).background(.black).studioFocusBoundary {} }
        }
        func shot(_ name: String, _ count: Int, _ width: Double) throws {
            let stage = Rig(Host(decks: Array(d.prefix(count))).preferredColorScheme(.dark), NSSize(width: width, height: DeckPanel.height))
            let end = Date().addingTimeInterval(1.2)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)); stage.root.layoutSubtreeIfNeeded(); CATransaction.flush() }
            let area = stage.root.bounds.size
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(area.width * 2), pixelsHigh: Int(area.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = area
            stage.root.cacheDisplay(in: stage.root.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
            print("wrote", name, Int(area.width), Int(area.height))
        }
        d[0].setMaster()
        for deck in d { deck.seek((deck.hot["C"] ?? 40) + 4 * deck.beat) }
        try shot("two-off", 2, 1500)
        d[1].toggleSync(); if !d[1].synced { d[1].toggleSync() }
        if !d[1].keySynced { d[1].toggleKeySync() }
        for deck in d.prefix(2) { deck.toggleSlip(); deck.playPause() }
        rig.run(2.8); d[0].loop(4); rig.run(4.1)
        d[1].playPause(); rig.run(1.2)
        try shot("two", 2, 1500)
        try shot("two-narrow", 2, 1120)
        UserDefaults.standard.set(WaveShape.half.rawValue, forKey: WaveShape.key)
        try shot("two-half", 2, 1500)
        UserDefaults.standard.removeObject(forKey: WaveShape.key)
        d[2].toggleSlip()
        for deck in d.suffix(2) { deck.playPause() }
        rig.run(2); d[2].trigger("D"); rig.run(1)
        for (name, width) in [("four", 1500.0), ("four-wide", 1800), ("four-narrow", 1120)] { try shot(name, 4, width) }
        d[2].release("D")
        for deck in d { deck.pause() }

        for deck in d {
            rig.load(deck, rig.folder.appendingPathComponent("song0.wav").path, 232, bpm: 174)
            if deck.keySynced { deck.toggleKeySync() }
        }
        d[0].setMaster()
        let window = SlipWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.setFrameOrigin(NSPoint(x: -30000, y: -30000))
        NSApplication.slipBench = window
        method_exchangeImplementations(class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.mainWindow))!, class_getInstanceMethod(NSApplication.self, #selector(NSApplication.slipMain))!)
        let map = SplitKeys()
        func key(_ code: UInt16, _ text: String, _ flags: NSEvent.ModifierFlags = [], up: Bool = true) -> Bool {
            window.orderBack(nil)
            func event(_ type: NSEvent.EventType) -> NSEvent {
                NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                 characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)!
            }
            let took = map.handle(event(.keyDown), lib)
            if up { _ = map.handle(event(.keyUp), lib) }
            return took
        }
        let (x, y) = (d[0], d[1])
        x.playPause()
        rig.run(0.5)
        rig.check("Z leaves slip alone", key(6, "z") && !x.silent.on && !y.silent.on)
        x.setSlip(true); y.setSlip(true); rig.run(0.1)
        rig.check("/ too", key(44, "/") && x.silent.on && y.silent.on)
        rig.check("a hot cue key is held", key(18, "1", up: false) && x.silent.pad == "A" && key(18, "1") && x.silent.pad == nil)
        x.pause()
        rig.check("with four decks Control Shift 9 is key sync on deck 2", key(25, "(", [.shift, .control]) && y.keySynced && !x.keySynced, "\(y.error ?? "")")
        y.toggleKeySync()
        lib.setCount(2)
        rig.check("and with two decks", key(25, "(", [.shift, .control]) && y.keySynced, "\(y.error ?? "")")
        rig.check("Control Shift 4 is key sync on deck 1", key(21, "$", [.shift, .control]) && !x.keySynced && x.error == "This deck is the master", "\(x.error ?? "")")
        rig.check("the keys are on the shortcuts page", ["30e3", "31e3"].allSatisfy { KeyboardPlan.named[$0] != nil } && ["30e2", "31e2"].allSatisfy { KeyboardPlan.named[$0] == nil })
    }
}

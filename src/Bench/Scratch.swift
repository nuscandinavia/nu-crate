import AppKit
import AVFoundation
import StudioKit

@main struct ScratchBench {
    static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("scratch-\(getpid())")
    static let rate = 44_100.0
    @MainActor static var failed = 0
    @MainActor static var decks = [Deck]()
    @MainActor static var out = [[Float](), [Float]()]
    @MainActor static var moves = [(host: UInt64, act: @MainActor (UInt64) -> Void)]()

    @MainActor static func expect(_ name: String, _ pass: Bool, _ note: @autoclosure () -> String = "") {
        if !pass { failed += 1 }
        print(pass ? "ok  " : "FAIL", name, note())
    }
    static func write(_ url: URL, _ sides: [[Float]], bits: Int) throws {
        let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2)!
        let file = try AVAudioFile(forWriting: url, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: rate, AVNumberOfChannelsKey: 2,
                                                               AVLinearPCMBitDepthKey: bits, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false])
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(sides[0].count))!
        buffer.frameLength = buffer.frameCapacity
        for side in 0...1 { sides[side].withUnsafeBufferPointer { buffer.floatChannelData![side].update(from: $0.baseAddress!, count: $0.count) } }
        try file.write(from: buffer)
    }
    static func song(_ name: String, _ seconds: Double, _ wave: (Double) -> Float) throws -> String {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(name + ".wav"), side = (0..<Int(seconds * rate)).map { wave(Double($0) / rate) }
        try write(url, [side, side], bits: 24)
        return url.path
    }
    static func drums(_ t: Double) -> Float {
        let beat = 60 / 100.0, at = t.truncatingRemainder(dividingBy: beat * 4), step = beat / 4
        func noise(_ t: Double) -> Double {
            var x = UInt64(bitPattern: Int64(t * rate)) &* 0x9E37_79B9_7F4A_7C15
            x = (x ^ (x >> 29)) &* 0xBF58_476D_1CE4_E5B9
            return Double(x >> 40) / Double(1 << 23) - 1
        }
        var sum = 0.0
        for hit in [0.0, 6, 10] where at >= hit * step {
            let s = at - hit * step
            sum += 0.75 * exp(-s / 0.11) * sin(2 * .pi * (48 * s + 2.4 * (1 - exp(-s / 0.022))))
        }
        for hit in [4.0, 12] where at >= hit * step {
            let s = at - hit * step
            sum += 0.42 * exp(-s / 0.06) * noise(t) + 0.3 * exp(-s / 0.05) * sin(2 * .pi * 190 * s)
        }
        for hit in 0..<8 where at >= Double(hit * 2) * step {
            let s = at - Double(hit * 2) * step
            sum += 0.16 * exp(-s / 0.018) * (noise(t) - noise(t - 1 / rate))
        }
        return Float(tanh(sum * 1.1) * 0.8)
    }
    static func rms(_ x: ArraySlice<Float>) -> Double { sqrt(x.reduce(0) { $0 + Double($1) * Double($1) } / Double(max(1, x.count))) }
    static func jump(_ x: ArraySlice<Float>) -> Float { zip(x, x.dropFirst()).map { abs($0 - $1) }.max() ?? 0 }

    @MainActor static func after(_ seconds: Double, _ act: @escaping @MainActor (UInt64) -> Void) {
        moves.append((StudioRack.host + AVAudioTime.hostTime(forSeconds: seconds), act))
    }
    @MainActor static func turn(_ deck: Deck, from: Double, for seconds: Double, every poll: Double = 0.002, steps: Double = 2944, _ angle: @escaping (Double) -> Double) {
        var last = (angle(0) * steps / 1.8).rounded(.down)
        for n in 1...Int(seconds / poll) {
            let now = (angle(Double(n) * poll) * steps / 1.8).rounded(.down), by = (now - last) * 1.8 / steps
            if by != 0 { after(from + Double(n) * poll) { deck.roll(by: by, at: $0) } }
            last = now
        }
    }
    @discardableResult @MainActor static func run(_ seconds: Double, _ each: (() -> Void)? = nil) -> ArraySlice<Float> {
        let from = out[0].count
        moves.sort { $0.host < $1.host }
        for n in 0..<Int((seconds * rate / 512).rounded()) {
            let now = StudioRack.host
            while let next = moves.first, next.host <= now {
                moves.removeFirst()
                next.act(next.host)
            }
            each?()
            let part = StudioRack.shared.render(512)
            for side in 0...1 { out[side] += part[side] }
            for deck in decks where deck.moving { deck.tick(host: StudioRack.host) }
            if n % 86 == 85 { for deck in decks { deck.player?.feed() } }
        }
        return out[0][from...]
    }
    @MainActor static func fresh(_ path: String, _ seconds: Double, at t: Double, playing: Bool) -> Deck {
        for deck in decks { deck.pause() }
        moves = []
        let deck = decks[0]
        deck.load(id: path, title: "", artist: "", key: "", genre: "", path: path, duration: seconds, bpm: 100, first: 0, hot: ["A": 12], memory: [])
        deck.seek(t)
        if playing { deck.playPause() }
        run(0.3)
        return deck
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        saved.set(0, forKey: "studio.headroom")
        Recorder.folder = folder.appendingPathComponent("Recordings")
        StudioRack.stepping = true
        StudioRack.deviceRate = rate
        StudioRack.shared.change(rate: rate)
        decks = [Deck(number: 1), Deck(number: 2)]
        for deck in decks { deck.connect(decks) }
        let tone = try song("tone", 60) { Float(0.4 * sin(2 * .pi * 300 * $0)) }
        let long = try song("long", 420) { Float(0.4 * sin(2 * .pi * 300 * $0)) }
        let loop = try song("drums", 40, drums)
        try app(tone, long)
        if let place = CommandLine.arguments.drop(while: { $0 != "--preview" }).dropFirst().first { try example(loop, URL(fileURLWithPath: place)) }
        print("failed", failed)
        saved.removePersistentDomain(forName: domain)
        try? FileManager.default.removeItem(at: folder)
        exit(failed == 0 ? 0 : 1)
    }

    @MainActor static func app(_ tone: String, _ long: String) throws {
        let full = 0.4 / sqrt(2)
        for (lock, tempo) in [(true, 1.0), (true, 1.06), (false, 0.94)] {
            let name = "\(lock ? "key lock" : "vinyl pitch") at \(tempo)"
            let deck = fresh(tone, 60, at: 20, playing: true)
            if deck.keyLock != lock { deck.toggleKeyLock() }
            deck.setTempo(tempo)
            let play = run(0.6).suffix(Int(0.3 * rate)), usual = jump(play)
            after(0.1) { deck.grip(at: $0) }
            let stop = run(0.6)
            expect("\(name): a still hand is silence", stop.suffix(Int(0.35 * rate)).allSatisfy { $0 == 0 } && jump(stop) < usual * 1.2, "\(jump(stop)) \(usual)")
            let from = deck.position
            turn(deck, from: 0.05, for: 0.8) { 0.25 * sin(2 * .pi * 2.5 * $0) }
            let moved = run(1.2)
            expect("\(name): a moving hand is heard", rms(moved.dropFirst(Int(0.15 * rate)).prefix(Int(0.6 * rate))) > full * 0.8, "\(rms(moved.dropFirst(Int(0.15 * rate)).prefix(Int(0.6 * rate))))")
            expect("\(name): back where it began", abs(deck.position - from) < 1.8 / 2944 * 1.01, "\(deck.position - from)")
            after(0.05) { deck.ungrip(throwing: 0, within: 0.12, at: $0) }
            let free = run(1.5), end = free.suffix(Int(0.4 * rate))
            expect("\(name): letting go plays on", deck.playing && !deck.gripped && abs(rms(end) - rms(play)) < 0.01 && jump(free) < usual * 1.25, "\(rms(end)) \(rms(play)) \(jump(free)) \(usual)")
            expect("\(name): at its own tempo", abs(deck.position - from - (1.5 - 0.05 - 0.12) * tempo) < 0.04, "\(deck.position - from)")
        }

        var deck = fresh(tone, 60, at: 20, playing: false)
        after(0.05) { deck.grip(at: $0); deck.player?.setMeter(true) }
        turn(deck, from: 0.1, for: 0.5) { $0 }
        var peak: Float = 0
        let still = run(0.6) { peak = max(peak, deck.player?.reading.left.peak ?? 0) }
        after(0.02) { deck.ungrip(throwing: 1, within: 0.12, at: $0) }
        let rest = run(1.5)
        expect("a paused deck sounds under the hand", rms(still.suffix(Int(0.3 * rate))) > full * 0.95, "\(rms(still.suffix(Int(0.3 * rate))))")
        expect("the meters move with it", peak > 0.2, "\(peak)")
        expect("and stays paused", !deck.playing && !deck.moving && rest.suffix(Int(0.5 * rate)).allSatisfy { $0 == 0 } && abs(deck.position - 20.62) < 0.02, "\(deck.position)")
        deck.playPause()
        let on = run(0.5)
        expect("play starts from there", deck.playing && abs(deck.position - 21.12) < 0.03 && rms(on.suffix(8000)) > full * 0.95, "\(deck.position)")

        deck.volume = 0
        run(0.2)
        after(0) { deck.grip(at: $0) }
        turn(deck, from: 0.01, for: 0.4) { -2 * $0 }
        expect("the fader still closes it", run(0.5).suffix(15000).allSatisfy { $0 == 0 })
        deck.volume = 1
        deck.filter = -0.9
        turn(deck, from: 0.01, for: 0.6) { 6 * $0 }
        let dull = run(0.6).suffix(8000)
        expect("the filter still filters it", rms(dull) < full * 0.5, "\(rms(dull))")
        deck.filter = 0
        deck.eq = StudioEQ(high: 0, mid: 0, low: -24)
        turn(deck, from: 0.01, for: 0.6) { -0.3 * $0 }
        let thin = run(0.6).suffix(8000)
        expect("the EQ still works on it", rms(thin) < full * 0.5, "\(rms(thin))")
        deck.eq = StudioEQ()
        deck.ungrip()

        deck = fresh(tone, 60, at: 11.9, playing: true)
        deck.loop(4)
        run(0.2)
        after(0) { deck.grip(at: $0) }
        turn(deck, from: 0.01, for: 1) { -7 * $0 }
        var inside = true
        run(1.2) { inside = inside && deck.loopRange.map { $0.contains(deck.position) } == true }
        expect("a scratch stays in its loop", inside, "\(deck.position)")
        deck.trigger("A")
        run(0.3)
        expect("a hot cue under the hand moves the record", deck.gripped && deck.playing && abs(deck.position - 12) < 1.3, "\(deck.position)")
        deck.pause()
        turn(deck, from: 0.01, for: 0.3) { $0 }
        let paused = run(0.4)
        expect("pause under the hand keeps the hand", deck.gripped && !deck.playing && rms(paused.dropFirst(5000).prefix(6000)) > full * 0.9)
        deck.playPause()
        let place = deck.position
        run(0.2)
        expect("play under the hand waits", deck.playing && deck.gripped && deck.position == place)
        deck.ungrip()
        run(0.5)
        expect("and starts when it lets go", deck.position > place + 0.3, "\(deck.position - place)")
        deck.grip()
        run(0.1)
        deck = fresh(tone, 60, at: 30, playing: false)
        expect("a new song is free of the hand", !deck.gripped && !deck.moving && deck.position == 30, "\(deck.position)")

        deck = fresh(tone, 60, at: 0.5, playing: true)
        after(0) { deck.grip(at: $0) }
        turn(deck, from: 0.01, for: 0.5) { -6 * $0 }
        let front = run(0.8)
        expect("the start of the song is a stop", deck.position == 0 && front.suffix(4000).allSatisfy { $0 == 0 }, "\(deck.position)")
        turn(deck, from: 0.01, for: 2) { 40 * $0 }
        run(2.2)
        expect("so is the end", abs(deck.position - 60) < 0.001 && deck.playing, "\(deck.position)")
        deck.ungrip()
        run(0.3)
        expect("and there the song ends", !deck.playing && deck.position == 0, "\(deck.position)")

        for (from, speed) in [(300.0, -30.0), (100.0, 30.0)] {
            deck = fresh(long, 420, at: 10, playing: true)
            deck.seek(from)
            var missing = 0, seen = 0
            after(0.05) { deck.grip(at: $0) }
            turn(deck, from: 0.06, for: 1.5, every: 0.004) { speed * $0 }
            let clock = Date()
            run(1.6) {
                seen += 1
                while Date().timeIntervalSince(clock) < Double(seen) * 512 / rate { usleep(500) }
                if deck.player?.reel?.holds(deck.position) != true { missing += 1 }
            }
            expect("30 times as fast \(speed < 0 ? "back" : "ahead") right after a jump never leaves the loaded song", missing == 0 && abs(deck.position - from - speed * 1.5) < 0.3, "\(missing) of \(seen), \(deck.position)")
            deck.ungrip()
        }

        deck = fresh(tone, 60, at: 20, playing: true)
        Recorder.shared.start()
        let first = out[0].count
        after(0.2) { deck.grip(at: $0) }
        turn(deck, from: 0.25, for: 1) { 0.4 * sin(2 * .pi * 2 * $0) }
        after(1.3) { deck.ungrip(throwing: 2, within: 0.12, at: $0) }
        run(2.5)
        Recorder.shared.stop()
        let made = out[0][first...], end = Date().addingTimeInterval(5)
        while Recorder.shared.result == nil, Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        if let result = Recorder.shared.result {
            let file = try AVAudioFile(forReading: result.url), buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length))!
            try file.read(into: buffer)
            let back = UnsafeBufferPointer(start: buffer.floatChannelData![0], count: Int(buffer.frameLength))
            expect("a recording holds the scratch", back.count == made.count && zip(back, made).allSatisfy { abs($0 - $1) < 1e-6 }, "\(back.count) \(made.count)")
        } else { expect("a recording holds the scratch", false) }
    }

    @MainActor static func example(_ loop: String, _ url: URL) throws {
        let beat = 0.6
        let deck = fresh(loop, 40, at: 9.6 - 0.3, playing: true)
        if deck.keyLock { deck.toggleKeyLock() }
        out = [[], []]
        run(beat * 4)
        func hold(_ at: Double) { after(at) { deck.grip(at: $0) } }
        func free(_ at: Double, _ speed: Double = 0, _ slow: Double = 0.03) { after(at) { deck.ungrip(throwing: speed, within: slow, at: $0) } }
        func cut(_ at: Double, _ open: Bool) { after(at) { _ in deck.volume = open ? 1 : 0 } }
        hold(0)
        turn(deck, from: 0.02, for: beat * 4) { 0.11 * (1 - cos(2 * .pi * $0 / (beat / 2))) }
        free(beat * 4 + 0.05)
        run(beat * 8)
        hold(0)
        turn(deck, from: 0.02, for: beat * 4) { 0.16 * (1 - cos(2 * .pi * $0 / beat)) }
        for n in 0..<4 {
            cut(Double(n) * beat + beat * 0.5, false)
            cut(Double(n) * beat + beat * 0.98, true)
            for k in 1...2 {
                cut(Double(n) * beat + beat * 0.14 * Double(k), false)
                cut(Double(n) * beat + beat * 0.14 * Double(k) + 0.03, true)
            }
        }
        cut(beat * 4 + 0.03, true)
        free(beat * 4 + 0.05)
        run(beat * 8)
        hold(0)
        turn(deck, from: 0.02, for: 0.15) { -30 * $0 * $0 }
        free(0.171, -9, 0.35)
        run(beat * 7)
        try write(url, out, bits: 16)
        expect("the example is written", (out[0].map(abs).max() ?? 0) < 1 && rms(out[0][...]) > 0.05, url.path)
    }
}

import AppKit
import AVFoundation
import IOKit.pwr_mgt
import SwiftUI
import StudioKit

@main struct Ending {
    static let rate = 44_100.0
    @MainActor static var failures = 0
    @MainActor static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("ending-\(getpid())")

    @MainActor static func check(_ name: String, _ pass: Bool, _ note: @autoclosure () -> String = "") {
        if !pass { failures += 1 }
        print(pass ? "ok  " : "FAIL", name, pass ? "" : note())
    }
    @MainActor static func run(_ seconds: Double) {
        for _ in 0..<Int((seconds * rate / 512).rounded()) {
            _ = StudioRack.shared.render(512, block: 512)
            for deck in StudioFrames.shared.decks where deck.moving { deck.tick(host: StudioRack.host) }
            EndWarning.shared.tick(StudioRack.host)
        }
    }
    static func beat(_ kind: Int, _ base: Double) -> [Float] {
        var seed = UInt32(kind + 7)
        return (0..<88_200).map { i in
            let t = Double(i) / rate, at = t.truncatingRemainder(dividingBy: 0.5), half = t.truncatingRemainder(dividingBy: 0.25), n = Int(t * 2)
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5
            let noise = Double(seed) / Double(UInt32.max) - 0.5
            let kick = kind < 2 ? 0.7 * exp(-at * 14) * sin(2 * .pi * (50 * at + 6 * (1 - exp(-at * 40)))) : 0
            let snare = kind < 1 && n % 2 == 1 ? 0.45 * noise * exp(-at * 16) : 0
            let hat = kind != 3 ? 0.22 * noise * exp(-half * 45) : 0
            let pad = 0.12 * (sin(2 * .pi * base * 4 * t) + sin(2 * .pi * base * 6 * t)) * (kind >= 2 ? 1.4 : 0.6)
            return Float(kick + snare + hat + pad)
        }
    }
    @MainActor static func song(_ name: String, _ seconds: Int, _ parts: [Int], base: Double, stop: Double, fade: Double) throws -> String {
        let bars = (0...3).map { beat($0, base) }, url = folder.appendingPathComponent(name + ".wav")
        let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2)!
        try autoreleasepool {
            let file = try AVAudioFile(forWriting: url, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: rate, AVNumberOfChannelsKey: 2,
                                                                   AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false])
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for second in 0..<seconds {
                for i in 0..<44_100 {
                    let t = Double(second) + Double(i) / rate, part = parts[min(parts.count - 1, Int(t / Double(seconds) * Double(parts.count)))]
                    let level = t < stop ? 1 : fade > 0 ? exp(-(t - stop) / fade) : 0
                    let value = bars[part][(second * 44_100 + i) % 88_200] * Float(level)
                    block.floatChannelData![0][i] = value
                    block.floatChannelData![1][i] = value
                }
                try file.write(from: block)
            }
        }
        return url.path
    }
    @MainActor static func load(_ deck: Deck, _ path: String, _ seconds: Double, loops: CueLoops? = nil) {
        deck.load(id: "\(deck.number)", title: "Track \(deck.number)", artist: "Artist \(deck.number)", key: ["8A", "9A", "8B", "3A"][deck.number - 1], genre: "", path: path,
                  duration: seconds, bpm: 120, first: 0, hot: ["A": 0, "B": 40, "C": 80], memory: [0, 64], loops: loops, protected: true)
        precondition(deck.error == nil)
        let end = Date().addingTimeInterval(20)
        while !deck.waveReady && Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
    }
    static func assertions() -> [(kind: String, name: String)] {
        var raw: Unmanaged<CFDictionary>?
        guard IOPMCopyAssertionsByProcess(&raw) == kIOReturnSuccess, let all = raw?.takeRetainedValue() as? [NSNumber: [[String: Any]]] else { return [("unreadable", "")] }
        return (all[NSNumber(value: getpid())] ?? []).map { ($0["AssertType"] as? String ?? "", $0["AssertName"] as? String ?? "") }
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        StudioRack.stepping = true
        let domain = ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: domain)
        UserDefaults.standard.set(false, forKey: "studio.quantize")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let home = try Fixture(20), lib = try home.library()
        lib.setCount(4)
        let decks = lib.visible
        for deck in decks { deck.connect(decks) }
        try rules(decks)
        try awake(decks)
        try looks(decks, lib, CommandLine.arguments.last!)
        try? FileManager.default.removeItem(at: home.folder)
        try? FileManager.default.removeItem(at: folder)
        UserDefaults.standard.removePersistentDomain(forName: domain)
        print(failures == 0 ? "ALL PASS" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }

    @MainActor static func rules(_ d: [Deck]) throws {
        let warning = EndWarning.shared, a = d[0], b = d[1]
        let tail = try song("tail", 120, [0, 0, 1], base: 55, stop: 100, fade: 0.8)
        let hard = try song("hard", 120, [0, 1, 0], base: 62, stop: 120, fade: 0)
        load(a, tail, 120)
        load(b, hard, 120)
        let end = warning.end(a)
        check("the end is where the tail fades out", (102.5...104.5).contains(end), "\(end)")
        check("a song without a tail ends with its file", abs(warning.end(b) - 120) < 0.05, "\(warning.end(b))")
        func now() -> String { "deck \(warning.deck?.number ?? 0) stage \(warning.sign.stage) seconds \(warning.sign.seconds)" }
        func says(_ deck: Deck?, _ stage: Int? = nil) -> Bool {
            run(0.15)
            guard let deck else { return warning.deck == nil && warning.sign == .init() }
            let left = (warning.end(deck) - (deck.clock.under.value ?? deck.position)) / deck.rate
            return warning.deck === deck && warning.sign.stage > 0 && abs(Double(warning.sign.seconds) - 0.5 - left) < 0.52 && (stage == nil || stage == warning.sign.stage)
        }
        func fresh(_ left: Double, loops: CueLoops? = nil) {
            for deck in d where deck.playing { deck.pause() }
            if loops != nil || a.loops.active != nil { load(a, tail, 120, loops: loops) }
            if a.silent.on { a.toggleSlip() }
            for deck in d { deck.volume = 1; deck.eq = StudioEQ(); deck.filter = 0; deck.setTempo(1) }
            a.setCrossfader(0)
            a.seek(end - left)
            a.playPause()
            run(0.1)
        }

        fresh(31)
        check("31 s before the end is quiet", says(nil), now())
        run(1)
        check("30 s", says(a, 1), now())
        run(14.5)
        check("15 s", says(a, 2), now())
        run(10)
        check("5 s", says(a, 3), now())
        a.seek(end - 50)
        check("a jump back ends it", says(nil), now())
        a.seek(end - 12)
        check("and near the end it is there again", says(a, 2), now())
        a.pause()
        check("a pause ends it at once", warning.deck == nil, now())
        a.playPause()
        check("play brings it back", says(a, 2), now())
        run(14)
        check("in the silent rest of the file it stays at 0", warning.deck === a && warning.sign == .init(stage: 3, seconds: 0), now())
        run(20)
        check("at the end of the file it is gone", !a.playing && warning.deck == nil, now())

        fresh(20)
        b.seek(10)
        b.volume = 0
        b.playPause()
        check("a second deck with its channel closed does not count", says(a, 1), now())
        b.volume = 1
        check("open, it ends the warning", says(nil), now())
        for (name, off, on) in [("crossfader", { b.setCrossfader(-1) }, { b.setCrossfader(0) }), ("filter", { b.filter = 1 }, { b.filter = 0 }),
                                ("all three knobs", { b.eq = StudioEQ(high: -24, mid: -24, low: -24) }, { b.eq = StudioEQ() })] as [(String, () -> Void, () -> Void)] {
            off()
            check("\(name) closed", says(a), now())
            on()
            check("\(name) open", says(nil), now())
        }
        b.eq = StudioEQ(high: -24, mid: -24, low: 0)
        check("one open knob is enough", says(nil), now())
        b.eq = StudioEQ()
        b.pause()
        check("the second deck stops", says(a), now())
        b.trigger("B")
        run(0.1)
        check("a held preview does not count", b.held == "B" && says(a), now())
        b.release("B")

        fresh(12)
        b.seek(101)
        b.playPause()
        check("two decks end, the last one warns", says(b, 1), now())
        a.pause()
        check("and still when the first has ended", says(b, 1), now())
        b.volume = 0
        check("closed and alone it does not warn", says(nil), now())

        fresh(20)
        a.loop(4)
        run(1)
        check("a running loop has no end", a.loopRange != nil && says(nil), now())
        a.toggleLoop()
        check("after the loop it counts again", says(a), now())
        fresh(28)
        a.setTempo(0.9)
        check("slower gives more time", says(nil), now())
        a.setTempo(1.1)
        check("faster gives less", says(a, 1) && warning.sign.seconds <= 26, now())
        if a.keyLock { a.toggleKeyLock(); check("the same without master tempo", says(a, 1), now()); a.toggleKeyLock() }

        fresh(20)
        a.toggleSlip()
        a.trigger("B")
        run(2)
        check("slip counts the song underneath", a.clock.under.value != nil && a.position < 50 && says(a, 1), now())
        a.release("B")
        check("and goes on after it", says(a, 1) && a.position > 80, now())
        a.playPause()
        check("a slip pause is silent", says(nil), now())
        a.playPause()
        check("and comes back", says(a), now())

        fresh(20, loops: CueLoops(active: .init(at: end - 10, end: end - 8, beats: 4)))
        check("an active loop ahead has no end", says(nil), now())
        run(12)
        check("and holds", a.loopRange != nil && says(nil), now())
        a.toggleLoop()
        run(1)
        check("behind it the end counts", says(a, 2), now())

        fresh(12)
        load(a, hard, 120)
        check("a new song ends it", warning.deck == nil, now())
        load(d[2], tail, 120)
        load(d[3], hard, 120)
        d[2].seek(end - 10); d[3].seek(100)
        d[2].playPause(); d[3].playPause()
        check("four decks, the last one warns", says(d[3], 1), now())
        b.seek(10); b.playPause()
        check("four decks, one goes on", says(nil), now())
        for deck in d { deck.pause() }
        check("nothing plays, nothing warns", warning.deck == nil, now())

        for deck in d { deck.volume = 1; deck.seek(20); deck.playPause() }
        run(0.2)
        let c = cpu()
        for _ in 0..<20_000 { warning.look(d, StudioRack.host) }
        print(String(format: "a look at four decks takes %.2f µs, ten a second", Double(cpu() - c) / 20_000 / 1000))
        for deck in d { deck.pause() }
    }

    @MainActor static func awake(_ d: [Deck]) throws {
        func pump(_ t: Double) { RunLoop.main.run(until: Date().addingTimeInterval(t)) }
        func held() -> String { "\(assertions())" }
        func holds(_ reason: StayAwake.Reason, _ kinds: Set<String>) -> Bool {
            let now = assertions()
            return StayAwake.shared.reason == reason && Set(now.map(\.kind)) == kinds && now.count == kinds.count && now.allSatisfy { $0.name == reason.rawValue }
        }
        let screen = "PreventUserIdleDisplaySleep", system = "PreventUserIdleSystemSleep"
        for deck in d { deck.pause() }
        StayAwake.linger = 2.5
        pump(4)
        check("an open app holds nothing", assertions().isEmpty && StayAwake.shared.reason == nil, held())
        let center = ProcessInfo.processInfo.beginActivity(options: [.userInitiatedAllowingIdleSystemSleep, .latencyCritical], reason: "A MIDI controller is connected")
        check("a connected controller holds nothing either", assertions().isEmpty, held())
        d[0].seek(10)
        d[0].trigger("B")
        pump(1.3)
        check("a held preview holds nothing", d[0].held == "B" && assertions().isEmpty, held())
        d[0].release("B")
        d[0].playPause()
        pump(1.3)
        check("music holds the screen", holds(.playing, [screen, system]), held())
        print("held", held())
        d[1].seek(10)
        d[1].playPause()
        pump(1.2)
        check("two decks, still one holder", holds(.playing, [screen, system]), held())
        d[0].pause()
        pump(1.2)
        check("one goes on", holds(.playing, [screen, system]), held())
        d[1].pause()
        pump(1.2)
        check("after the last sound the screen stays", holds(.waiting, [screen]), held())
        d[1].playPause()
        pump(3.5)
        check("music in the meantime starts over", holds(.playing, [screen, system]), held())
        d[1].pause()
        pump(1.2)
        check("and again", holds(.waiting, [screen]), held())
        pump(2.8)
        check("then everything is let go", assertions().isEmpty && StayAwake.shared.reason == nil, held())
        Recorder.shared.kept = nil
        Recorder.folder = folder.appendingPathComponent("Recordings")
        Recorder.shared.start()
        pump(1.3)
        check("a recording holds the screen", Recorder.shared.running && holds(.recording, [screen, system]), held())
        Recorder.shared.stop()
        pump(1.2)
        check("and lets it wait", holds(.waiting, [screen]), held())
        pump(9)
        check("then nothing is left", assertions().isEmpty && StayAwake.shared.reason == nil, held())
        ProcessInfo.processInfo.endActivity(center)
        StayAwake.linger = 600
    }

    @MainActor static func looks(_ d: [Deck], _ lib: Library, _ out: String) throws {
        let warning = EndWarning.shared
        for (n, deck) in d.enumerated() {
            load(deck, try song("look\(n)", 180, [2, 1, 0, 0, 3, 0, 0, 1, 2], base: 46 + Double(n) * 9, stop: 176, fade: 0.5), 180)
            deck.volume = 1
        }
        struct Host: View {
            let decks: [Deck]
            @State private var active = 1
            var body: some View { DeckPanel(decks: decks, active: $active).background(.black).studioFocusBoundary {} }
        }
        func pump(_ stage: Rig, _ t: Double) {
            let end = Date().addingTimeInterval(t)
            while Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)); stage.root.layoutSubtreeIfNeeded(); CATransaction.flush() }
        }
        func picture(_ stage: Rig) -> NSBitmapImageRep {
            let area = stage.root.bounds.size
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(area.width * 2), pixelsHigh: Int(area.height * 2), bitsPerSample: 8, samplesPerPixel: 4,
                                       hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = area
            stage.root.cacheDisplay(in: stage.root.bounds, to: rep)
            return rep
        }
        func save(_ rep: NSBitmapImageRep, _ name: String) throws {
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name).png"))
            print("wrote", name, rep.pixelsWide / 2, rep.pixelsHigh / 2)
        }
        func views(_ root: NSView) -> [NSView] { [root] + root.subviews.flatMap(views) }
        func places(_ root: NSView) -> [String] { views(root).map { "\(type(of: $0)) \($0.convert($0.bounds, to: nil))" } }
        func outside(_ x: NSBitmapImageRep, _ y: NSBitmapImageRep, _ marks: [NSRect]) -> (count: Int, inside: Int) {
            var away = 0, inside = 0
            let row = x.bytesPerRow, a = x.bitmapData!, b = y.bitmapData!, high = x.pixelsHigh
            for v in 0..<high {
                if memcmp(a + v * row, b + v * row, x.pixelsWide * 4) == 0 { continue }
                for u in 0..<x.pixelsWide where memcmp(a + v * row + u * 4, b + v * row + u * 4, 4) != 0 {
                    let at = NSPoint(x: (Double(u) + 0.5) / 2, y: (Double(high - v) - 0.5) / 2)
                    if marks.contains(where: { $0.contains(at) }) { inside += 1 } else { away += 1 }
                }
            }
            return (away, inside)
        }
        func three(_ name: String, _ view: some View, _ size: NSSize, _ count: Int, _ warned: Int) throws {
            let stage = Rig(view, size)
            for deck in d { deck.pause() }
            for (n, deck) in d.prefix(count).enumerated() {
                deck.seek(n == warned ? 176 - 40 : 20 + Double(n) * 30)
                deck.volume = n == warned ? 1 : 0
                deck.playPause()
            }
            run(0.2)
            pump(stage, 1.2)
            for (step, left) in [(1, 24.0), (2, 12.4), (3, 4.4)] {
                d[warned].seek(warning.end(d[warned]) - left)
                run(0.2)
                warning.look([], StudioRack.host)
                pump(stage, 0.5)
                let before = picture(stage), old = places(stage.root)
                warning.look(StudioFrames.shared.decks, StudioRack.host)
                pump(stage, 0.5)
                let after = picture(stage)
                let marks = views(stage.root).compactMap { $0 as? EndMark }.filter { $0.deck === d[warned] && $0.window != nil }
                let areas = marks.map { $0.convert($0.bounds, to: nil).insetBy(dx: -0.5, dy: -0.5) }, seen = outside(before, after, areas)
                check("\(name) step \(step): deck \(warned + 1) says so", warning.deck === d[warned] && warning.sign.stage == step && marks.count == 2, "\(warning.sign) \(marks.count)")
                check("\(name) step \(step): nothing moves", places(stage.root) == old && seen.count == 0 && seen.inside > 1000, "\(seen) \(Set(places(stage.root)).symmetricDifference(old).prefix(4))")
                let digits = views(stage.root).compactMap { $0 as? ReadoutView }
                check("\(name) step \(step): the numbers have the room they need", digits.contains { $0.text == "—" } && digits.allSatisfy { ($0.text == "—") == ($0.bounds.width < 18) },
                      digits.map { "\($0.text) \($0.bounds.width)" }.joined(separator: ", "))
                try save(after, "\(name)-\(step)")
                guard name == "two" else { continue }
                let plates = marks.compactMap { $0.layer?.sublayers?.first?.sublayers?.first }, veil = plates.first { $0.sublayers == nil }, timer = plates.first { $0.sublayers != nil }, rest = veil?.opacity ?? 0
                let breaths = [veil, timer].map { $0?.animation(forKey: "breath") as? CABasicAnimation }
                check("two step \(step): the overview fades, the time stands still", breaths[0]?.duration == [1.2, 0.6, 0.4][step - 1] && breaths[0]?.autoreverses == true && breaths[1] == nil
                      && timer?.opacity == 1 && timer?.backgroundColor == CGColor(gray: 0, alpha: 1),
                      "\(breaths.map { "\($0?.beginTime ?? 0) \($0?.duration ?? 0)" })")
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                veil?.opacity = rest * 2
                try save(picture(stage), "\(name)-\(step)-peak")
                veil?.opacity = 0
                try save(picture(stage), "\(name)-\(step)-low")
                veil?.opacity = rest
                CATransaction.commit()
            }
            let marks = views(stage.root).compactMap { $0 as? EndMark }
            check("\(name): clicks go through", marks.allSatisfy { $0.hitTest(NSPoint(x: $0.frame.midX, y: $0.frame.midY)) == nil })
            check("\(name): read aloud", marks.contains { $0.isAccessibilityElement() && $0.accessibilityLabel()?.hasPrefix("Deck \(warned + 1) ends soon") == true && $0.accessibilityValue() as? String == "5 seconds" })
            d[warned].pause()
            check("\(name): gone", marks.allSatisfy { !$0.isAccessibilityElement() && $0.layer?.sublayers?.first?.opacity == 0 && $0.layer?.sublayers?.first?.sublayers?.allSatisfy { $0.animationKeys() == nil } == true })
        }
        let high = DeckPanel.height
        func host(_ count: Int) -> some View { Host(decks: Array(d.prefix(count))).preferredColorScheme(.dark) }
        try three("two", host(2), NSSize(width: 1500, height: high), 2, 0)
        try three("two-narrow", host(2), NSSize(width: 1100, height: high), 2, 1)
        try three("four", host(4), NSSize(width: 1500, height: high), 4, 2)
        try three("four-narrow", host(4), NSSize(width: 1100, height: high), 4, 1)
        UserDefaults.standard.set(WaveShape.half.rawValue, forKey: WaveShape.key)
        try three("two-half", host(2), NSSize(width: 1500, height: high), 2, 0)
        try three("four-half", host(4), NSSize(width: 1500, height: high), 4, 3)
        UserDefaults.standard.removeObject(forKey: WaveShape.key)
        lib.setCount(2)
        try three("window", StudioHome(lib: lib), NSSize(width: 1480, height: 946), 2, 0)
        for deck in d { deck.pause() }
    }
}

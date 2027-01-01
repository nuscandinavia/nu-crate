import AppKit
import AVFoundation
import StudioKit

@main struct Elsewhere {
    static func footprint() -> Double {
        var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        _ = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
        return Double(info.phys_footprint) / 1_048_576
    }
    static func write(_ url: URL, _ kind: AudioFormatID, _ rate: Double, _ seconds: Int, _ sound: (Int) -> Float) throws {
        let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2)!
        var form: [String: Any] = [AVFormatIDKey: kind, AVSampleRateKey: rate, AVNumberOfChannelsKey: 2]
        if kind == kAudioFormatLinearPCM { form.merge([AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false]) { $1 } }
        if kind == kAudioFormatAppleLossless { form[AVEncoderBitDepthHintKey] = 16 }
        let file = try AVAudioFile(forWriting: url, settings: form), block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(rate))!
        block.frameLength = block.frameCapacity
        for second in 0..<seconds {
            if second < 32 || seconds < 600 {
                for i in 0..<Int(rate) {
                    let x = (sound(second * Int(rate) + i) * 32_768).rounded() / 32_768
                    block.floatChannelData![0][i] = x
                    block.floatChannelData![1][i] = (x * 16_384).rounded() / 32_768
                }
            }
            try file.write(from: block)
        }
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        NSApplication.shared.setActivationPolicy(.prohibited)
        precondition(CommandLine.arguments.contains("--preview"))
        let home = try Fixture(4), at = { home.folder.appendingPathComponent($0) }
        func check(_ name: String, _ ok: Bool, _ detail: String = "") { home.check(name, ok, detail) }
        func sound(_ i: Int) -> Float {
            let t = Double(i) / 44_100.0
            let beat = t.truncatingRemainder(dividingBy: 0.5)
            let low = sin(2.0 * Double.pi * 55.0 * t) * exp(-beat * 9.0)
            let high = sin(2.0 * Double.pi * 5000.0 * t) * exp(-beat * 40.0)
            return Float(0.6 * low + 0.1 * high)
        }
        try write(at("plain.wav"), kAudioFormatLinearPCM, 44_100, 70, sound)
        try write(at("packed.m4a"), kAudioFormatAppleLossless, 44_100, 70, sound)
        let plain = try WaveBands.build(at("plain.wav")), packed = try WaveBands.build(at("packed.m4a"))
        check("a compressed file has the waveform of the plain one", plain.data == packed.data && plain.levels.count == packed.levels.count && plain.loud == packed.loud)
        check("and is measured on the way", packed.loudness != nil)

        let seconds = 61 * 60 + 30
        try write(at("long.m4a"), kAudioFormatAppleLossless, 44_100, seconds, sound)
        let samples = DispatchQueue(label: "Waveform footprint")
        let before = footprint(), watch = DispatchSource.makeTimerSource(queue: samples)
        var peak = before
        watch.schedule(deadline: .now(), repeating: 0.02)
        watch.setEventHandler { peak = max(peak, footprint()) }
        watch.resume()
        let start = Date(), long = try WaveBands.build(at("long.m4a")), took = -start.timeIntervalSinceNow
        watch.cancel()
        samples.sync {}
        print("61 minutes: \(Int(took * 10) / 10) s, \(Int(peak - before)) MB at most, \(long.data.count / 1_048_576) MB kept")
        check("a set over an hour has a waveform", long.levels[0].count == (seconds * 44_100 + 19) / 20 && long.levels[0].rate == 2205)
        check("from its first beat to its last", long.data[long.levels[0].start..<long.levels[0].start + 30].contains { $0 > 60 }
              && long.data[long.levels[0].start + (long.levels[0].count - 1200) * 3..<long.levels[0].start + long.levels[0].count * 3].contains { $0 > 60 })
        check("with little memory", peak - before < 330, "\(peak - before)")
        var asked = 0
        let halted = (try? WaveBands.build(at("packed.m4a")) { asked += 1; return true }) != nil
        check("a cached one needs no reading", halted && asked == 0)
        WaveBands.forget()
        check("a load that is no longer wanted stops", (try? WaveBands.build(at("long.m4a")) { asked += 1; return asked > 3 }) == nil && asked == 4)

        for (seconds, text) in [(0, "0:00"), (61, "1:01"), (3599, "59:59"), (3600, "1:00:00"), (7925, "2:12:05")] { check(text, StudioInk.clock(seconds) == text, StudioInk.clock(seconds)) }
        check("a cue after an hour", StudioInk.stamp(3725.25) == "1:02:05.250" && StudioInk.stamp(65.25) == "1:05.250")

        let dates: [(String, Bool, String?)] = [
            ("04/03/2026", true, "2026-04-03"), ("04/03/2026", false, "2026-03-04"), ("4/3/2026", true, "2026-04-03"), ("4/3/2026", false, "2026-03-04"),
            ("04/25/2026", true, "2026-04-25"), ("04/25/2026", false, nil), ("25/04/2026", false, "2026-04-25"), ("25/04/2026", true, nil),
            ("2026/04/03", true, "2026-04-03"), ("2026/04/03", false, "2026-04-03"), ("2026-04-03", true, "2026-04-03"), ("2026", true, "2026"), ("2026-04", false, "2026-04"),
            ("", true, ""), ("4/2026", true, nil), ("02/30/2026", true, nil), ("4-3-2026", true, nil), ("04/03/26", true, nil),
        ]
        for (typed, monthFirst, want) in dates {
            let got = BrowserField.releaseDate(typed, monthFirst: monthFirst)
            check("“\(typed)” \(monthFirst ? "in the US" : "elsewhere")", got == want, got ?? "refused")
        }
        for (place, first) in [("en_US", true), ("en_GB", false), ("nb_NO", false), ("de_DE", false), ("es_US", true)] { check(place, Region.monthFirst(Locale(identifier: place)) == first) }
        StudioRack.stepping = true
        home.change("1000", ["title": "INDIGO", "first": 81.125])
        try home.write()
        let lib = try home.library()
        lib.choose("all")
        lib.query = "indigo"
        lib.applyQuery()
        check("capital I is searchable in every region", lib.entries.map(\.track) == ["1000"], Locale.current.identifier)
        lib.load("1000", to: 1)
        let deck = lib.visible[0]
        home.wait(10) { deck.waveReady || deck.error != nil }
        check("a first beat after a minute survives loading", deck.first == 81.125 && deck.beats(at: 91.125) == 20)
        home.finish()
    }
}

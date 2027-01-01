import AVFoundation
import Foundation

@MainActor final class Fixture {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("nu-crate-\(ProcessInfo.processInfo.processIdentifier)-\(UUID().uuidString.prefix(6))")
    var tracks = [[String: Any]](), lists = [[String: Any]]()
    private(set) var failures = 0

    init(_ count: Int) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 2)!
        for name in ["one", "two"] {
            let file = try AVAudioFile(forWriting: folder.appendingPathComponent(name + ".wav"), settings: format.settings)
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for i in 0..<44_100 { for c in 0...1 { block.floatChannelData![c][i] = i % 22_050 < 400 ? 0.2 : 0 } }
            for _ in 0..<120 { try file.write(from: block) }
        }
        tracks = (0..<count).map { track("\(1000 + $0)", $0) }
        let ids = tracks.map { $0["id"] as! String }
        lists = [shelf("10", "crate", Array(ids.prefix(120)) + Array(ids.prefix(5))), shelf("11", "small", Array(ids.suffix(6)))]
        try write()
    }
    func track(_ id: String, _ n: Int) -> [String: Any] {
        ["id": id, "uuid": "u" + id, "title": "Track \(n)", "artist": "Artist \(n % 17)", "album": "", "genre": "", "key": "8A",
         "path": folder.appendingPathComponent(n % 2 == 0 ? "one.wav" : "two.wav").path, "stamp": "s1", "anlz": "", "released": "", "rating": 0, "color": 0,
         "comment": "", "label": "", "duration": 120, "bpm": 120, "first": 0, "hot": ["C": 32], "memory": [0, 32], "pinkHot": [String](),
         "pinkMemory": [Double](), "protected": false]
    }
    func shelf(_ id: String, _ name: String, _ ids: [String]) -> [String: Any] {
        ["id": id, "name": name, "parent": "root", "order": 1, "kind": 0, "ids": ids, "unavailable": false]
    }
    func change(_ id: String, _ values: [String: Any]) {
        let i = tracks.firstIndex { $0["id"] as? String == id }!
        tracks[i].merge(values) { $1 }
        tracks[i]["stamp"] = (tracks[i]["stamp"] as! String) + "+"
    }
    func bytes() throws -> Data { try JSONSerialization.data(withJSONObject: ["tracks": tracks, "lists": lists]) }
    func write(_ name: String = "catalog.json") throws { try bytes().write(to: folder.appendingPathComponent(name)) }
    func file(_ name: String) -> Data? { try? Data(contentsOf: folder.appendingPathComponent(name)) }
    func library() throws -> Library { try Library(data: folder, saves: true) }

    func check(_ name: String, _ ok: Bool, _ detail: @autoclosure () -> String = "") {
        if !ok { failures += 1 }
        print(ok ? "PASS" : "FAIL", name, ok ? "" : detail())
    }
    func wait(_ limit: Double = 5, _ done: () -> Bool) {
        let end = Date().addingTimeInterval(limit)
        while !done() && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005)) }
    }
    func finish() -> Never {
        try? FileManager.default.removeItem(at: folder)
        print(failures == 0 ? "ALL PASS" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }
}

extension Fixture {
    func drums(_ name: String, _ seconds: Int, _ beats: [Double]) throws -> String {
        let url = folder.appendingPathComponent(name + ".wav"), format = AVAudioFormat(standardFormatWithSampleRate: 44_100.0, channels: 2)!
        let count = seconds * 44_100
        var pcm = [Float](repeating: 0, count: count), seed: UInt32 = 77
        func hit(_ at: Double, _ hz: Double, _ fall: Double, _ loud: Double, _ noise: Double) {
            let from = Int(at * 44_100.0)
            for i in 0..<9000 where from + i < count {
                seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5
                let t = Double(i) / 44_100.0, chance = Double(seed) / Double(UInt32.max) * 2 - 1
                pcm[from + i] += Float((cos(2 * .pi * hz * t) * (1 - noise) + chance * noise) * exp(-t * fall) * loud)
            }
        }
        for (n, at) in beats.enumerated() {
            hit(at, n % 4 == 0 ? 52 : 62, 22, n % 4 == 0 ? 0.8 : 0.5, 0.03)
            if n % 2 == 1 { hit(at, 210, 26, 0.35, 0.7) }
            if n + 1 < beats.count { hit((at + beats[n + 1]) / 2, 7000, 90, 0.12, 0.95) }
        }
        try autoreleasepool {
            let file = try AVAudioFile(forWriting: url, settings: [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 44_100.0, AVNumberOfChannelsKey: 2,
                                                                   AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false])
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for second in 0..<seconds {
                pcm.withUnsafeBufferPointer { all in for side in 0...1 { block.floatChannelData![side].update(from: all.baseAddress! + second * 44_100, count: 44_100) } }
                try file.write(from: block)
            }
        }
        return url.path
    }
    func grid(_ name: String, _ beats: [Double]) throws -> String {
        func word(_ x: Int) -> [UInt8] { withUnsafeBytes(of: UInt32(x).bigEndian, Array.init) }
        func short(_ x: Int) -> [UInt8] { withUnsafeBytes(of: UInt16(x).bigEndian, Array.init) }
        var grid = Array("PQTZ".utf8) + word(24) + word(24 + 8 * beats.count) + word(0) + word(0x80000) + word(beats.count)
        for (n, at) in beats.enumerated() {
            let next = n + 1 < beats.count ? beats[n + 1] - at : at - beats[n - 1]
            grid += short(n % 4 + 1) + short(Int((6000 / next).rounded())) + word(Int((at * 1000).rounded()))
        }
        let data = Array("PMAI".utf8) + word(28) + word(28 + grid.count) + word(0) + word(0) + word(0) + word(0) + grid
        let own = folder.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: own, withIntermediateDirectories: true)
        let url = own.appendingPathComponent("ANLZ0000.DAT")
        try Data(data).write(to: url)
        return url.path
    }
}

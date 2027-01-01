import Foundation

// Interactive proposal only. Seconds throughout. The Rust side does not retain pointers.
struct CuePlan: Decodable {
    let bpm: Double
    let first: Double
    let hot: [String: Double]
    let memory: [Double]
    let pinkHot: [String]
    let pinkMemory: [Double]
    var followed: [String]? = nil
    var beats: [[Double]]? = nil

    func turned(to next: Double, _ scale: Double) -> CuePlan {
        let at = { [first] (t: Double) in scale == 1 ? t : first + (t - first) * scale }
        var cues = hot.mapValues(at)
        cues["G"] = hot["G"]
        return CuePlan(bpm: next, first: first, hot: cues, memory: memory.map(at), pinkHot: pinkHot, pinkMemory: pinkMemory.map(at))
    }
}

@_silgen_name("nu_studio_plan")
private func studioPlan(_ input: UnsafePointer<UInt8>, _ count: Int,
                        _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int
@_silgen_name("nu_studio_follow")
private func studioFollow(_ input: UnsafePointer<UInt8>, _ count: Int, _ bands: UnsafePointer<UInt8>?, _ cells: Int, _ rate: Double,
                          _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int
@_silgen_name("nu_studio_follows")
private func studioFollows(_ input: UnsafePointer<UInt8>, _ count: Int) -> Int32
@_silgen_name("nu_studio_sync")
private func studioSync(_ master: Double, _ masterFirst: Double, _ masterBPM: Double,
                        _ follower: Double, _ followerFirst: Double, _ followerBPM: Double,
                        _ result: UnsafeMutablePointer<Double>) -> Int32
@_silgen_name("nu_studio_camelot")
private func studioCamelot(_ input: UnsafePointer<UInt8>?, _ count: Int, _ shift: Int) -> UInt8
@_silgen_name("nu_studio_key_relation")
private func studioKeyRelation(_ key: UInt8, _ master: UInt8) -> UInt8
@_silgen_name("nu_studio_key_match")
private func studioKeyMatch(_ key: UInt8, _ master: UInt8) -> Int8
@_silgen_name("nu_studio_acapella")
private func studioAcapella(_ title: UnsafePointer<UInt8>?, _ count: Int, _ path: UnsafePointer<UInt8>?, _ size: Int) -> Bool
@_silgen_name("nu_studio_artwork")
private func studioArtwork(_ input: UnsafePointer<UInt8>?, _ count: Int,
                           _ size: UnsafeMutablePointer<Int>) -> UnsafeMutableRawPointer?
@_silgen_name("nu_studio_artwork_release")
private func studioArtworkRelease(_ bytes: UnsafeMutableRawPointer, _ size: Int)

@_silgen_name("nu_studio_profile_letters")
private func profileLetters(_ input: UnsafePointer<UInt8>?, _ count: Int, _ result: UnsafeMutablePointer<UInt8>) -> Bool
@_silgen_name("nu_studio_letters")
private func cueLetters(_ chosen: UnsafePointer<UInt8>?, _ times: UnsafePointer<Double>, _ bpm: Double, _ result: UnsafeMutablePointer<UInt8>) -> Bool

struct CueLetters: Equatable {
    static let zk = CueLetters(list: ["A", "B", "C", "D", "E", "F", "G", "H"])
    let list: [String]
    var text: String { list.joined() }

    fileprivate init(list: [String]) { self.list = list }
    init?(profile: Data) {
        var out = [UInt8](repeating: 0, count: 8)
        guard profile.withUnsafeBytes({ profileLetters($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &out) }) else { return nil }
        list = out.map { String(UnicodeScalar($0)) }
    }
    init(_ hot: [String: Double], bpm: Double) {
        let chosen = CueKernel.letters().map { Array($0.text.utf8) }, times = Self.zk.list.map { hot[$0] ?? .nan }
        var out = [UInt8](repeating: 0, count: 8)
        self = cueLetters(chosen, times, bpm, &out) ? CueLetters(list: out.map { String(UnicodeScalar($0)) }) : .zk
    }
    func letter(_ role: String) -> String { Self.zk.list.firstIndex(of: role).map { list[$0] } ?? role }
    func turn(_ letter: String, to other: CueLetters) -> String { list.firstIndex(of: letter).map { other.list[$0] } ?? letter }
}

enum CueKernel {
    nonisolated(unsafe) static var letters: () -> CueLetters? = { nil }

    static func acapella(_ title: String, _ path: String) -> Bool {
        var title = title, path = path
        return title.withUTF8 { name in
            path.withUTF8 { studioAcapella(name.baseAddress, name.count, $0.baseAddress, $0.count) }
        }
    }

    /// Synchronous file I/O. Invoke on the artwork worker before folder fallbacks.
    nonisolated static func artwork(_ path: String) -> Data? {
        var input = path
        var size = 0
        guard let ptr = input.withUTF8({ studioArtwork($0.baseAddress, $0.count, &size) })
        else { return nil }
        return Data(bytesNoCopy: ptr, count: size,
                    deallocator: .custom { studioArtworkRelease($0, $1) })
    }
    private static let names = ["A", "B"].flatMap { mode in
        (1...12).map { String($0) + mode }
    }

    private static func code(_ key: String, _ shift: Int) -> UInt8 {
        var text = key
        return text.withUTF8 { studioCamelot($0.baseAddress, $0.count, shift) }
    }

    /// Normalize Camelot, Open Key or musical notation and shift by signed semitones.
    static func camelot(_ key: String, shift: Int = 0) -> String? {
        let value = Int(code(key, shift))
        return (1...names.count).contains(value) ? names[value - 1] : nil
    }

    static let notation = "studio.camelot"
    private static let musical = ["Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "Dbm",
                                  "B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E"]
    static func label(_ key: String, shift: Int = 0, camelot: Bool = UserDefaults.standard.object(forKey: notation) as? Bool ?? true) -> String {
        let value = Int(code(key, shift))
        guard (1...names.count).contains(value) else { return key }
        return camelot ? names[value - 1] : musical[value - 1]
    }

    /// 1 exact, 2 relative, 3 neighboring fifth, 0 otherwise or unknown.
    static func relation(_ key: String, master: String) -> Int {
        Int(studioKeyRelation(code(key, 0), code(master, 0)))
    }

    static func match(_ key: String, now: Int, master: String, shift: Int) -> Int? {
        let lead = code(master, shift), step = studioKeyMatch(code(key, 0), lead)
        guard step != 127 else { return nil }
        return studioKeyMatch(code(key, now), lead) == 0 ? now : Int(step)
    }

    private struct Request: Encodable {
        let bpm, first, duration: Double
        let previous_bpm: Double?
        let hot: [String: Double]
        let memory: [Double]
        let slot: String?
        let at, grid: Double?
        let locks: [String]
        let vocals: [[Double]]
        let genre: String
        let source: String?
        let settled: [String]
        let letters: String?
    }
    struct Sound {
        let data: Data
        let start, count: Int
        let rate: Double
    }

    /// grid is a downbeat reference anywhere in the track. first is the first downbeat.
    /// To rename B to C, use slot: "C", at: hot["B"]. On nil, keep the previous state.
    static func plan(bpm: Double, first: Double, duration: Double,
                     hot: [String: Double], memory: [Double],
                     slot: String? = nil, at: Double? = nil, grid: Double? = nil,
                     locks: [String] = [], vocals: [[Double]] = [], genre: String = "",
                     source: String? = nil, previousBPM: Double? = nil,
                     settled: [String] = [], sound: Sound? = nil) -> CuePlan? {
        let request = Request(bpm: bpm, first: first, duration: duration, previous_bpm: previousBPM, hot: hot, memory: memory,
                              slot: slot, at: at, grid: grid, locks: locks, vocals: vocals, genre: genre,
                              source: source, settled: settled, letters: letters()?.text)
        guard let input = try? JSONEncoder().encode(request) else { return nil }
        var result = [UInt8](repeating: 0, count: 4096)
        let length = input.withUnsafeBytes { data in
            result.withUnsafeMutableBufferPointer { output in
                let request = data.bindMemory(to: UInt8.self).baseAddress!
                guard let sound, sound.count > 0, sound.start >= 0, sound.start + sound.count * 3 <= sound.data.count else {
                    return studioPlan(request, data.count, output.baseAddress!, output.count)
                }
                return sound.data.withUnsafeBytes { bands in
                    studioFollow(request, data.count, bands.bindMemory(to: UInt8.self).baseAddress! + sound.start, sound.count, sound.rate,
                                 output.baseAddress!, output.count)
                }
            }
        }
        guard length > 0, length <= result.count else { return nil }
        return try? JSONDecoder().decode(CuePlan.self, from: Data(result.prefix(length)))
    }

    static func follows(bpm: Double, first: Double, duration: Double, hot: [String: Double], memory: [Double], vocals: [[Double]], genre: String) -> Bool {
        let request = Request(bpm: bpm, first: first, duration: duration, previous_bpm: nil, hot: hot, memory: memory,
                              slot: nil, at: nil, grid: nil, locks: [], vocals: vocals, genre: genre, source: nil, settled: [], letters: letters()?.text)
        guard let input = try? JSONEncoder().encode(request) else { return false }
        return input.withUnsafeBytes { studioFollows($0.bindMemory(to: UInt8.self).baseAddress!, input.count) } == 1
    }

    /// Pass both tracks' nominal BPMs. Multiply the returned rate by the leader's playback rate.
    static func sync(master: Double, masterFirst: Double, masterBPM: Double,
                     follower: Double, followerFirst: Double, followerBPM: Double)
        -> (position: Double, rate: Double)? {
        var values = [Double](repeating: 0, count: 2)
        guard studioSync(master, masterFirst, masterBPM, follower, followerFirst, followerBPM, &values) == 1
        else { return nil }
        return (values[0], values[1])
    }
}

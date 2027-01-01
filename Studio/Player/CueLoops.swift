import Foundation

@_silgen_name("nu_studio_loops")
private func loopsRead(_ input: UnsafePointer<UInt8>, _ count: Int, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int
@_silgen_name("nu_studio_loop_carry")
private func loopsCarry(_ input: UnsafePointer<UInt8>, _ count: Int, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int

struct CueLoops: Codable, Hashable {
    struct Span: Codable, Hashable { var end: Double, beats: Double }
    struct Mark: Codable, Hashable {
        var at, end, beats: Double
        var range: Range<Double> { at..<max(at, end) }
    }
    var hot = [String: Span](), memory = [Mark](), active: Mark?

    var isEmpty: Bool { hot.isEmpty && memory.isEmpty && active == nil }
    func memory(_ at: Double) -> Mark? { memory.first { abs($0.at - at) < 0.002 } }
    mutating func setMemory(_ at: Double, _ mark: Mark?) {
        memory.removeAll { abs($0.at - at) < 0.002 }
        if let mark { memory.append(mark) }
        memory.sort { $0.at < $1.at }
    }

    func same(_ other: CueLoops) -> Bool {
        func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 0.0005 }
        func near(_ a: Mark, _ b: Mark) -> Bool { near(a.at, b.at) && near(a.end, b.end) && near(a.beats, b.beats) }
        return hot.count == other.hot.count && memory.count == other.memory.count && (active == nil) == (other.active == nil)
            && hot.allSatisfy { slot, a in other.hot[slot].map { near(a.end, $0.end) && near(a.beats, $0.beats) } == true }
            && zip(memory, other.memory).allSatisfy { near($0, $1) } && zip([active].compactMap { $0 }, [other.active].compactMap { $0 }).allSatisfy { near($0, $1) }
    }

    private typealias Work = (UnsafePointer<UInt8>, Int, UnsafeMutablePointer<UInt8>, Int) -> Int
    private static func ask(_ request: some Encodable, _ work: Work) -> CueLoops? {
        guard let input = try? JSONEncoder().encode(request) else { return nil }
        var result = [UInt8](repeating: 0, count: 8192)
        let length = input.withUnsafeBytes { work($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &result, result.count) }
        return length > 0 ? try? JSONDecoder().decode(CueLoops.self, from: Data(result.prefix(length))) : nil
    }

    static func raw(_ points: [RawPoint]?, hot: [String: Double], memory: [Double]) -> CueLoops {
        guard let points, points.contains(where: { ($0.loop_time_ms ?? 0) > $0.time_ms }) else { return CueLoops() }
        struct Request: Encodable { let hot: [String: Double], memory: [Double], rawCues: [RawPoint] }
        return ask(Request(hot: hot, memory: memory, rawCues: points), loopsRead) ?? CueLoops()
    }

    func carried(from before: CuePlan, to after: CuePlan, source: String? = nil, target: String? = nil) -> CueLoops {
        guard !isEmpty else { return self }
        struct Side: Encodable {
            let bpm, first: Double, hot: [String: Double], memory: [Double]
            init(_ plan: CuePlan) { (bpm, first, hot, memory) = (plan.bpm, plan.first, plan.hot, plan.memory) }
        }
        struct Request: Encodable { let before, after: Side, loops: CueLoops, source, target: String? }
        return Self.ask(Request(before: Side(before), after: Side(after), loops: self, source: source, target: target), loopsCarry) ?? CueLoops()
    }
}

extension Song {
    var loops: CueLoops { cueLoops ?? CueLoops.raw(rawCues, hot: hot, memory: memory) }
    var locked: Bool {
        guard protected, let rawCues, !rawCues.isEmpty else { return protected && gridless != false }
        return !rawCues.allSatisfy {
            ($0.comment.isEmpty || Deck.letters.contains($0.comment)) && $0.kind != 4 && $0.kind < 10 && !$0.active_loop && ($0.loop_time_ms ?? 0) <= 0 && $0.loop_numerator == 0
        }
    }
    var guarded: Bool { locked || changing || cueLoops?.isEmpty == false }
    var authored: Bool { (locked || cueLoops?.isEmpty == false) && (rawCues?.isEmpty == false || cueLoops?.isEmpty == false) }
    var beyond: Int { rawCues?.filter { (10...17).contains($0.kind) }.count ?? 0 }
    var beyondWords: String? { beyond == 0 ? nil : "\(beyond) more hot \(beyond == 1 ? "cue" : "cues") in Rekordbox (I–P)" }
    mutating func gridded(from before: Song, _ original: Song?) {
        guard original?.gridless == true, bpm != before.bpm || first != before.first else { return }
        gridless = bpm == original?.bpm && first == original?.first
    }
    mutating func setLoops(_ loops: CueLoops) {
        cueLoops = nil
        if !self.loops.same(loops) { cueLoops = loops }
    }
    mutating func carryLoops(from before: Song) {
        let old = before.loops
        if !old.isEmpty { setLoops(old.carried(from: before.layout, to: layout)) }
    }
}

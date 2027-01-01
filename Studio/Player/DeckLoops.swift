import SwiftUI

@_silgen_name("nu_studio_loop_edit")
private func loopEdit(_ input: UnsafePointer<UInt8>, _ count: Int, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int
@_silgen_name("nu_studio_loop_words")
private func loopWords(_ beats: Double, _ seconds: Double, _ short: Bool, _ result: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int

enum LoopHome: Hashable {
    case pad(String), memory(Double), active
}

struct LoopSize: Hashable {
    var beats, seconds: Double
    var short: String { words(true) }
    var long: String { words(false) }
    private func words(_ short: Bool) -> String {
        var text = [UInt8](repeating: 0, count: 64)
        let length = loopWords(beats, seconds, short, &text, text.count)
        return String(decoding: text.prefix(length), as: UTF8.self)
    }
}

enum LoopChange: Encodable {
    case save(CueLoops.Mark), size(beats: Double, beat: Double), drop, active(Bool)
    private enum Key: String, CodingKey { case name, mark, beats, beat, on }
    func encode(to encoder: Encoder) throws {
        var out = encoder.container(keyedBy: Key.self)
        switch self {
        case .save(let mark): try out.encode("save", forKey: .name); try out.encode(mark, forKey: .mark)
        case .size(let beats, let beat): try out.encode("size", forKey: .name); try out.encode(beats, forKey: .beats); try out.encode(beat, forKey: .beat)
        case .drop: try out.encode("drop", forKey: .name)
        case .active(let on): try out.encode("active", forKey: .name); try out.encode(on, forKey: .on)
        }
    }
}

extension CueLoops.Mark {
    var size: LoopSize { LoopSize(beats: beats, seconds: end - at) }
    func matches(_ other: Self) -> Bool { abs(at - other.at) < 0.002 && abs(end - other.end) < 0.002 }
}

extension CueLoops {
    func edited(_ slot: String?, at: Double, _ change: LoopChange) -> CueLoops? {
        struct Request: Encodable { let loops: CueLoops, slot: String?, at: Double, edit: LoopChange }
        guard let input = try? JSONEncoder().encode(Request(loops: self, slot: slot, at: at, edit: change)) else { return nil }
        var result = [UInt8](repeating: 0, count: 8192)
        let length = input.withUnsafeBytes { loopEdit($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &result, result.count) }
        return length > 0 ? try? JSONDecoder().decode(CueLoops.self, from: Data(result.prefix(length))) : nil
    }
}

extension CuePlan {
    func moved(to next: Double, from old: Double?, grid: Double?, duration: Double) -> CuePlan? {
        let anchor = grid ?? first, step = (anchor - first).remainder(dividingBy: 240 / next), pace = old.map { $0 / next } ?? 1
        let at = { [first] (t: Double) in first + (t - first) * pace + step }
        var cues = hot.mapValues(at)
        cues["G"] = hot["G"]
        let marks = memory.map(at)
        guard (Array(cues.values) + marks).allSatisfy({ (0..<duration).contains($0) }) else { return nil }
        return CuePlan(bpm: next, first: anchor, hot: cues, memory: marks, pinkHot: pinkHot, pinkMemory: pinkMemory.map(at))
    }
    func shifted(by step: Double, grid: Double, duration: Double) -> CuePlan? {
        let at = { (t: Double) in max(0, t + step) }
        let cues = hot.mapValues(at), marks = memory.map(at)
        guard (Array(cues.values) + marks).allSatisfy({ $0 < duration }) else { return nil }
        return CuePlan(bpm: bpm, first: grid, hot: cues, memory: marks, pinkHot: pinkHot, pinkMemory: pinkMemory.map(at))
    }
}

struct LoopSpan: Equatable {
    let mark: CueLoops.Mark, cue: StudioGrid.Cue?, active: Bool
    var ink: CGColor { cue?.ink ?? CGColor(gray: 0.96, alpha: 1) }
}

extension Song {
    var loopWords: String? {
        let loops = loops
        guard !loops.isEmpty else { return nil }
        let spans = loops.spans(hot.map { StudioGrid.Cue(slot: $0.key, at: $0.value, pink: false) } + memory.map { StudioGrid.Cue(slot: "M", at: $0, pink: false) })
        return "\(spans.count) \(spans.count == 1 ? "loop" : "loops")"
    }
    var cueWords: String { "\(hot.count) hot cues, \(memory.count) memory cues" + (loopWords.map { ", " + $0 } ?? "") }
}

struct PadLoop: Equatable {
    let size: LoopSize, active, running: Bool
    var spoken: String { (active ? "active loop, " : "loop, ") + size.long + (running ? ", on" : "") }
}

extension CueLoops {
    func spans(_ cues: [StudioGrid.Cue]) -> [LoopSpan] {
        guard !isEmpty else { return [] }
        var found = cues.compactMap { cue -> LoopSpan? in
            let mark = cue.slot == "M" ? memory(cue.at) : hot[cue.slot].map { Mark(at: cue.at, end: $0.end, beats: $0.beats) }
            return mark.map { mark in LoopSpan(mark: mark, cue: cue, active: active.map { $0.matches(mark) } == true) }
        }
        if let active, !found.contains(where: \.active) {
            let cue = cues.filter { abs($0.at - active.at) < 0.002 }.min { $0.slot < $1.slot }
            found.append(LoopSpan(mark: active, cue: cue, active: true))
        }
        return found
    }
}

extension Deck {
    func padLoop(_ letter: String) -> PadLoop? { sign(.pad(letter)) }
    func sign(_ home: LoopHome) -> PadLoop? {
        guard let call = called(home) else { return nil }
        return PadLoop(size: call.mark.size, active: isActive(home), running: loopRange != nil && loopHome == call.home)
    }
    var freeActive: CueLoops.Mark? {
        loops.active.flatMap { active in (Array(hot.values) + memory).contains { abs($0 - active.at) < 0.002 } ? nil : active }
    }
}

extension DeckPaint {
    static func draw(_ g: CGContext, loops: [LoopSpan], axis: WaveAxis, floor: Double, top: Double, overview: Bool, px: Double) {
        let least = overview ? 3.0 : 2, rail = 2.0
        for loop in loops {
            let from = axis.x(loop.mark.at), to = max(from + least, axis.x(loop.mark.end))
            guard to > 0, from < axis.width else { continue }
            let left = (max(-8, from) * px).rounded() / px, right = (min(axis.width + 8, to) * px).rounded() / px
            let area = CGRect(x: left, y: floor, width: right - left, height: top - floor)
            g.setFillColor(loop.ink.copy(alpha: loop.active ? 0.22 : 0.16) ?? loop.ink)
            g.fill(area)
            g.setFillColor(CGColor(gray: 0, alpha: 1))
            g.fill(CGRect(x: left, y: floor + rail, width: area.width, height: 1))
            if loop.active { g.fill(CGRect(x: left, y: top - rail - 1, width: area.width, height: 1)) }
            g.setFillColor(loop.ink)
            g.fill(CGRect(x: left, y: floor, width: area.width, height: rail))
            if loop.active { g.fill(CGRect(x: left, y: top - rail, width: area.width, height: rail)) }
            let post = loop.active ? 1.5 : 1
            for x in [left, right - post] { g.fill(CGRect(x: x, y: floor, width: post, height: area.height)) }
        }
    }
}

struct FreeLoopRows: View {
    @ObservedObject var deck: Deck
    var body: some View {
        if let active = deck.freeActive {
            PanelStepper("Active loop", active.size.long, ("Halve loop", "Double loop"), limits: (!deck.scales(.active, 0.5), !deck.scales(.active, 2)),
                         { deck.scaleLoop(.active, 0.5) }, { deck.scaleLoop(.active, 2) })
            HStack(spacing: 7) {
                Button("Remove loop") { deck.dropLoop(.active) }
                Spacer()
                Text(StudioInk.stamp(active.at)).monospacedDigit().foregroundStyle(StudioInk.second)
            }
        }
    }
}

struct LoopRows: View {
    @ObservedObject var deck: Deck
    let home: LoopHome
    var body: some View {
        if let call = deck.called(home) {
            let active = deck.isActive(home), owner = call.home ?? home
            PanelStepper("Loop", call.mark.size.long, ("Halve loop", "Double loop"), limits: (!deck.scales(owner, 0.5), !deck.scales(owner, 2)),
                         { deck.scaleLoop(owner, 0.5) }, { deck.scaleLoop(owner, 2) })
            HStack(spacing: 7) {
                Button("Active loop") { deck.setActive(owner, !active) }.buttonStyle(PanelButton(filled: active))
                    .accessibilityAddTraits(active ? .isSelected : [])
                if owner != .active { Button("Remove loop") { deck.dropLoop(owner) } }
            }
        }
    }
}

struct PadFace: View {
    let letter: String
    let loop: PadLoop?
    var body: some View {
        if let loop {
            VStack(spacing: -2) {
                name
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 2) { LoopSign(size: 7); length(loop) }
                    length(loop)
                    LoopSign(size: 7)
                }
            }
        } else { name }
    }
    private var name: some View { Text(letter).font(.system(size: 13, weight: .semibold)).fixedSize() }
    private func length(_ loop: PadLoop) -> some View {
        Text(loop.size.short).font(.system(size: 9.5, weight: .semibold).monospacedDigit()).fixedSize()
    }
}

struct LoopSign: View {
    var size: CGFloat = 9
    var body: some View { Image(systemName: "repeat").font(.system(size: size, weight: .bold)).accessibilityHidden(true) }
}

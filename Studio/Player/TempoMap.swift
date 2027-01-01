import Foundation

@_silgen_name("nu_beats_open") private func beatsOpen(_ path: UnsafePointer<UInt8>, _ count: Int) -> StudioCore?
@_silgen_name("nu_beats_knots") private func beatsKnots(_ values: UnsafePointer<Double>, _ count: Int) -> StudioCore?
@_silgen_name("nu_beats_even") private func beatsEven(_ first: Double, _ bpm: Double) -> StudioCore?
@_silgen_name("nu_beats_close") private func beatsClose(_ map: StudioCore)
@_silgen_name("nu_beats_same") private func beatsSame(_ map: StudioCore, _ other: StudioCore) -> Bool
@_silgen_name("nu_beats_varies") private func beatsVaries(_ map: StudioCore) -> Bool
@_silgen_name("nu_beats_covered") private func beatsCovered(_ map: StudioCore, _ from: Double, _ to: Double) -> Double
@_silgen_name("nu_beats_sure") private func beatsSure(_ map: StudioCore, _ at: Double) -> Double
@_silgen_name("nu_beats_beat") private func beatsBeat(_ map: StudioCore, _ at: Double) -> Double
@_silgen_name("nu_beats_time") private func beatsTime(_ map: StudioCore, _ beat: Double) -> Double
@_silgen_name("nu_beats_length") private func beatsLength(_ map: StudioCore, _ at: Double) -> Double
@_silgen_name("nu_beats_pace") private func beatsPace(_ map: StudioCore, _ at: Double, _ reach: Double) -> Double
@_silgen_name("nu_beats_snap") private func beatsSnap(_ map: StudioCore, _ at: Double, _ step: Double, _ end: Double) -> Double
@_silgen_name("nu_beats_land") private func beatsLand(_ map: StudioCore, _ now: Double, _ target: Double, _ step: Double, _ end: Double) -> Double
@_silgen_name("nu_beats_hold")
private func beatsHold(_ map: StudioCore, _ now: Double, _ target: Double, _ step: Double, _ slack: Double, _ end: Double) -> Double
@_silgen_name("nu_beats_step") private func beatsStep(_ map: StudioCore, _ now: Double, _ beats: Double, _ end: Double) -> Double
@_silgen_name("nu_beats_meet")
private func beatsMeet(_ map: StudioCore, _ at: Double, _ lead: StudioCore, _ led: Double, _ ratio: Double, _ step: Double) -> Double
@_silgen_name("nu_beats_tangent") private func beatsTangent(_ map: StudioCore, _ at: Double, _ out: UnsafeMutablePointer<Double>)
@_silgen_name("nu_beats_lines")
private func beatsLines(_ map: StudioCore, _ from: Double, _ to: Double, _ step: Double, _ out: UnsafeMutablePointer<Double>, _ count: Int) -> Int

final class TempoMap: @unchecked Sendable, Equatable {
    let core: StudioCore

    private init?(_ core: StudioCore?) {
        guard let core else { return nil }
        self.core = core
    }
    convenience init?(file: String) { self.init(Array(file.utf8).withUnsafeBufferPointer { $0.baseAddress.flatMap { beatsOpen($0, file.utf8.count) } }) }
    convenience init?(knots: [[Double]]) {
        guard knots.allSatisfy({ $0.count == 2 }) else { return nil }
        self.init(knots.flatMap { $0 }.withUnsafeBufferPointer { $0.baseAddress.flatMap { beatsKnots($0, knots.count) } })
    }
    convenience init?(first: Double, bpm: Double) { self.init(beatsEven(first, bpm)) }
    deinit { beatsClose(core) }
    static func == (a: TempoMap, b: TempoMap) -> Bool { a === b || beatsSame(a.core, b.core) }

    var varies: Bool { beatsVaries(core) }
    func covers(_ from: Double, _ to: Double) -> Bool { beatsCovered(core, from, to) == 1 }
    func usable(_ at: Double) -> Bool { beatsSure(core, at) == 1 }
    func beat(_ at: Double) -> Double { beatsBeat(core, at) }
    func time(_ beat: Double) -> Double { beatsTime(core, beat) }
    func length(_ at: Double) -> Double { beatsLength(core, at) }
    func bpm(_ at: Double) -> Double { 60 * beatsPace(core, at, 1) }
    func snap(_ at: Double, step: Double, end: Double) -> Double { beatsSnap(core, at, step, end) }
    func land(from now: Double, on target: Double, step: Double, end: Double) -> Double { beatsLand(core, now, target, step, end) }
    func hold(from now: Double, on target: Double, step: Double, slack: Double, end: Double) -> Double { beatsHold(core, now, target, step, slack, end) }
    func step(from now: Double, beats: Double, end: Double) -> Double { beatsStep(core, now, beats, end) }
    func meet(_ at: Double, _ lead: TempoMap, at led: Double, ratio: Double, step: Double) -> Double {
        beatsMeet(core, at, lead.core, led, ratio, step)
    }
    func tangent(_ at: Double) -> (first: Double, beat: Double) {
        var out = (0.0, 0.5)
        withUnsafeMutableBytes(of: &out) { beatsTangent(core, at, $0.bindMemory(to: Double.self).baseAddress!) }
        return (out.0, out.1)
    }
    func lines(from: Double, to: Double, step: Int, most: Int = 4096) -> [(at: Double, number: Int)] {
        var out = [Double](repeating: 0, count: most * 2)
        let count = beatsLines(core, from, to, Double(step), &out, most)
        return (0..<count).map { (out[$0 * 2], Int(out[$0 * 2 + 1])) }
    }
}

struct Chase: Equatable {
    let leader: Int
    let ratio, cycle: Double
}

extension StudioTransport {
    func setMap(_ map: TempoMap?) { rack.keep(map, slot) }
    func chase(_ next: Chase?) {
        guard next != chased else { return }
        let last = next ?? chased
        chased = next
        rack.send(slot, .chase, last?.ratio ?? 1, last?.cycle ?? 1, next == nil ? 0 : 1, other: last?.leader ?? slot)
    }
    func meet(_ leader: StudioTransport, ratio: Double, rate: Double?, beats: Double, to t: Double) {
        move(.meet, to: t, ratio, rate ?? 0, beats, other: leader.slot)
    }
    func hop(to t: Double, beats: Double, slack: Double, from now: Double, loop: Range<Double>? = nil) {
        hop(.beatHop, to: t, step: beats, slack: slack, from: now, loop: loop)
    }
    var pace: Double { rackPace(rack.core, UInt32(slot)) }
}

@_silgen_name("nu_rack_pace") private func rackPace(_ rack: StudioCore, _ deck: UInt32) -> Double

extension Deck {
    static let severalTempos = "This grid has several tempos"
    var varies: Bool { tempo != nil }
    var here: Double { tempo?.bpm(position) ?? bpm }

    func flat(_ t: Double) -> Double {
        guard let tempo else { return t }
        return first + (tempo.beat(t) - tempo.beat(first).rounded()) * beat
    }
    func real(_ t: Double) -> Double {
        guard let tempo else { return t }
        return bounded(tempo.time(tempo.beat(first).rounded() + (t - first) / beat))
    }
    func beats(at t: Double) -> Double { tempo?.beat(t) ?? (t - first) / beat }
    func after(_ t: Double, _ beats: Double) -> Double { tempo.map { $0.time($0.beat(t) + beats) } ?? t + beats * beat }
    func landing(on t: Double, from now: Double) -> Double {
        tempo.map { $0.land(from: now, on: t, step: quantum, end: duration) - now } ?? MixKernel.landing(from: now, on: t, step: quantum * beat)
    }
    static func common(_ beats: Double, within most: Double) -> Double {
        [1, 0.5, 0.25, 0.125].first { $0 <= most && abs((beats / $0).rounded() - beats / $0) < 1e-6 } ?? 0
    }
}

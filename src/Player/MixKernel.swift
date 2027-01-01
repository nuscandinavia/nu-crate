import Foundation

typealias StudioCore = UnsafeMutableRawPointer
typealias StudioSamples = UnsafeMutablePointer<Float>

@_silgen_name("nu_mix_fader_db") private func mixFader(_ position: Double) -> Double
@_silgen_name("nu_mix_gain") private func mixGain(_ decibels: Double) -> Double
@_silgen_name("nu_mix_cross") private func mixCross(_ fader: Double, _ right: Bool, _ curve: Double) -> Double
@_silgen_name("nu_mix_filter_level") private func mixFilterLevel(_ knob: Double, _ resonance: Double, _ hertz: Double) -> Double
@_silgen_name("nu_mix_octave") private func mixOctave(_ leader: Double, _ follower: Double) -> Double
@_silgen_name("nu_mix_near") private func mixNear(_ leader: Double, _ follower: Double) -> Bool
@_silgen_name("nu_mix_doubled") private func mixDoubled(_ old: Double, _ new: Double) -> Double
@_silgen_name("nu_mix_density") private func mixDensity(_ bpm: Double) -> Double
@_silgen_name("nu_mix_hold")
private func mixHold(_ now: Double, _ target: Double, _ step: Double, _ slack: Double, _ end: Double) -> Double
@_silgen_name("nu_mix_snap")
private func mixSnap(_ at: Double, _ first: Double, _ step: Double, _ end: Double) -> Double
@_silgen_name("nu_mix_landing")
private func mixLanding(_ now: Double, _ target: Double, _ step: Double) -> Double
@_silgen_name("nu_tempo_snap")
private func tempoSnap(_ bpm: Double, _ now: Double, _ wanted: Double, _ low: Double, _ high: Double) -> Double
@_silgen_name("nu_tempo_step") private func tempoStep(_ bpm: Double, _ now: Double, _ up: Bool) -> Double

enum MixKernel {
    static func wholeTempo(_ bpm: Double, from now: Double, to wanted: Double, within reach: ClosedRange<Double>) -> Double {
        tempoSnap(bpm, now, wanted, reach.lowerBound, reach.upperBound)
    }
    static func nextTempo(_ bpm: Double, from now: Double, up: Bool) -> Double { tempoStep(bpm, now, up) }
    static func faderDB(_ position: Double) -> Double { mixFader(position) }
    static func gain(_ decibels: Double) -> Double { mixGain(decibels) }
    static func cross(_ fader: Double, right: Bool, curve: Double = CrossCurve.saved) -> Double { mixCross(fader, right, curve) }
    static func filterLevel(_ knob: Double, resonance: Double, at hertz: Double) -> Double { mixFilterLevel(knob, resonance, hertz) }
    static func octave(leader: Double, follower: Double) -> Double { mixOctave(leader, follower) }
    static func near(leader: Double, follower: Double) -> Bool { mixNear(leader, follower) }
    static func doubled(_ old: Double, _ new: Double) -> Double? { [mixDoubled(old, new)].first { $0 > 0 } }
    static func density(_ bpm: Double) -> Double { mixDensity(bpm) }
    static func hold(from now: Double, on target: Double, step: Double, slack: Double, end: Double) -> Double {
        mixHold(now, target, step, slack, end)
    }
    static func snap(_ at: Double, first: Double, step: Double, end: Double) -> Double {
        mixSnap(at, first, step, end)
    }
    static func landing(from now: Double, on target: Double, step: Double) -> Double {
        mixLanding(now, target, step)
    }
}

@_silgen_name("nu_rack_new") func rackNew() -> StudioCore
@_silgen_name("nu_rack_warm") func rackWarm()
@_silgen_name("nu_rack_wake") func rackWake(_ rack: StudioCore, _ engine: Double, _ rehearse: Bool)
@_silgen_name("nu_reel_wake") func reelWake(_ reel: StudioCore, _ chunk: Int)
@_silgen_name("nu_iso_decibels") func isoDecibels(_ knob: Double) -> Double
@_silgen_name("nu_rack_open") func rackOpen(_ rack: StudioCore, _ rate: Double)
@_silgen_name("nu_rack_send")
func rackSend(_ rack: StudioCore, _ deck: UInt32, _ code: UInt32, _ other: UInt32,
              _ a: Double, _ b: Double, _ c: Double, _ reel: StudioCore?) -> UInt64
@_silgen_name("nu_rack_hopping") func rackHopping(_ rack: StudioCore, _ deck: UInt32) -> Bool
@_silgen_name("nu_rack_looping")
func rackLooping(_ rack: StudioCore, _ deck: UInt32, _ host: UInt64, _ after: UInt64,
                 _ from: UnsafeMutablePointer<Double>, _ to: UnsafeMutablePointer<Double>) -> Bool
@_silgen_name("nu_rack_under")
func rackUnder(_ rack: StudioCore, _ deck: UInt32, _ host: UInt64, _ after: UInt64,
               _ at: UnsafeMutablePointer<Double>) -> Bool
@_silgen_name("nu_rack_home")
func rackHome(_ rack: StudioCore, _ deck: UInt32, _ host: UInt64, _ after: UInt64,
              _ at: UnsafeMutablePointer<Double>) -> Bool
@_silgen_name("nu_rack_turned") func rackTurned(_ rack: StudioCore, _ deck: UInt32) -> Bool
@_silgen_name("nu_rack_hand") func rackHand(_ rack: StudioCore, _ deck: UInt32) -> UInt32
@_silgen_name("nu_rack_glued") func rackGlued(_ rack: StudioCore, _ deck: UInt32) -> UInt32
@_silgen_name("nu_rack_commit") func rackCommit(_ rack: StudioCore)
@_silgen_name("nu_rack_applied") func rackApplied(_ rack: StudioCore) -> UInt64
@_silgen_name("nu_rack_settle") func rackSettle(_ rack: StudioCore, _ host: UInt64)
@_silgen_name("nu_rack_render")
func rackRender(_ rack: StudioCore, _ deck: UInt32, _ host: UInt64, _ frames: UInt32,
                _ left: StudioSamples, _ right: StudioSamples) -> Bool
@_silgen_name("nu_rack_filter")
func rackFilter(_ rack: StudioCore, _ deck: UInt32, _ frames: UInt32, _ left: StudioSamples, _ right: StudioSamples)
@_silgen_name("nu_rack_strip")
func rackStrip(_ rack: StudioCore, _ deck: UInt32, _ frames: UInt32, _ left: StudioSamples, _ right: StudioSamples)
@_silgen_name("nu_rack_clipped")
func rackClipped(_ rack: StudioCore, _ deck: UInt32, _ right: Bool) -> Bool
@_silgen_name("nu_rack_head")
func rackHead(_ rack: StudioCore, _ deck: UInt32, _ host: UInt64, _ after: UInt64,
              _ at: UnsafeMutablePointer<Double>) -> Bool

@_silgen_name("nu_reel_new") func reelNew(_ frames: Int, _ rate: Double, _ float: Bool) -> StudioCore
@_silgen_name("nu_reel_release") func reelRelease(_ reel: StudioCore)
@_silgen_name("nu_reel_ready") func reelReady(_ reel: StudioCore, _ chunk: Int) -> Bool
@_silgen_name("nu_reel_fill")
func reelFill(_ reel: StudioCore, _ chunk: Int, _ left: StudioSamples, _ right: StudioSamples, _ frames: Int)
@_silgen_name("nu_reel_evict") func reelEvict(_ reel: StudioCore, _ chunk: Int)

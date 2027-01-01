import AVFoundation
import Combine
import QuartzCore

struct HandState {
    var at = Double.nan, since = 0.0, owed = 0.0
    var edge: UInt8 = 0, held: UInt8 = 0
    var turned = false, leaving = false, grown = false
    var spare: (UInt8, UInt8, UInt8) = (0, 0, 0)
}
struct HandScene {
    var time, at, cue, beat, first, end, from, to: Double
    var snaps, gridded, playing, busy: Bool
}
struct HandReply { var act: UInt64 = 0, from = 0.0, to = 0.0, beats = 0.0 }

@_silgen_name("nu_loop_hand")
private func loopHand(_ hand: UnsafeMutablePointer<HandState>, _ word: UInt8, _ value: Double, _ scene: UnsafePointer<HandScene>, _ reply: UnsafeMutablePointer<HandReply>)

enum LoopEdge: UInt8 { case none, start, end }

struct LoopMarks: Equatable {
    var start: Double?
    var edge = LoopEdge.none
}

@MainActor final class HandLoop {
    enum Word: UInt8 { case startDown, startUp, endDown, endUp, turn, pass, size, clear, settle, reset }
    fileprivate var state = HandState()
    fileprivate var own = false
    fileprivate weak var deck: Deck?
    let marks = CurrentValueSubject<LoopMarks, Never>(LoopMarks())
    private var timer: (every: Double, timer: Timer)?
    var start: Double? { state.at.isNaN ? nil : deck?.real(state.at) ?? state.at }
    var edge: LoopEdge { LoopEdge(rawValue: state.edge) ?? .none }

    fileprivate func show(_ deck: Deck) {
        let next = LoopMarks(start: start, edge: edge)
        if marks.value != next { marks.send(next) }
        let every = state.held != 0 ? 0.03 : start != nil || edge != .none ? 0.5 : 0
        guard timer?.every ?? 0 != every else { return }
        timer?.timer.invalidate()
        timer = nil
        guard every > 0 else { return }
        let ticks = Timer(timeInterval: every, repeats: true) { [weak deck] timer in
            MainActor.assumeIsolated { if let deck { deck.mindHand() } else { timer.invalidate() } }
        }
        ticks.tolerance = every / 5
        timer = (every, ticks)
        RunLoop.main.add(ticks, forMode: .common)
    }
}

extension Deck {
    var adjustsLoop: Bool { loopRange != nil && handLoop.edge != .none }
    var startLit: Bool { handLoop.start != nil || loopRange != nil && handLoop.edge != .end }
    var endLit: Bool { loopRange != nil && handLoop.edge != .start }

    private func heard(_ time: UInt64) -> Double {
        let now = StudioRack.host, here = current()
        guard moving, time > 0, time < now, let player else { return here }
        return player.past(at: time) ?? bounded(here - min(0.5, AVAudioTime.seconds(forHostTime: now - time)) * rate * way)
    }
    @discardableResult private func tell(_ word: HandLoop.Word, _ value: Double = 0, at t: Double? = nil) -> Bool {
        handLoop.deck = self
        let scene = HandScene(time: AVAudioTime.seconds(forHostTime: StudioRack.host), at: flat(t ?? current()), cue: flat(cueTimes.value), beat: beat, first: first, end: flat(duration),
                              from: loopRange.map { flat($0.lowerBound) } ?? 0, to: loopRange.map { flat($0.upperBound) } ?? 0, snaps: quantize, gridded: gridded, playing: sounds && !gripped && !turned, busy: queued != nil)
        var reply = HandReply()
        withUnsafePointer(to: scene) { loopHand(&handLoop.state, word.rawValue, value, $0, &reply) }
        switch reply.act {
        case 2: markCue(real(reply.from))
        case 3:
            let from = real(reply.from), to = real(reply.to)
            if reply.beats > 0 && (missingMap || tempo?.covers(from, to) == false) { error = "Beatgrid unavailable here" }
            else { run(CueLoops.Mark(at: from, end: to, beats: reply.beats)) }
        case 4: error = "Loop exceeds track"
        default: break
        }
        if handLoop.marks.value.edge != .none, handLoop.edge == .none { settleLoop() }
        handLoop.show(self)
        return reply.act != 0
    }
    private func run(_ mark: CueLoops.Mark) {
        handLoop.own = true
        enter((loopRange == nil ? nil : loopHome, mark))
        handLoop.own = false
        if !moving, position >= mark.end { seek(mark.at) }
    }

    func loopStart(_ down: Bool, at time: UInt64 = 0) {
        guard loaded else { return }
        adopt()
        tell(down ? .startDown : .startUp, at: heard(time))
    }
    func loopEnd(_ down: Bool, at time: UInt64 = 0) {
        guard loaded else { return }
        adopt()
        tell(down ? .endDown : .endUp, at: heard(time))
    }
    func loopEndExit(_ down: Bool, at time: UInt64 = 0) {
        adopt()
        if down, loopRange != nil || handLoop.start == nil && lastLoop != nil { reloop() } else if down || handLoop.state.held != 0 { loopEnd(down, at: time) }
    }
    func loopStartEnd(_ down: Bool, at time: UInt64 = 0) {
        adopt()
        guard down else { return loopStart(false, at: time) }
        if loopRange != nil { reloop() } else if handLoop.start != nil { loopEnd(true, at: time) } else { loopStart(true, at: time) }
    }

    func adjustLoop(by seconds: Double) -> Bool { adjustsLoop && tell(.turn, seconds) }
    func holdLoop(_ beats: Double) -> Bool { handLoop.state.held != 0 && tell(.size, beats) }
    func dropMark() -> Bool { loopRange == nil && handLoop.start != nil && tell(.clear) }
    func mindHand() { tell(.pass) }
    func releaseLoopHand() {
        if handLoop.state.held != 0 { tell(handLoop.state.held == LoopEdge.start.rawValue ? .startUp : .endUp) }
    }
    func forgetHand() { tell(.reset) }
    func noteLoop(_ range: Range<Double>?) {
        guard !handLoop.own, handLoop.start != nil || handLoop.edge != .none else { return }
        var state = handLoop.state
        var scene = HandScene(time: 0, at: 0, cue: 0, beat: beat, first: first, end: duration, from: 0, to: 0, snaps: false, gridded: false, playing: false, busy: false), reply = HandReply()
        loopHand(&state, HandLoop.Word.settle.rawValue, range.map { flat($0.lowerBound) } ?? .nan, &scene, &reply)
        handLoop.state = state
        handLoop.show(self)
    }
}

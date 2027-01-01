import Foundation

enum Reversal { case off, on, held }

extension Deck {
    var turned: Bool { player?.turned == true }
    var strayed: Bool { turned && player?.under(at: StudioRack.host) == nil }
    var slips: Bool { silent.on || reversal == .held }
    var way: Double { turned ? -1 : 1 }

    func toggleReverse() { reverse(reversal == .on ? .off : .on) }
    func slipReverse(_ down: Bool) {
        if down { reverse(.held) } else if reversal == .held { reverse(.off) }
    }
    private func reverse(_ next: Reversal) {
        guard next != reversal, next == .off || loaded, let player else { return }
        letGo()
        adopt()
        let returns = next == .off && turned && !strayed
        reversal = next
        if returns {
            let to = bounded(player.home(at: StudioRack.host) ?? current())
            player.forward(to: to)
            clock.time = to
            if !silent.on { player.watch(nil) }
        } else {
            let step = playing && quantize && gridded && !varies ? quantum * beat : 0
            player.turn(next == .off ? .forward : next == .on ? .reverse : .censor,
                        first: first, step: step, slack: Self.waits ? Self.grace * rate : step)
        }
        if let queued { drop(on: queued) }
    }
    func turn(like other: Deck) {
        let back = playing && other.strayed
        if !playing { player?.turn(.forward) }
        player?.reel?.turn(back)
        reversal = back ? .on : .off
        reverse(other.reversal == .on && !other.silent.on ? .on : .off)
    }
    func hasten(by seconds: Double) { bend(by: strayed ? -seconds : seconds) }
    func wait(on t: Double, from now: Double, step: Double, slack: Double) -> Double {
        if let tempo { return turned ? 0 : tempo.hold(from: now, on: t, step: quantum, slack: slack, end: duration) }
        return turned ? MixKernel.hold(from: -now, on: -t, step: step, slack: slack, end: 0)
               : MixKernel.hold(from: now, on: t, step: step, slack: slack, end: duration)
    }
}

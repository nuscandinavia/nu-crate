import QuartzCore
import SwiftUI

enum SlipPart: Double { case cue = 1, loop = 2, rest = 4 }

struct SilentSong: Equatable {
    var on = false, rests = false, loops = false
    var pad: String?
}

extension StudioTransport {
    func song(at host: UInt64) -> Double { under(at: host) ?? seconds(at: host) }
}

extension Deck {
    var sounds: Bool { playing && !silent.rests }
    var song: Double { playing ? player?.song(at: StudioRack.host) ?? position : current() }
    var strays: Bool { clock.under.value != nil && loopRange == nil }
    var stays: Bool { silent.pad != nil || silent.rests || loopRange != nil }

    func toggleSlip() { setSlip(!silent.on) }
    func setSlip(_ on: Bool) {
        guard on != silent.on, !on || loaded && player != nil else { return }
        if silent.rests { pause() }
        silent = SilentSong(on: on)
        player?.setSlip(on)
        forget()
    }
    private func forget() {
        player?.watch(nil)
        if clock.under.value != nil { clock.under.send(nil) }
    }
    func watchSong(_ player: StudioTransport, _ host: UInt64) {
        guard slips, player.settled else { return }
        let at = player.under(at: host)
        player.watch(player.home(at: host))
        if silent.on, clock.under.value != at { clock.under.send(at) }
    }
    func songGoesOn(_ player: StudioTransport, _ host: UInt64) -> Bool {
        slips && player.under(at: host).map { $0 < duration } == true
    }

    func leaveSlip() {
        guard silent.on else { return }
        silent = SilentSong(on: true)
        player?.stay()
        forget()
    }
    func endSlipPause() { if silent.rests { pause() } }
    func moveSong() { if silent.on, playing, silent.pad == nil { player?.stay() } }
    func keepSong() { if silent.on, playing { player?.away(.loop) } }
    func keepLoop() { if silent.pad != nil && !silent.loops || silent.rests { player?.away(.loop) } }

    func slipPause() {
        guard let player else { return pause() }
        letGo()
        adopt()
        clock.time = bounded(current())
        queued = nil
        pending = nil
        if loopRange != nil { player.away(.loop) }
        player.rest()
        player.park(position)
        silent.rests = true
    }
    func slipPlay() {
        guard let player, (try? player.prepare()) != nil else {
            pause()
            error = "No sound output. Check Settings › Audio"
            return
        }
        letGo()
        silent.rests = false
        land(.rest, on: player) { player.play() }
    }
    func slipOut() {
        guard let player else { return }
        letGo()
        StudioRack.shared.batch {
            let to = silent.pad != nil || silent.rests || turned ? current() : song
            setLoop(nil)
            come(back: .loop, to: to, player)
        }
    }
    func slipCue(_ letter: String, at t: Double) {
        guard let player else { return }
        let call = stored(letter), rested = silent.rests
        finished = false
        cueTimes.send(t)
        (silent.pad, silent.loops) = (letter, call != nil)
        StudioRack.shared.batch {
            player.away(.cue)
            if call == nil, loopRange?.contains(t) == true { player.away(.loop) }
            if rested {
                silent.rests = false
                player.back(.rest, to: position)
            }
            if !rested, quantize, gridded {
                if Self.waits { drop(on: letter) } else { leap(to: t, into: call) }
            } else {
                if let call { enter(call) } else { leave(t) }
                launch(t, align: quantize)
            }
        }
    }
    func releasePad() {
        guard silent.pad != nil else { return }
        let ends = silent.loops
        (silent.pad, silent.loops) = (nil, false)
        guard playing, let player else { return }
        letGo()
        if queued != nil {
            queued = nil
            pending = nil
        }
        land(.cue, on: player) { if ends, loopRange != nil { setLoop(nil) } }
    }
    private func land(_ part: SlipPart, on player: StudioTransport, _ first: () -> Void) {
        StudioRack.shared.batch {
            let under = song, here = current()
            first()
            come(back: part, to: stays || turned ? here : under, player)
        }
    }
    private func come(back part: SlipPart, to t: Double, _ player: StudioTransport) {
        player.back(part, to: bounded(t))
        clock.time = bounded(t)
    }
    func copySlip(_ other: Deck, _ player: StudioTransport) {
        silent = SilentSong(on: other.silent.on)
        player.setSlip(silent.on)
    }
}

struct SlipMark: View, Equatable {
    let on: Bool
    let hint: String
    let compact: Bool
    let action: () -> Void
    @State private var hovering = false
    nonisolated static func == (a: Self, b: Self) -> Bool { a.on == b.on && a.hint == b.hint && a.compact == b.compact }
    var body: some View {
        Button(action: action) {
            Text("Slip").font(.system(size: compact ? 9.5 : 10, weight: .semibold))
                .foregroundStyle(on ? .black : hovering ? StudioInk.ink : StudioInk.quiet)
                .padding(.horizontal, 5).frame(height: compact ? 13 : 15).fixedSize()
                .background(Capsule(style: .circular).fill(on ? StudioInk.ink : hovering ? StudioInk.hover : .clear))
                .overlay(Capsule(style: .circular).strokeBorder(on ? .clear : StudioInk.edge))
                .offset(y: compact ? 1.5 : 2)
                .frame(height: compact ? 17 : 24)
                .contentShape(Rectangle())
        }
        .onHover { hovering = $0 }
        .help((on ? "Slip on · The track runs on under loops, held cues, scratches and pauses" : "Slip off · Loops, cues, scratches and pauses move the track") + hint)
        .accessibilityLabel("Slip")
        .accessibilityValue(on ? "On" : "Off")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

final class SlipLine: CALayer {
    private let core = CALayer()

    override init() {
        super.init()
        anchorPoint = .zero
        isHidden = true
        backgroundColor = CGColor(gray: 0, alpha: 0.86)
        core.backgroundColor = CGColor(gray: 1, alpha: 1)
        addSublayer(core)
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }

    func show(_ x: CGFloat?, from low: CGFloat, to high: CGFloat, within width: CGFloat) {
        guard let x, x >= 0, x <= width else { return isHidden = true }
        isHidden = false
        frame = CGRect(x: x - 1.5, y: low, width: 3, height: max(0, high - low))
        core.frame = bounds.insetBy(dx: 1, dy: 0)
    }
}

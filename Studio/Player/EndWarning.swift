import AppKit
import AVFoundation
import QuartzCore
import SwiftUI

private struct EndChannel {
    var at, end, rate, fader, high, mid, low, filter, turn: Double
    var plays, cuts, circles: Bool
}
private struct EndSign {
    var channel: Int32 = -1, stage: Int32 = 0
    var left = 0.0
}
@_silgen_name("nu_studio_ending")
private func findEnding(_ channels: UnsafePointer<EndChannel>, _ count: Int, _ out: UnsafeMutablePointer<EndSign>) -> Bool
@_silgen_name("nu_studio_silence")
private func findSilence(_ bins: UnsafePointer<UInt8>, _ count: Int, _ rate: Double) -> Double

@MainActor final class EndWarning {
    static let shared = EndWarning()
    struct Sign: Equatable { var stage = 0, seconds = 0 }
    @MainActor private final class Music {
        let revision: Int, end: Double
        init(_ deck: Deck) {
            revision = deck.revision
            guard let sound = deck.bands.sound else { end = deck.duration; return }
            let found = sound.data.withUnsafeBytes {
                findSilence($0.bindMemory(to: UInt8.self).baseAddress! + sound.start, sound.count, sound.rate)
            }
            end = found > 0 ? min(found, deck.duration) : deck.duration
        }
    }
    private var marks = NSHashTable<EndMark>.weakObjects()
    private var music = NSMapTable<Deck, Music>.weakToStrongObjects()
    private var looked: UInt64 = 0
    private(set) weak var deck: Deck?
    private(set) var sign = Sign()
    private(set) var since = CACurrentMediaTime()

    func join(_ mark: EndMark) {
        marks.add(mark)
        mark.show(mark.deck === deck ? sign : Sign())
    }
    func tick(_ host: UInt64) {
        guard host < looked || AVAudioTime.seconds(forHostTime: host - looked) >= (deck == nil ? 0.1 : 0.03) else { return }
        look(StudioFrames.shared.decks, host)
    }
    func look(_ decks: [Deck], _ host: UInt64) {
        looked = host
        let cuts = EQMode.saved != .eq
        let channels = decks.map { channel($0, cuts) }
        var found = EndSign()
        guard !decks.isEmpty, findEnding(channels, decks.count, &found) else { return show(nil, Sign()) }
        show(decks[Int(found.channel)], Sign(stage: Int(found.stage), seconds: Int(found.left.rounded(.up))))
    }
    func end(_ deck: Deck) -> Double {
        if let known = music.object(forKey: deck), known.revision == deck.revision { return known.end }
        let found = Music(deck)
        music.setObject(found, forKey: deck)
        return found.end
    }
    private func channel(_ deck: Deck, _ cuts: Bool) -> EndChannel {
        let eq = deck.eq
        return EndChannel(at: deck.clock.under.value ?? deck.clock.time, end: end(deck), rate: deck.rate, fader: deck.stems.usable && !StemPart.allCases.contains(where: deck.stems.heard) ? 0 : deck.mixGain,
                          high: eq.high, mid: eq.mid, low: eq.low, filter: deck.filter, turn: deck.loops.active?.at ?? .nan,
                          plays: deck.sounds && deck.held == nil, cuts: cuts, circles: deck.loopRange != nil || deck.strayed)
    }
    private func show(_ next: Deck?, _ sign: Sign) {
        guard next !== deck || sign != self.sign else { return }
        if next !== deck || sign.stage != self.sign.stage { since = CACurrentMediaTime() }
        deck = next
        self.sign = sign
        for mark in marks.allObjects { mark.show(mark.deck === next ? sign : Sign()) }
    }
}

struct EndSpot: NSViewRepresentable {
    let deck: Deck
    var strip = false
    func makeNSView(context: Context) -> EndMark { EndMark(deck, strip) }
    func updateNSView(_ view: EndMark, context: Context) {
        guard view.deck !== deck else { return }
        view.deck = deck
        EndWarning.shared.join(view)
    }
}

final class EndMark: NSView {
    weak var deck: Deck?
    private let strip: Bool
    private let sheet = CALayer(), plate = CALayer(), digits = CATextLayer()
    private var sign = EndWarning.Sign()

    init(_ deck: Deck, _ strip: Bool) {
        self.deck = deck
        self.strip = strip
        super.init(frame: .zero)
        wantsLayer = true
        sheet.opacity = 0
        layer?.addSublayer(sheet)
        sheet.addSublayer(plate)
        if strip { plate.backgroundColor = Self.white } else { plate.addSublayer(digits) }
        EndWarning.shared.join(self)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func layout() {
        super.layout()
        still { place() }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, sign.stage > 0 { still { draw(0) } }
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        still { place() }
    }

    func show(_ next: EndWarning.Sign) {
        guard next != sign else { return }
        let old = sign
        sign = next
        if next.stage > 0 { still { draw(old.stage) } }
        sheet.fade(to: next.stage > 0 ? 1 : 0)
        if next.stage == 0 { plate.removeAnimation(forKey: "breath") }
        guard !strip else { return }
        setAccessibilityElement(next.stage > 0)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel("Deck \(deck?.number ?? 0) ends soon and nothing else plays")
        setAccessibilityValue(next.seconds == 1 ? "1 second" : "\(next.seconds) seconds")
    }

    private static let white = CGColor(gray: 0.96, alpha: 1), black = CGColor(gray: 0, alpha: 1)
    private static let halves = [1.2, 0.6, 0.4]
    private static let glow: [Float] = [0.22, 0.4, 0.5]
    private func still(_ work: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        work()
        CATransaction.commit()
    }
    private func draw(_ old: Int) {
        if !strip { place() }
        guard strip, sign.stage != old else { return }
        let high = Self.glow[sign.stage - 1]
        plate.opacity = high / 2
        breathe(sign.stage == 1 ? 0 : high, sign.stage == 1 ? high : 0)
    }
    private func breathe(_ from: Float, _ to: Float) {
        let step = CABasicAnimation(keyPath: "opacity")
        step.fromValue = from
        step.toValue = to
        step.duration = Self.halves[sign.stage - 1]
        step.beginTime = plate.convertTime(EndWarning.shared.since, from: nil)
        step.autoreverses = true
        step.repeatCount = .infinity
        step.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        step.isRemovedOnCompletion = false
        plate.add(step, forKey: "breath")
    }
    private func place() {
        guard !strip else { plate.frame = bounds; return }
        guard sign.stage > 0, bounds.height > 0 else { return }
        let size = min(64, (bounds.height * 0.8).rounded()), font = NSFont.monospacedDigitSystemFont(ofSize: size, weight: .medium)
        let text = NSAttributedString(string: String(format: "%d:%02d", sign.seconds / 60, sign.seconds % 60),
                                      attributes: [.font: font, .foregroundColor: Self.white])
        let wide = ceil(text.size().width), high = ceil(font.ascender - font.descender), side = (size * 0.22).rounded()
        plate.backgroundColor = Self.black
        plate.frame = CGRect(x: 20, y: 0, width: wide + side * 2, height: bounds.height)
        digits.contentsScale = window?.backingScaleFactor ?? 2
        digits.string = text
        digits.frame = CGRect(x: side, y: ((bounds.height - font.capHeight) / 2 + font.descender).rounded(), width: wide, height: high)
    }
}

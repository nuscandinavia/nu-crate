import SwiftUI
import QuartzCore

struct ChannelMeter: NSViewRepresentable {
    let deck: Deck
    func makeNSView(context: Context) -> MixerMeterView { MixerMeterView(frame:.zero) }
    func updateNSView(_ view: MixerMeterView, context: Context) { view.connect(deck) }
    static func dismantleNSView(_ view: MixerMeterView, coordinator: ()) { view.connect(nil) }
}

// Give the top 12 dB half the travel. The numbers in the shared scale use
// exactly the same coordinate transform as the two illuminated rails.
enum MeterScale {
    static let foot: CGFloat = 6
    static let head: CGFloat = 14
    static let lamp: CGFloat = 5
    static func fraction(_ db: CGFloat) -> CGFloat {
        max(0, min(1, db > -12 ? 1 + db / 24 : (db + 48) / 72))
    }
    static func fraction(amplitude: Float) -> CGFloat {
        amplitude > 0 ? fraction(CGFloat(20 * log10f(amplitude))) : 0
    }
}

// StudioFrames already batches all playing decks into one disabled-actions
// transaction. Only move the fill and the peak when their pixel changes.
final class MixerMeterView: NSView {
    final class Rail {
        static let calm = CGColor(gray:0.62,alpha:1)
        static let hot = CGColor(gray:1,alpha:1)
        let track = CALayer()
        let headroom = CALayer()
        let fill = CALayer()
        let over = CALayer()
        let peak = CALayer()
        private var worst: Float = 0
        init(in root: CALayer) {
            track.backgroundColor = CGColor(gray:0.2,alpha:1)
            headroom.backgroundColor = track.backgroundColor
            fill.backgroundColor = Self.calm
            over.backgroundColor = Self.hot
            over.isHidden = true
            peak.backgroundColor = Self.hot
            // Pause and unload can also reset these layers outside StudioFrames.
            for item in [track,headroom,fill,over,peak] {
                item.actions = ["bounds":NSNull(), "position":NSNull(), "backgroundColor":NSNull(), "hidden":NSNull(), "cornerRadius":NSNull()]
                root.addSublayer(item)
            }
        }
        func position(_ rect: CGRect) {
            track.frame = rect
            let side = min(rect.width, MeterScale.lamp)
            headroom.frame = CGRect(x:rect.midX - side / 2, y:rect.maxY + MeterScale.head - 2.5 - side, width:side, height:side)
            track.cornerRadius = rect.width / 2
            for item in [headroom,over] { item.cornerRadius = side / 2 }
            over.frame = headroom.frame
        }
        func show(_ lane: MeterReading.Lane, scale: CGFloat) {
            let rect = track.frame
            func distance(_ value: Float) -> CGFloat {
                (MeterScale.fraction(amplitude:value) * rect.height * scale).rounded() / scale
            }
            let level = CGRect(x:rect.minX, y:rect.minY, width:rect.width, height:distance(lane.rms))
            if fill.frame != level {
                fill.frame = level
                fill.cornerRadius = min(level.width, level.height) / 2
            }
            let point = distance(lane.peak)
            let line = CGRect(x:rect.minX, y:rect.minY + max(0,point-1.5), width:rect.width, height:point > 0 ? 1.5 : 0)
            if peak.frame != line { peak.frame = line }
            worst = lane.clipped ? max(worst, lane.peak) : 0
            let clips = worst > 1
            if over.isHidden == clips {
                over.isHidden = !clips
                fill.backgroundColor = clips ? Self.hot : Self.calm
            }
        }
    }

    private weak var deck: Deck?
    private let left: Rail
    private let right: Rail
    private var reading = MeterReading()
    private var scale: CGFloat = 1
    override init(frame: NSRect) {
        let root = CALayer()
        left = Rail(in:root)
        right = Rail(in:root)
        super.init(frame:frame)
        layer = root
        wantsLayer = true
        toolTip = "Left and right level before the fader · White line holds the peak · The dots above 0 light up when the deck clips"
        setAccessibilityElement(true)
        setAccessibilityRole(.levelIndicator)
    }
    required init?(coder: NSCoder) { nil }
    override func accessibilityValue() -> Any? {
        func describe(_ lane: MeterReading.Lane) -> String {
            let level = lane.rms > 0.00001 ? String(format:"%.1f dBFS",20 * log10f(lane.rms)) : "silent"
            return lane.clipped && lane.peak > 1 ? level + ", clipping" : level
        }
        return "Left \(describe(reading.left)), right \(describe(reading.right))"
    }
    func connect(_ next: Deck?) {
        guard deck !== next else { return }
        if deck?.meterView === self { deck?.meterView = nil }
        deck = next
        deck?.meterView = self
        if let deck { setAccessibilityLabel("Deck \(deck.number) pre-fader VU meter") }
        show(.init())
    }
    override func layout() {
        super.layout()
        guard bounds.width >= 2, bounds.height > MeterScale.foot + MeterScale.head else { return }
        scale = window?.backingScaleFactor ?? 1
        let rect = CGRect(x:0, y:MeterScale.foot, width:bounds.width, height:bounds.height - MeterScale.foot - MeterScale.head)
        let gap: CGFloat = bounds.width < 10 ? 1 : 2
        let width = (rect.width - gap) / 2
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        left.position(CGRect(x:0, y:rect.minY, width:width, height:rect.height))
        right.position(CGRect(x:width+gap, y:rect.minY, width:width, height:rect.height))
        show(reading)
        CATransaction.commit()
    }
    func show(_ value: MeterReading) {
        reading = value
        left.show(value.left,scale:scale)
        right.show(value.right,scale:scale)
    }
}

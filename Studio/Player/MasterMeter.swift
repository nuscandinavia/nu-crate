import QuartzCore
import SwiftUI

@_silgen_name("nu_rack_gauge") private func rackGauge(_ rack: StudioCore, _ on: Bool)
@_silgen_name("nu_rack_master") private func rackMaster(_ rack: StudioCore, _ values: StudioSamples)

enum MasterLimiter {
    static let key = "studio.limiter"
    static let standard = true
    static var saved: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? standard }
}

struct MasterReading: Equatable {
    var levels = MeterReading()
    var cut: Float = 0
    var taken: Float { -20 * log10f(max(0.001, 1 - cut)) }
}

@MainActor enum MasterGauge {
    fileprivate static let views = NSHashTable<MasterGaugeView>.weakObjects()
    private static var live = false

    static func tick() {
        let shown = views.allObjects
        guard !shown.isEmpty else { return rest() }
        if !live {
            live = true
            rackGauge(StudioRack.shared.core, true)
        }
        let now = reading
        for view in shown { view.show(now) }
    }
    static func rest() {
        guard live else { return }
        live = false
        rackGauge(StudioRack.shared.core, false)
        for view in views.allObjects { view.show(.init()) }
    }
    static var reading: MasterReading {
        withUnsafeTemporaryAllocation(of: Float.self, capacity: 7) { values in
            values.initialize(repeating: 0)
            rackMaster(StudioRack.shared.core, values.baseAddress!)
            let out = Float(MasterLevel.gain(StudioRack.shared.master))
            func lane(_ at: Int) -> MeterReading.Lane {
                .init(rms: values[at] * out, peak: values[at + 1] * out, clipped: values[at + 2] > 0 && (out == 1 || values[at + 1] * out > 1))
            }
            return MasterReading(levels: .init(left: lane(0), right: lane(3)), cut: values[6])
        }
    }
}

struct MasterMeter: View {
    @AppStorage(MasterLimiter.key) private var on = MasterLimiter.standard
    @State private var hover = false

    var body: some View {
        ZStack {
            Levels(on: on, hover: hover)
            Button { on.toggle() } label: { Color.clear.contentShape(Rectangle()) }
                .buttonStyle(.plain).onHover { hover = $0 }
                .help("Master level. The limiter is \(on ? "on" : "off"), click to turn it \(on ? "off" : "on")")
                .accessibilityLabel("Limiter").accessibilityValue(on ? "On" : "Off")
        }
    }

    private struct Levels: NSViewRepresentable {
        let on: Bool
        let hover: Bool
        func makeNSView(context: Context) -> MasterMeterView { MasterMeterView(frame: .zero) }
        func updateNSView(_ view: MasterMeterView, context: Context) { view.dress(on, hover) }
    }
}

class MasterGaugeView: NSView {
    private(set) var reading = MasterReading()

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.levelIndicator)
        setAccessibilityLabel("Master level")
    }
    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func accessibilityValue() -> Any? {
        let sides = [("Left", reading.levels.left), ("right", reading.levels.right)].map { name, lane in
            name + " " + (lane.rms > 0.00001 ? String(format: "%.1f dBFS", 20 * log10f(lane.rms)) : "silent") + (lane.clipped ? ", clipping" : "")
        }
        return sides.joined(separator: ", ") + (reading.taken >= 0.1 ? String(format: ", limiter takes %.1f dB", reading.taken) : "")
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { MasterGauge.views.remove(self) } else { MasterGauge.views.add(self) }
    }
    func show(_ next: MasterReading) { reading = next }
}

final class MasterMeterView: MasterGaugeView {
    private let rails: [MixerMeterView.Rail]
    private let cuts = [CALayer(), CALayer()]
    private let lids = [CALayer(), CALayer()]
    private var on = true
    private var hover = false
    private var scale: CGFloat = 1

    override init(frame: NSRect) {
        let root = CALayer()
        rails = [.init(in: root), .init(in: root)]
        super.init(frame: frame)
        layer = root
        wantsLayer = true
        for item in cuts + lids {
            item.backgroundColor = MixerMeterView.Rail.hot
            item.actions = ["bounds": NSNull(), "position": NSNull(), "backgroundColor": NSNull(), "hidden": NSNull()]
            root.addSublayer(item)
        }
        dress(on, hover)
    }
    required init?(coder: NSCoder) { nil }

    func dress(_ on: Bool, _ hover: Bool) {
        (self.on, self.hover) = (on, hover)
        for (rail, lid) in zip(rails, lids) {
            rail.track.backgroundColor = on ? CGColor(gray: hover ? 0.3 : 0.2, alpha: 1) : .black
            rail.track.borderColor = CGColor(gray: hover ? 0.48 : 0.3, alpha: 1)
            rail.track.borderWidth = on ? 0 : 1
            rail.headroom.isHidden = on
            lid.isHidden = !on
        }
        show(reading)
    }
    override func layout() {
        super.layout()
        guard bounds.width >= 12, bounds.height > MeterScale.foot + MeterScale.head else { return }
        scale = window?.backingScaleFactor ?? 1
        let wide: CGFloat = 4
        for ((rail, lid), x) in zip(zip(rails, lids), [0, bounds.maxX - wide]) {
            rail.position(CGRect(x: x, y: MeterScale.foot, width: wide, height: bounds.height - MeterScale.foot - MeterScale.head))
            lid.frame = CGRect(x: x, y: rail.track.frame.maxY + 1.5, width: wide, height: 1.5)
        }
        show(reading)
    }
    override func show(_ next: MasterReading) {
        super.show(next)
        let deep = 1 - MeterScale.fraction(CGFloat(-next.taken))
        for ((rail, cut), lane) in zip(zip(rails, cuts), [next.levels.left, next.levels.right]) {
            rail.show(lane, scale: scale)
            let rect = rail.track.frame
            let height = next.taken < 0.1 ? 0 : max(1.5, (deep * rect.height * scale).rounded() / scale)
            let band = CGRect(x: rect.midX - 1, y: rect.maxY - height, width: 2, height: height)
            if cut.frame != band { cut.frame = band }
            if rail.peak.isHidden != (height > 0) { rail.peak.isHidden = height > 0 }
        }
    }
}

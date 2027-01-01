import QuartzCore
import SwiftUI

enum MasterLevel {
    static let key = "studio.masterLevel"
    static let standard = 1.0
    static var saved: Double { bounded(UserDefaults.standard.object(forKey: key) as? Double ?? standard) }
    static func bounded(_ place: Double) -> Double { place.isFinite ? min(1, max(0, place)) : standard }
    static func save(_ place: Double) { UserDefaults.standard.set((bounded(place) * 480).rounded() / 480, forKey: key) }
    static func decibels(_ place: Double) -> Double {
        let place = bounded(place)
        return place <= 0 ? -.infinity : place >= 1 ? 0 : place > 0.5 ? (place - 1) * 24 : place * 72 - 48
    }
    static func gain(_ place: Double) -> Double { bounded(place) <= 0 ? 0 : MixKernel.gain(decibels(place)) }
    static func name(_ place: Double) -> String { written(decibels(place)) }
}

private func written(_ value: Double) -> String { decibels(value) }

struct MasterBar: View {
    static let size = CGSize(width: 184, height: 34), least: CGFloat = 124, inset: CGFloat = 14
    var decks = 2
    @State private var open = false
    @State private var hovering = false

    var body: some View {
        GeometryReader { room in
            MasterRamp(size: CGSize(width: room.size.width, height: Self.size.height), inset: Self.inset, lit: hovering || open) { open.toggle() }
        }
            .frame(minWidth: Self.least, idealWidth: Self.size.width, maxWidth: Self.size.width, minHeight: Self.size.height, maxHeight: Self.size.height)
            .overlay(Capsule(style: .circular).strokeBorder(open ? StudioInk.second : hovering ? StudioInk.quiet : StudioInk.edge).allowsHitTesting(false))
            .contentShape(.focusEffect, Capsule(style: .circular))
            .contentShape(.interaction, Rectangle().inset(by: -MasterRamp.spare))
            .onHover { hovering = $0 }
            .contextMenu { MixerMenu() }
            .help(open ? "" : "Master level. Click for sound settings, drag or scroll to change it")
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { open.toggle() }
            .popover(isPresented: $open, arrowEdge: .bottom) { MasterPanel(decks: decks).studioFocusBoundary { open = false } }
    }
}

struct MasterRamp: View {
    static let spare: CGFloat = 8
    let size: CGSize
    let inset: CGFloat
    var lit = false
    var click: (() -> Void)?
    @AppStorage(MasterLevel.key) private var place = MasterLevel.standard
    @State private var held = false
    @State private var turn: (place: Double, left: Double, at: Double)?
    @State private var telling = 0
    @State private var told = 0
    private var wide: CGFloat { size.width - 2 * inset }

    var body: some View {
        let level = MasterLevel.bounded(place)
        ZStack(alignment: .leading) {
            Ticks(level: level, lit: lit || held, inset: inset, large: click == nil)
            if click != nil, held || telling != told { stamp(level) }
        }
        .frame(width: size.width, height: size.height)
        .overlay {
            MasterGrab(place: level, inset: inset, jumps: click == nil, move: put, hold: { held = $0 }, click: click ?? {})
                .overlay(StemWheel(live: true, turn: roll))
                .padding(.top, click == nil ? 0 : -Self.spare)
                .padding(.bottom, click == nil ? -MasterPanel.foot : -Self.spare)
        }
        .task(id: telling) {
            guard telling != told, (try? await Task.sleep(for: .milliseconds(900))) != nil else { return }
            told = telling
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Master level").accessibilityValue(MasterLevel.name(level) + " dB")
        .accessibilityAdjustableAction { put(level + ($0 == .increment ? 0.02 : -0.02)) }
    }

    private func stamp(_ level: Double) -> some View {
        Text(MasterLevel.name(level)).font(.system(size: 10.5, weight: .semibold).monospacedDigit())
            .foregroundStyle(Color.black).frame(width: 40, height: 18)
            .background(Capsule(style: .circular).fill(.white))
            .background(Capsule(style: .circular).fill(.black).padding(-2))
            .offset(x: min(size.width - 48, max(8, inset + wide * level - 20)))
            .allowsHitTesting(false)
    }
    private func put(_ raw: Double) {
        let next = raw > 0.985 ? 1 : max(0, raw)
        if abs(next - place) > 1 / 960 { MasterLevel.save(next) }
        telling += 1
    }
    private func roll(_ step: Double) {
        let now = CACurrentMediaTime(), from = turn.flatMap { now - $0.at < 0.5 && $0.left == place ? $0.place : nil } ?? place
        let raw = min(1, max(0, from + step))
        put(raw)
        turn = (raw, MasterLevel.saved, now)
    }

    private struct Ticks: NSViewRepresentable {
        let level: Double
        let lit: Bool
        let inset: CGFloat
        let large: Bool
        func makeNSView(context: Context) -> MasterRampView { MasterRampView(inset: inset, large: large) }
        func updateNSView(_ view: MasterRampView, context: Context) { view.dress(level, lit) }
    }
}

struct MasterGrab: NSViewRepresentable {
    let place: Double
    let inset: CGFloat
    let jumps: Bool
    let move: (Double) -> Void
    let hold: (Bool) -> Void
    let click: () -> Void
    func makeNSView(context: Context) -> MasterGrabView { MasterGrabView() }
    func updateNSView(_ view: MasterGrabView, context: Context) { view.now = self }
}

final class MasterGrabView: NSControl {
    static let near: CGFloat = 12, patience = 0.22
    static var event: () -> NSEvent? = { NSApp.currentEvent }
    var now: MasterGrab?
    private var grip: (place: Double, x: CGFloat, moving: Bool, waking: Bool)?
    private var press = 0

    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let event = Self.event() else { return super.hitTest(point) }
        switch event.type {
        case .leftMouseDown: return event.modifierFlags.contains(.control) ? nil : super.hitTest(point)
        case .leftMouseDragged, .leftMouseUp: return grip == nil ? nil : super.hitTest(point)
        default: return nil
        }
    }

    private func across(_ event: NSEvent) -> CGFloat { convert(event.locationInWindow, from: nil).x }
    private var wide: CGFloat { max(1, bounds.width - 2 * (now?.inset ?? 0)) }

    override func mouseDown(with event: NSEvent) {
        guard let now else { return }
        let x = across(event), away = far(x, now)
        grip = (now.place, x, now.jumps, window?.isKeyWindow == false)
        press += 1
        guard now.jumps else {
            let press = press
            if away { DispatchQueue.main.asyncAfter(deadline: .now() + Self.patience) { [weak self] in self?.rest(press) } }
            return
        }
        now.hold(true)
        if event.clickCount == 2 {
            grip?.place = MasterLevel.standard
            now.move(MasterLevel.standard)
        } else if away {
            grip?.place = place(x, now)
            now.move(place(x, now))
        }
    }
    private func place(_ x: CGFloat, _ now: MasterGrab) -> Double { min(1, max(0, Double((x - now.inset) / wide))) }
    private func far(_ x: CGFloat, _ now: MasterGrab) -> Bool { abs(x - now.inset - wide * CGFloat(now.place)) > Self.near }
    private func rest(_ pressed: Int) {
        guard pressed == press, let now, let held = grip, !held.moving else { return }
        grip?.place = place(held.x, now)
        grip?.moving = true
        now.hold(true)
        now.move(place(held.x, now))
    }
    override func mouseDragged(with event: NSEvent) {
        guard let now, var held = grip else { return }
        let x = across(event), gone = x - held.x
        if !held.moving {
            let away = far(held.x, now)
            guard abs(gone) > (away ? 2 : 0.5) else { return }
            if away { held.place = place(held.x, now) }
            now.hold(true)
        }
        held.place = min(1, max(0, held.place + Double(gone / wide) * (event.modifierFlags.contains(.shift) ? 0.2 : 1)))
        (held.x, held.moving) = (x, true)
        grip = held
        now.move(held.place)
    }
    override func mouseUp(with event: NSEvent) {
        guard let now, let held = grip else { return }
        grip = nil
        if held.moving { now.hold(false) } else if !held.waking { now.click() }
    }
}

struct MasterPanel: View {
    static let marks: [Double] = [-36, -24, -12, -6, -3, 0], width: CGFloat = 340, track = CGSize(width: 298, height: 60), lead: CGFloat = 8, foot: CGFloat = 17
    var decks = 2
    @AppStorage(MasterLevel.key) private var place = MasterLevel.standard
    @AppStorage("studio.headroom") private var headroom = 6
    @AppStorage(MasterLimiter.key) private var limiter = MasterLimiter.standard
    @AppStorage(Loudness.key) private var auto = false
    @AppStorage(LoadLock.key) private var locked = LoadLock.usual
    @ObservedObject private var audio = AudioOutputs.shared
    @ObservedObject private var phones = Headphones.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                heading("Master")
                Spacer()
                Text(MasterLevel.name(place) + " dB").font(.system(size: 13, weight: .medium).monospacedDigit()).accessibilityHidden(true)
            }
            VStack(alignment: .trailing, spacing: 4) {
                HStack(spacing: 2) {
                    VStack(spacing: 14) { ForEach(["L", "R"], id: \.self) { Text($0).font(.system(size: 10.5)).foregroundStyle(StudioInk.quiet) } }
                        .frame(width: 8, alignment: .leading).accessibilityHidden(true)
                    MasterRamp(size: Self.track, inset: Self.lead)
                }
                scale
            }.padding(.top, 2).padding(.bottom, 6)
            row("Master output") {
                StudioChoice(label: "Master output", values: audio.offered, value: Binding(get: { audio.chosen }, set: { audio.choose($0) }), widest: 170, title: audio.called)
            }
            row("Headroom") { StudioSegments(label: "Headroom", values: [6, 0], value: $headroom) { $0 == 0 ? "None" : "6 dB" }.buttonStyle(.plain) }
            HStack(spacing: 28) {
                flag("Limiter", $limiter) { MasterTaken().frame(width: 40, height: 20).opacity(limiter ? 1 : 0) }
                flag("Auto gain", $auto)
            }.frame(minHeight: 30)
            flag("Load lock", $locked) { Text("Playing decks").font(.system(size: 12)).foregroundStyle(StudioInk.quiet).fixedSize().accessibilityHidden(true) }
                .help("A playing deck keeps its track").frame(minHeight: 30)
            StudioInk.rule.frame(height: 1).padding(.vertical, 6)
            HStack {
                heading("Headphones")
                Spacer(minLength: 8)
                StudioChoice(label: "Headphones", values: phones.choices, value: Binding(get: { phones.chosen }, set: { phones.choose($0) }), widest: 140, title: ListenPanel.name(phones))
            }
            if let hint = SoundHints.phones(phones) {
                Text(hint).font(.system(size: 12)).foregroundStyle(StudioInk.quiet).fixedSize(horizontal: false, vertical: true)
            }
            if phones.active {
                row("Cue") {
                    HStack(spacing: 6) { ForEach(1...max(2, decks), id: \.self, content: cue) }
                }
                level("Level", phones.level, 0.75, SoundKnob.fader) { phones.set(level: $0) }
                level("Cue / master", phones.mix, 0.5, SoundKnob.share) { phones.set(mix: $0) }
                let early = ("Pre-EQ cue", Binding(get: { phones.early }, set: { phones.set(early: $0) }))
                pair(phones.divided ? nil : ("Split cue", Binding(get: { phones.apart }, set: { phones.set(apart: $0) })), early)
            }
        }
        .deckPanel(Self.width)
        .onAppear { audio.watch() }
    }

    private var scale: some View {
        ZStack(alignment: .topLeading) {
            ForEach(Self.marks, id: \.self) { mark in
                let at = Self.lead + (Self.track.width - 2 * Self.lead) * MeterScale.fraction(mark)
                Text(mark == 0 ? "0" : "−\(Int(-mark))").font(.system(size: 10.5).monospacedDigit()).foregroundStyle(StudioInk.quiet)
                    .frame(width: 30).offset(x: at - 15)
            }
        }
        .frame(width: Self.track.width, height: 13, alignment: .topLeading).allowsHitTesting(false).accessibilityHidden(true)
    }
    private func heading(_ text: String) -> some View { Text(text).font(StudioInk.title(16)).accessibilityAddTraits(.isHeader) }
    private func row<Content: View>(_ label: String, @ViewBuilder _ content: () -> Content) -> some View {
        HStack {
            Text(label).foregroundStyle(StudioInk.second).accessibilityHidden(true)
            Spacer(minLength: 0)
            content()
        }.frame(minHeight: 30)
    }
    private func pair(_ left: (String, Binding<Bool>)?, _ right: (String, Binding<Bool>)) -> some View {
        HStack(spacing: 28) {
            if let left { flag(left.0, left.1) }
            flag(right.0, right.1)
        }.frame(minHeight: 30)
    }
    private func flag<Extra: View>(_ label: String, _ on: Binding<Bool>, @ViewBuilder _ extra: () -> Extra = { EmptyView() }) -> some View {
        HStack(spacing: 6) {
            Text(label).foregroundStyle(StudioInk.second).fixedSize().accessibilityHidden(true)
            Spacer(minLength: 0)
            extra()
            Toggle(label, isOn: on).toggleStyle(.switch).labelsHidden()
        }.frame(maxWidth: .infinity)
    }
    private func level(_ label: String, _ value: Double, _ usual: Double, _ read: (Double) -> String, _ set: @escaping (Double) -> Void) -> some View {
        LevelRow(label: label, value: Binding(get: { value }, set: set), usual: usual, text: read(value), lead: 92)
    }
    private func cue(_ deck: Int) -> some View {
        let on = phones.cued.contains(deck)
        return Button { SoundControls.toggleHeadphone(deck) } label: {
            Text("\(deck)").font(.system(size: 12.5, weight: .semibold).monospacedDigit())
                .foregroundStyle(on ? Color.black : StudioInk.second).frame(width: 28, height: 28)
                .background(Circle().fill(on ? StudioInk.ink : .clear)).overlay(Circle().strokeBorder(on ? .clear : StudioInk.edge))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Headphone cue, deck \(deck)").accessibilityValue(on ? "On" : "Off")
    }
}

final class MasterRampView: MasterGaugeView {
    private struct Look: Equatable {
        struct Side: Equatable { var body = 0, peak = -1, hot = false }
        var left = Side(), right = Side(), taken = 0, stop = 0, lit = false
    }
    private let inset: CGFloat
    private let large: Bool
    private var level = 1.0
    private var lit = false
    private var look = Look()

    init(inset: CGFloat, large: Bool) {
        (self.inset, self.large) = (inset, large)
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }
    required init?(coder: NSCoder) { nil }

    private var pitch: CGFloat { large ? 6 : 3 }
    private var count: Int { max(1, Int(((bounds.width - 2 * inset + pitch / 2) / pitch).rounded(.down))) }

    func dress(_ level: Double, _ lit: Bool) {
        (self.level, self.lit) = (level, lit)
        show(reading)
    }
    override func layout() {
        super.layout()
        show(reading)
        needsDisplay = true
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }
    override func show(_ next: MasterReading) {
        super.show(next)
        let ticks = CGFloat(count), stop = CGFloat(level) * ticks
        func side(_ lane: MeterReading.Lane) -> Look.Side {
            let peak = min(stop, MeterScale.fraction(amplitude: lane.peak) * ticks)
            return .init(body: Int((min(stop, MeterScale.fraction(amplitude: lane.rms) * ticks) * 8).rounded()), peak: peak < 0.5 ? -1 : Int(peak.rounded(.up)) - 1, hot: lane.clipped)
        }
        let taken = next.taken < 0.1 ? 0 : Int((min(24, next.taken) * 10).rounded())
        let now = Look(left: side(next.levels.left), right: side(next.levels.right), taken: taken, stop: Int((stop * 8).rounded()), lit: lit)
        guard now != look else { return }
        look = now
        needsDisplay = true
    }

    override func draw(_ dirty: NSRect) {
        guard let c = NSGraphicsContext.current?.cgContext, bounds.width > 2 * inset else { return }
        let scale = window?.backingScaleFactor ?? 2, middle = bounds.midY, wide = bounds.width - 2 * inset
        func snap(_ value: CGFloat) -> CGFloat { (value * scale).rounded() / scale }
        func block(_ rect: CGRect, _ shade: CGFloat, _ round: CGFloat) {
            c.setFillColor(gray: shade, alpha: 1)
            c.addPath(CGPath(roundedRect: rect, cornerWidth: round, cornerHeight: round, transform: nil))
            c.fillPath()
        }
        let thick = large ? 3 : snap(scale < 2 ? 1 : 1.5), gap: CGFloat = large ? 7 : 4, low: CGFloat = large ? 3 : 1.5, rise: CGFloat = large ? 12 : 7
        let n = count, ticks = CGFloat(n), stop = CGFloat(look.stop) / 8, taken = CGFloat(look.taken) / 10
        let span = taken == 0 ? 0 : max(ticks * 0.03, (1 - MeterScale.fraction(-taken)) * ticks), rest: CGFloat = look.lit ? 0.28 : 0.22
        let grip = large ? CGSize(width: 11, height: 42) : CGSize(width: 7, height: 24), more: CGFloat = look.lit ? 1 : 0
        let hold = CGRect(x: snap(inset + wide * CGFloat(level) - grip.width / 2), y: middle - grip.height / 2, width: grip.width, height: grip.height).insetBy(dx: -more / 2, dy: -more)
        func covered(_ x: CGFloat, _ wide: CGFloat) -> Bool { x + wide > hold.minX - 1.5 && x < hold.maxX + 1.5 }
        for i in 0..<n {
            let at = CGFloat(i), part = (at + 1) / ticks, x = snap(inset + at * wide / ticks + (wide / ticks - thick) / 2), tall = low + pow(part, 1.6) * rise
            if covered(x, thick) { continue }
            for (side, up) in [(look.left, true), (look.right, false)] {
                let body = min(1, max(0, CGFloat(side.body) / 8 - at)), loud: CGFloat = side.hot ? 1 : 0.58 + 0.3 * part
                let shade: CGFloat = at + 0.5 >= stop ? 0.14 : side.peak == i || span > 0 && at >= stop - span ? 1 : rest + (loud - rest) * body
                block(CGRect(x: x, y: up ? middle + gap : middle - gap - tall, width: thick, height: tall), shade, thick / 2)
            }
        }
        let line: CGFloat = large ? 1.5 : 1, short: CGFloat = large ? 3 : 2, long: CGFloat = large ? 9 : 5
        for i in 0...24 {
            let part = CGFloat(i) / 24, mark = [0, 4, 8, 12, 18, 21, 24].contains(i), high = mark ? long : short, below = part <= CGFloat(level) + 0.001, x = snap(inset + wide * part - line / 2)
            if covered(x, line) { continue }
            c.setFillColor(gray: mark ? (below ? 0.72 : 0.3) : below ? 0.36 : 0.18, alpha: 1)
            c.fill(CGRect(x: x, y: middle - high / 2, width: line, height: high))
        }
        block(hold, look.lit ? 1 : 0.94, large ? 4.5 : 3)
    }
}

private struct MasterTaken: NSViewRepresentable {
    func makeNSView(context: Context) -> MasterTakenView { MasterTakenView(frame: .zero) }
    func updateNSView(_ view: MasterTakenView, context: Context) {}
}

final class MasterTakenView: MasterGaugeView {
    private let text = NSTextField(labelWithString: "")
    private var most: Float = 0, since = 0.0

    override init(frame: NSRect) {
        super.init(frame: frame)
        setAccessibilityElement(false)
        text.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        text.textColor = NSColor(white: 0.96, alpha: 1)
        text.alignment = .right
        text.setAccessibilityElement(false)
        addSubview(text)
    }
    required init?(coder: NSCoder) { nil }
    override func layout() {
        super.layout()
        let high = text.intrinsicContentSize.height
        text.frame = NSRect(x: 0, y: ((bounds.height - high) / 2).rounded(), width: bounds.width, height: high)
    }
    override func show(_ next: MasterReading) {
        super.show(next)
        let now = CACurrentMediaTime(), taken = next.taken < 0.1 ? 0 : next.taken
        guard taken >= most || now - since > 0.6 else { return }
        (most, since) = (taken, now)
        let line = taken == 0 ? "" : String(format: "−%.1f", taken)
        if text.stringValue != line { text.stringValue = line }
    }
}

import SwiftUI

struct StemRow: View {
    static func height(_ compact: Bool) -> CGFloat { compact ? 20 : 26 }
    @ObservedObject var stems: StemDeck
    let number: Int
    let compact: Bool
    let activate: () -> Void

    var body: some View {
        HStack(spacing:compact ? 5 : 8) {
            ForEach(StemPart.allCases) { part in
                StemPad(stems:stems, part:part, number:number, on:stems.heard(part), solo:stems.solo.contains(part),
                        level:stems.level(part), effect:stems.effects.contains(part), kick:part == .drums ? stems.kick : nil, live:stems.usable, compact:compact, activate:activate).equatable()
            }
            StemMenu(stems:stems, number:number, compact:compact)
        }
        .frame(height:Self.height(compact))
        .overlay(alignment:.bottom) { StemProgress(stage:stems.stage).offset(y:compact ? 3 : 5) }
        .accessibilityElement(children:.contain)
        .accessibilityLabel("Deck \(number) stems")
    }
}

private struct StemMenu: View {
    @ObservedObject var stems: StemDeck
    let number: Int
    let compact: Bool
    @State private var hovering = false
    @AppStorage(StemGlue.key) private var glue = StemGlue.standard

    private func each(_ title: String, _ on: @escaping (StemPart) -> Bool, _ run: @escaping (StemPart) -> Void) -> some View {
        Menu(title) {
            ForEach(StemPart.allCases) { part in Toggle(part.name, isOn:Binding(get:{ on(part) }, set:{ _ in run(part) })).accessibilityLabel(Text(part.spoken)) }
        }
    }

    var body: some View {
        Menu {
            Toggle("Instrumental", isOn:Binding(get:{ stems.instrumental }, set:{ _ in stems.toggleInstrumental() }))
            Toggle("Acapella", isOn:Binding(get:{ stems.acapella }, set:{ _ in stems.toggleAcapella() }))
            Divider()
            each("Solo", stems.solo.contains) { stems.toggleSolo($0) }
            each("Effect on", stems.effects.contains) { stems.toggleEffect($0) }
            Menu("Move to deck \(Stems.partner(number))") {
                ForEach(StemPart.allCases) { part in Button(part.name) { Stems.shared.split?(number, part) }.accessibilityLabel(Text(part.spoken)) }
            }
            Divider()
            Toggle(StemGlue.title, isOn:$glue)
            Divider()
            Button("Reset stems") { stems.reset() }
        } label: {
            Image(systemName:"ellipsis").font(.system(size:compact ? 10 : 12, weight:.semibold))
                .foregroundStyle(hovering && stems.usable ? StudioInk.ink : StudioInk.quiet)
                .frame(width:compact ? 18 : 24, height:StemRow.height(compact)).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize()
        .onHover { hovering = $0 }
        .disabled(!stems.usable).opacity(stems.usable ? 1 : 0.55)
        .help("Stem actions").accessibilityLabel("Deck \(number) stem actions")
    }
}

private struct StemProgress: View {
    let stage: StemDeck.Stage
    private var part: Double? { if case .making(let part) = stage { part } else { nil } }

    var body: some View {
        GeometryReader { area in
            Capsule(style:.circular).fill(StudioInk.quiet)
                .frame(width:max(2, area.size.width * (part ?? 1)), height:1.5)
                .animation(.easeOut(duration:0.3), value:part)
        }
        .frame(height:1.5)
        .opacity(part == nil ? 0 : 1)
        .animation(.easeOut(duration:0.3).delay(part == nil ? 0 : 0.4), value:part == nil)
        .allowsHitTesting(false)
        .accessibilityElement().accessibilityLabel("Preparing stems").accessibilityValue(part.map { "\(Int($0 * 100)) percent" } ?? "")
        .accessibilityHidden(part == nil)
    }
}

private struct StemPad: View, Equatable {
    let stems: StemDeck
    let part: StemPart
    let number: Int
    let on, solo: Bool
    let level: Double
    let effect: Bool
    let kick: Int?
    let live, compact: Bool
    let activate: () -> Void
    @State private var hovering = false
    @State private var drag: (level: Double, x: CGFloat)?
    @GestureState private var held = false
    @State private var turn: (level: Double, left: Double, at: Double)?
    @State private var telling = 0
    @State private var told = 0
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.stems === b.stems && a.part == b.part && a.on == b.on && a.solo == b.solo && a.level == b.level && a.effect == b.effect && a.kick == b.kick && a.live == b.live && a.compact == b.compact
    }

    private var stamp: String { decibels(MixKernel.faderDB(level)) }
    private var says: Bool { live && (held && drag != nil || telling != told) }
    private var ink: Color {
        guard live else { return StudioInk.quiet.opacity(0.55) }
        return solo ? .black : on ? StudioInk.ink : StudioInk.quiet
    }

    var body: some View {
        let showing = says, turning = held && drag != nil, near = hovering
        GeometryReader { area in
            face(area.size.width, showing:showing, turning:turning, near:near)
                .frame(width:area.size.width, height:area.size.height)
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
                .gesture(slide(area.size.width).updating($held) { _, now, _ in now = true })
                .overlay(StemWheel(live:live, turn:roll))
        }
        .contextMenu { menu }
        .animation(.easeOut(duration:0.12), value:on)
        .animation(.easeOut(duration:0.12), value:solo)
        .animation(.easeOut(duration:0.2), value:live)
        .onChange(of:[on ? 1 : 0, level]) { old, new in if old[0] == new[0] { tell() } }
        .onChange(of:held) { if !held { drag = nil } }
        .task(id:telling) {
            guard telling != told, (try? await Task.sleep(for:.milliseconds(900))) != nil else { return }
            told = telling
        }
        .help(!live ? "" : kick.map { "Sidechain: this deck dips with the kick of deck \($0)" } ?? "Click for on or off · Scroll for the volume, Shift for fine steps · ⌥-click for solo")
        .modifier(StemSpeech(stems:stems, part:part, number:number, on:on, solo:solo, live:live, level:level, stamp:stamp))
    }

    private var waits: Bool { live && !solo && (!on || level < 1) || live && solo && level < 1 }
    private func face(_ width: CGFloat, showing says: Bool, turning: Bool, near: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius:compact ? 5 : 6, style:.continuous)
        let tight = compact && width < (waits ? 92 : 58)
        return ZStack {
            shape.fill(back(near || turning))
            if !live || !on { shape.strokeBorder(Color(white:near && live ? 0.3 : 0.18)) }
            HStack(spacing:compact ? 4 : 5) {
                if says {
                    Text(tight ? stamp : stamp + " dB").monospacedDigit().fixedSize()
                } else {
                    Text(tight ? part.short : part.name).fixedSize()
                }
                if effect, !says { tag("FX") }
                if kick != nil, !says { tag("SC") }
                Spacer(minLength:0)
                if waits, width > 44 {
                    StemWave(stems:stems, part:part, level:level, heard:on, solo:solo)
                        .frame(maxWidth:compact ? 40 : 84).frame(height:compact ? 14 : 20).transition(.opacity)
                }
            }
            .padding(.leading, compact ? 6 : 10).padding(.trailing, compact ? 4 : 8)
            .font(.system(size:compact ? 11 : 12.5, weight:on && live ? .semibold : .medium))
            .foregroundStyle(ink).lineLimit(1)
        }
    }
    private func tag(_ name: String) -> some View {
        Text(name).font(.system(size:compact ? 8 : 9, weight:.bold)).foregroundStyle(solo ? .black : StudioInk.second).fixedSize()
    }
    private func back(_ near: Bool) -> Color {
        guard live, on else { return .clear }
        return solo ? StudioInk.ink : Color(white:near ? 0.133 : 0.086)
    }
    @ViewBuilder private var menu: some View {
        Toggle("Solo", isOn:Binding(get:{ solo }, set:{ _ in stems.toggleSolo(part) }))
        Toggle("Effect on \(part.inSentence)", isOn:Binding(get:{ effect }, set:{ _ in stems.toggleEffect(part) }))
            .accessibilityLabel("Effect on \(part.spoken.lowercased())")
        Button("Move \(part.inSentence) to deck \(Stems.partner(number))") { Stems.shared.split?(number, part) }.disabled(!live)
            .accessibilityLabel("Move \(part.spoken.lowercased()) to deck \(Stems.partner(number))")
        Divider()
        Button("Map the volume to a controller…") { Stems.shared.map?(number, "stem.level.\(part.word)") }
        Button("Map the button to a controller…") { Stems.shared.map?(number, "stem.\(part.word)") }
        Divider()
        Button("Reset \(part.inSentence)") { stems.reset(part) }
            .accessibilityLabel("Reset \(part.spoken.lowercased())")
        Button("Reset stems") { stems.reset() }
    }
    private func tell() {
        if live { telling += 1 }
    }
    @discardableResult private func put(_ raw: Double) -> Double {
        let next = raw > 0.985 ? 1 : max(0, (raw * 100).rounded() / 100)
        if next != level { stems.set(part, level:next) }
        tell()
        return next
    }
    private func roll(_ step: Double) {
        guard live else { return }
        let now = CACurrentMediaTime(), level = stems.level(part), from = turn.flatMap { now - $0.at < 0.5 && $0.left == level ? $0.level : nil } ?? level
        let raw = min(1, max(0, from + step))
        turn = (raw, put(raw), now)
    }
    private func slide(_ width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance:0).onChanged { event in
            guard live, drag != nil || abs(event.translation.width) > 3 else { return }
            let last = drag ?? (level, event.startLocation.x)
            let fine = NSEvent.modifierFlags.contains(.shift) ? 0.2 : 1.0
            let raw = last.level + Double((event.location.x - last.x) / max(1, width)) * fine
            drag = (raw, event.location.x)
            put(raw)
        }.onEnded { _ in
            defer { drag = nil }
            guard live, drag == nil else { return }
            activate()
            let flags = NSEvent.modifierFlags
            if flags.contains(.option) { stems.toggleSolo(part, adding:flags.contains(.shift)) } else { stems.toggle(part) }
        }
    }
}

struct StemWheel: NSViewRepresentable {
    let live: Bool
    let turn: (Double) -> Void
    func makeNSView(context: Context) -> StemWheelView { StemWheelView() }
    func updateNSView(_ view: StemWheelView, context: Context) { view.turn = live ? turn : nil }
}

final class StemWheelView: NSView {
    static var kind: () -> NSEvent.EventType? = { NSApp.currentEvent?.type }
    var turn: ((Double) -> Void)?
    override func hitTest(_ point: NSPoint) -> NSView? { turn != nil && Self.kind() == .scrollWheel ? super.hitTest(point) : nil }
    override func scrollWheel(with event: NSEvent) {
        guard event.momentumPhase.isEmpty, let turn else { return }
        let step = Self.step(event.scrollingDeltaX, event.scrollingDeltaY, exact:event.hasPreciseScrollingDeltas,
                             flipped:event.isDirectionInvertedFromDevice, fine:event.modifierFlags.contains(.shift))
        if step != 0 { turn(step) }
    }
    static func step(_ dx: Double, _ dy: Double, exact: Bool, flipped: Bool, fine: Bool) -> Double {
        let side = abs(dx) > abs(dy) && (exact || !fine), way = side || dy == 0 ? dx : dy
        let up = side == flipped ? way : -way
        guard up != 0 else { return 0 }
        return (exact ? up / 220 : (up > 0 ? 0.03 : -0.03) * min(3, max(1, abs(up)))) * (fine ? 0.25 : 1)
    }
}

private struct StemSpeech: ViewModifier {
    let stems: StemDeck
    let part: StemPart
    let number: Int
    let on, solo, live: Bool
    let level: Double
    let stamp: String
    private var value: String { !live ? "Preparing" : solo ? "Solo" : on ? "On, \(stamp) dB" : "Off" }

    func body(content: Content) -> some View {
        content
            .accessibilityElement(children:.ignore)
            .accessibilityLabel("Deck \(number) \(part.spoken.lowercased())")
            .accessibilityValue(value)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { if live { stems.toggle(part) } }
            .accessibilityAction(named:"Solo") { if live { stems.toggleSolo(part) } }
            .accessibilityAction(named:"Reset") { stems.reset(part) }
            .accessibilityAdjustableAction { stems.set(part, level:level + ($0 == .increment ? 0.05 : -0.05)) }
    }
}

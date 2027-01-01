import SwiftUI
import StudioKit

struct MidiPick: Equatable {
    @MainActor static var wanted: MidiPick?
    var name = "play", deck = 1, shift = false

    func full(_ commands: [MidiCenter.Command]) -> String {
        guard let command = commands.first(where: { $0.name == name }), command.deck else { return name }
        return name + (deck == 0 ? ".active" : ".\(deck)")
    }
    func label(_ commands: [MidiCenter.Command]) -> String {
        guard let command = commands.first(where: { $0.name == name }) else { return "Shift" }
        return command.label + (command.deck ? deck == 0 ? ", active deck" : ", deck \(deck)" : "")
    }
    var layer: String? { shift && name != "layer.shift" ? "shift" : nil }
}

struct MidiPicture: View {
    let commands: [MidiCenter.Command]
    let controls: [MidiCenter.Control]
    let moved: String?
    let learning: Bool
    @Binding var pick: MidiPick
    static let height: CGFloat = 270

    enum Look { case pill, round, wheel, plate, pad, knob, tempo, fader, cross }

    private func part(_ name: String, _ text: String, _ look: Look, _ width: CGFloat = 0, _ height: CGFloat = 0) -> some View {
        var own = pick
        own.name = name
        let full = own.full(commands), control = controls.first { $0.command == full && $0.layer == own.layer }
        return MidiPart(text: text, label: own.label(commands), used: control?.text, look: look, width: width, height: height,
                        chosen: pick.name == name, moved: moved == full, learning: learning && pick.name == name, shifted: pick.shift) { pick.name = name }.equatable()
    }
    private func pills(_ width: CGFloat, _ list: (String, String)...) -> some View {
        let each = (width - 6 * CGFloat(list.count - 1)) / CGFloat(list.count)
        return HStack(spacing: 6) { ForEach(list, id: \.0) { part($0.0, $0.1, .pill, each, 30) } }
    }
    private var loops: Bool { commands.contains { $0.name == "loop.in" } }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            VStack(spacing: 0) {
                HStack(spacing: 6) {
                    part("load", "Load", .pill, 46, 30)
                    part("sync", "Sync", .pill, 46, 30)
                    part("master", "Master", .pill, 58, 30)
                }
                Spacer(minLength: 0)
                ZStack {
                    part("jog", "Jog", .wheel, 156, 156)
                    part("jog.touch", "Touch", .plate, 78, 78)
                }
                Spacer(minLength: 0)
                HStack(spacing: 20) { part("cue", "Cue", .round, 54, 54); part("play", "Play", .round, 54, 54) }
            }.frame(width: 162)
            Spacer(minLength: 8)
            VStack(spacing: 6) {
                HStack(spacing: 6) {
                    part("keylock", "Master tempo", .pill, 96, 30)
                    part("quantize", "Quantize", .pill, 72, 30)
                }
                Spacer(minLength: 0)
                ForEach(["ABCD", "EFGH"], id: \.self) { row in
                    HStack(spacing: 6) { ForEach(row.map(String.init), id: \.self) { part("hotcue." + $0.lowercased(), $0, .pad, 39, loops ? 42 : 50) } }
                }
                Spacer(minLength: 0)
                if loops { pills(174, ("loop.in", "Loop In"), ("loop.out", "Loop Out")) }
                HStack(spacing: 6) { part("loop.half", "½", .pill, 46, 30); part("loop", "Loop", .pill, 70, 30); part("loop.double", "2×", .pill, 46, 30) }
                pills(174, ("jump.back", "Jump −"), ("jump.forward", "Jump +"))
            }.frame(width: 174)
            Spacer(minLength: 8)
            part("tempo", "Tempo", .tempo, 42, Self.height)
            split
            VStack(spacing: 0) {
                part("trim", "Trim", .knob); part("high", "High", .knob); part("mid", "Mid", .knob); part("low", "Low", .knob); part("filter", "Filter", .knob)
            }
            part("fader", "Fader", .fader, 38, Self.height)
            split
            VStack(spacing: 8) {
                part("browse", "Browse", .wheel, 68, 68)
                part("tag", "Tag", .pill, 68, 30)
                part("layer.shift", "Shift", .pill, 68, 30)
                Spacer(minLength: 0)
                part("crossfader", "Crossfader", .cross, 70, 50)
            }.frame(width: 70)
        }.frame(height: Self.height).buttonStyle(.plain)
    }
    @ViewBuilder private var split: some View {
        Spacer(minLength: 8)
        Rule(vertical: true).padding(.vertical, -16)
        Spacer(minLength: 8)
    }
}

private struct MidiPart: View, Equatable {
    let text, label: String
    let used: String?
    let look: MidiPicture.Look
    let width, height: CGFloat
    let chosen, moved, learning, shifted: Bool
    let action: () -> Void
    @State private var hover = false
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.text == b.text && a.label == b.label && a.used == b.used && a.chosen == b.chosen && a.moved == b.moved && a.learning == b.learning && a.shifted == b.shifted
    }

    private var shape: RoundedRectangle {
        look == .pad ? RoundedRectangle(cornerRadius: 8, style: .continuous) : RoundedRectangle(cornerRadius: height / 2, style: .circular)
    }
    private var set: Bool { used != nil }
    private var ink: Color { chosen || set ? StudioInk.ink : StudioInk.quiet }
    private var edge: Color { chosen ? StudioInk.ink : Color(white: set ? 0.36 : 0.16) }
    private var scale: Color { Color(white: set ? 0.27 : 0.16) }
    private var line: CGFloat { chosen ? 1.5 : 1 }
    private var rest: Color { hover ? Color(white: 22 / 255) : .black }
    private var fill: Color { moved ? StudioInk.ink : rest }
    private var mark: Color { moved ? .black : ink }
    @Environment(\.textCase) private var form
    private var words: some View { Text(text).font(.system(size: form == .uppercase ? 10.5 : 12, weight: chosen ? .semibold : .medium)).lineLimit(1).fixedSize() }

    private func drawn(_ shape: RoundedRectangle, _ fill: Color) -> some View { shape.fill(fill).overlay(shape.strokeBorder(edge, lineWidth: line)) }
    private func cap(_ width: CGFloat, _ height: CGFloat) -> some View {
        drawn(RoundedRectangle(cornerRadius: 4, style: .continuous), fill).frame(width: width, height: height)
            .overlay(Capsule().fill(mark).frame(width: width > height ? width - 12 : 2, height: width > height ? 2 : height - 12))
    }
    private var track: some View { drawn(RoundedRectangle(cornerRadius: 7, style: .circular), rest) }
    private var ticks: some View {
        let big = width > 100, inset: CGFloat = big ? 8 : 6, step = 2 * .pi * (width / 2 - inset) / (big ? 80 : 40)
        return Circle().inset(by: inset).stroke(moved ? StudioInk.ink : scale, style: StrokeStyle(lineWidth: big ? 5 : 3, dash: [1, step - 1]))
    }

    var body: some View {
        Button(action: action) {
            switch look {
            case .knob:
                HStack(spacing: 9) {
                    ZStack {
                        Circle().inset(by: 0.5).trim(from: 0, to: 0.75).stroke(scale).rotationEffect(.degrees(135))
                        drawn(RoundedRectangle(cornerRadius: 12, style: .circular), fill).padding(4)
                        Capsule().fill(mark).frame(width: 2, height: 7).offset(y: -6)
                    }.frame(width: 32, height: 32)
                    words.foregroundStyle(ink)
                }.frame(width: 73, height: MidiPicture.height / 5, alignment: .leading).contentShape(Rectangle())
            case .tempo, .fader:
                VStack(spacing: 8) {
                    ZStack(alignment: look == .tempo ? .center : .top) {
                        track.frame(width: 14)
                        cap(32, 13).padding(.top, look == .tempo ? 0 : 34)
                    }.frame(maxHeight: .infinity)
                    words.foregroundStyle(ink)
                }.frame(width: width, height: height).contentShape(Rectangle())
            case .cross:
                VStack(spacing: 7) {
                    ZStack {
                        track.frame(height: 14)
                        cap(13, 28)
                    }
                    words.foregroundStyle(ink)
                }.frame(width: width, height: height).contentShape(Rectangle())
            case .wheel:
                ZStack {
                    drawn(shape, rest)
                    ticks
                    words.foregroundStyle(ink).offset(y: width > 100 ? width / 2 - 25 : 0)
                }.frame(width: width, height: height).contentShape(shape)
            default:
                words.foregroundStyle(mark).frame(width: width, height: height).background(drawn(shape, fill)).contentShape(shape)
            }
        }
        .modifier(MidiBreath(on: learning && chosen))
        .animation(.easeOut(duration: 0.12), value: chosen).animation(.easeOut(duration: moved ? 0.03 : 0.3), value: moved)
        .onHover { hover = $0 }.accessibilityLabel(label).accessibilityValue(used ?? "Not set").accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

private struct MidiBreath: ViewModifier {
    let on: Bool
    func body(content: Content) -> some View {
        if on { content.phaseAnimator([1, 0.4]) { view, value in view.opacity(value) } animation: { _ in .easeInOut(duration: 0.6) } } else { content }
    }
}

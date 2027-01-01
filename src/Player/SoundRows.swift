import AppKit
import SwiftUI

struct SoundRows: View {
    static let row: CGFloat = 28
    let decks: [Int]
    let rows: [Bool]

    @MainActor static var height: CGFloat { CGFloat(SoundLayout.now.filter { $0 }.count) * row }
    var body: some View {
        VStack(spacing:0) {
            if rows[0] { EffectRow(decks:decks).frame(height:Self.row) }
            if rows[1] { PhonesRow(phones:.shared).frame(height:Self.row) }
            if rows[2] { SideRow(booth:.shared,mic:.shared).frame(height:Self.row) }
        }
        .padding(.horizontal,8)
        .background(.black)
    }
}

struct SoundPanel: View {
    let deck: Int
    @ObservedObject private var layout = SoundLayout.shared

    var body: some View {
        let rows = SoundLayout.now
        StudioInk.rule.frame(height:1)
        if rows[0] { EffectRow(decks:[deck]).frame(height:SoundRows.row) }
        if rows[1] { PhonesRow(phones:.shared).frame(height:SoundRows.row) }
        if rows[2] { SideRow(booth:.shared,mic:.shared).frame(height:SoundRows.row) }
        HStack(spacing:4) {
            RecordButton()
            Text("Record")
            Spacer(minLength:0)
            if rows[1] {
                Text("Headphones")
                CueSwitch(phones:.shared,deck:deck).buttonStyle(.plain)
            }
        }
        .frame(height:SoundRows.row).foregroundStyle(StudioInk.second)
    }
}

struct EffectRow: View {
    let decks: [Int]
    @AppStorage("studio.effectTarget") private var target = 1
    private var order: [Int] { (decks.count == 4 ? [3,1,2,4] : decks) + [0] }
    private var chosen: Int { order.contains(target) ? target : order[0] }

    var body: some View {
        let tight = decks.count == 4
        HStack(spacing:0) {
            ForEach(order,id:\.self) { number in
                EffectChip(unit:Effects.shared.units[number],four:decks.contains { $0 > 2 },chosen:number == chosen) { target = number }
                    .frame(width:number == 0 ? tight ? 31 : 38 : tight ? 19 : 24)
            }
            Spacer(minLength:0)
            StudioInk.edge.frame(width:1,height:14)
            EffectControls(unit:Effects.shared.units[chosen],tight:tight)
        }
        .frame(maxHeight:.infinity)
        .buttonStyle(.plain)
        .accessibilityElement(children:.contain)
        .accessibilityLabel("Effects")
    }
}

private struct EffectChip: View {
    @ObservedObject var unit: EffectUnit
    let four, chosen: Bool
    let choose: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius:6,style:.continuous)
        Button(action:choose) {
            HStack(spacing:1.5) {
                Text(unit.master ? "1" : "\(unit.number)")
                if unit.master {
                    Text(four ? "–" : "+").font(.system(size:10,weight:.medium)).opacity(0.75)
                    Text(four ? "4" : "2")
                }
            }.font(.system(size:11.5,weight:.semibold).monospacedDigit())
                .foregroundStyle(unit.on ? Color.black : chosen || hovering ? StudioInk.ink : StudioInk.quiet)
                .frame(width:unit.master ? 32 : 20,height:20)
                .background(shape.fill(unit.on ? StudioInk.ink : .clear))
                .overlay(shape.strokeBorder(chosen ? StudioInk.second : .clear).padding(unit.on ? -2 : 0))
                .frame(maxWidth:.infinity,maxHeight:.infinity).contentShape(Rectangle())
        }
        .onHover { hovering = $0 }
        .contextMenu { EffectMenu(unit:unit) }
        .help(unit.master ? "Effect on the whole mix" : "Effect on deck \(unit.number)")
        .accessibilityLabel("Effect, " + unit.name.lowercased())
        .accessibilityValue(unit.on ? "\(unit.kind.name), on" : "Off")
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

private struct EffectMenu: View {
    @ObservedObject var unit: EffectUnit
    var body: some View {
        Button(unit.on ? "Turn off \(unit.kind.name)" : "Turn on \(unit.kind.name)",action:unit.toggle)
        Divider()
        EffectKinds(unit:unit)
        Divider()
        EffectLengths(unit:unit)
    }
}

private struct EffectKinds: View {
    @ObservedObject var unit: EffectUnit
    var body: some View {
        ForEach(EffectKind.allCases,id:\.self) { kind in
            Toggle(kind.name,isOn:Binding(get:{ unit.kind == kind },set:{ _ in unit.choose(kind) }))
        }
    }
}

private struct EffectLengths: View {
    @ObservedObject var unit: EffectUnit
    var body: some View {
        ForEach(EffectUnit.lengths,id:\.self) { beats in
            Toggle(EffectUnit.spoken(beats),isOn:Binding(get:{ unit.beats == beats },set:{ _ in unit.set(beats:beats) }))
        }
    }
}

private struct EffectControls: View {
    @ObservedObject var unit: EffectUnit
    let tight: Bool

    var body: some View {
        HStack(spacing:0) {
            SoundMenu(title:unit.kind.name,label:"Effect type, " + unit.name.lowercased()) { EffectKinds(unit:unit) }
                .frame(width:tight ? 60 : 68).help("Effect type")
            SoundMenu(title:EffectUnit.stamp(unit.beats),label:"Effect length, " + unit.name.lowercased(),
                      spoken:EffectUnit.spoken(unit.beats)) { EffectLengths(unit:unit) }
                .frame(width:tight ? 28 : 34).help("Effect length in beats")
            SoundKnob(value:Binding(get:{ unit.amount },set:{ unit.set(amount:$0) }),usual:0,
                      label:"Effect amount, " + unit.name.lowercased())
                .frame(width:tight ? 23 : 26)
            Button(action:unit.toggle) {
                PowerMark(on:unit.on,filled:true).frame(width:tight ? 22 : 24,height:28).contentShape(Rectangle())
            }
            .help((unit.on ? "Turn off " : "Turn on ") + unit.kind.name)
            .accessibilityLabel("Effect switch, " + unit.name.lowercased())
            .accessibilityValue(unit.on ? "On" : "Off")
        }
    }
}

struct PowerMark: View {
    let on: Bool
    var filled = false
    @State private var hovering = false

    var body: some View {
        Image(systemName:"power").font(.system(size:11,weight:.bold))
            .foregroundStyle(on ? filled ? Color.black : StudioInk.ink : Color(white:hovering ? 0.62 : 0.33))
            .frame(width:20,height:20).background(Circle().fill(on && filled ? StudioInk.ink : .clear))
            .frame(maxWidth:.infinity,maxHeight:.infinity).contentShape(Rectangle())
            .onHover { hovering = $0 }
    }
}

private struct SoundMenu<Items: View>: View {
    let title, label: String
    var spoken: String?
    @ViewBuilder let items: Items
    @State private var hovering = false

    var body: some View {
        Menu { items } label: {
            Text(title).font(.system(size:12,weight:.medium).monospacedDigit()).lineLimit(1).fixedSize()
                .foregroundStyle(hovering ? StudioInk.ink : StudioInk.second)
                .padding(.horizontal,6).frame(height:22)
                .background(RoundedRectangle(cornerRadius:6,style:.continuous).fill(hovering ? StudioInk.hover : .clear))
                .contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize()
        .onHover { hovering = $0 }
        .accessibilityLabel(label).accessibilityValue(spoken ?? title)
    }
}

struct SoundKnob: View {
    @Binding var value: Double
    let usual: Double
    let label: String
    var hint = ""
    var read: (Double) -> String = { "\(Int(($0 * 100).rounded()))%" }
    @State private var last: CGFloat?
    @State private var hovering = false
    private static let dial: CGFloat = 20

    private func set(_ next: Double) {
        let next = min(1,max(0,(next * 200).rounded() / 200))
        if next != value { value = next }
    }
    var body: some View {
        let live = hovering || last != nil
        ZStack {
            Circle().trim(from:0,to:0.75).stroke(Color(white:live ? 0.48 : 0.27),style:StrokeStyle(lineWidth:2,lineCap:.round))
                .rotationEffect(.degrees(135))
            if value > 0 {
                Circle().trim(from:0,to:0.75 * value).stroke(StudioInk.ink,style:StrokeStyle(lineWidth:2.5,lineCap:.round))
                    .rotationEffect(.degrees(135))
            }
            Circle().fill(Color(white:live ? 0.22 : 0.13)).padding(2.5)
            if last == nil {
                Capsule(style:.circular).fill(StudioInk.ink).frame(width:2,height:5).offset(y:-4.5)
                    .rotationEffect(.degrees(270 * value - 135))
            } else {
                Text(read(value)).font(.system(size:10.5,weight:.semibold).monospacedDigit())
                    .foregroundStyle(Color.black).padding(.horizontal,4).frame(height:16).fixedSize()
                    .background(Capsule(style:.circular).fill(.white))
            }
        }
        .frame(width:Self.dial,height:Self.dial)
        .frame(maxWidth:.infinity,maxHeight:.infinity)
        .contentShape(Rectangle())
        .zIndex(last == nil ? 0 : 1)
        .onHover { hovering = $0 }
        .onTapGesture(count:2) { set(usual) }
        .simultaneousGesture(DragGesture(minimumDistance:2,coordinateSpace:.local)
            .onChanged { event in
                let from = last ?? 0
                last = event.translation.height
                set(value + Double(from - event.translation.height) / (NSEvent.modifierFlags.contains(.shift) ? 700 : 140))
            }
            .onEnded { _ in last = nil })
        .help("\(label.components(separatedBy:",")[0]) · Double-click to reset" + hint)
        .accessibilityElement(children:.ignore)
        .accessibilityLabel(label)
        .accessibilityValue(read(value))
        .accessibilityAdjustableAction { set(value + ($0 == .increment ? 0.05 : -0.05)) }
        .accessibilityAction(named:"Reset") { set(usual) }
    }
}

struct CueSwitch: View {
    @ObservedObject var phones: Headphones
    let deck: Int
    var hint = ""
    @State private var hovering = false
    @State private var open = false

    var body: some View {
        let on = phones.active && phones.cued.contains(deck)
        Button {
            if phones.active { SoundControls.toggleHeadphone(deck) }
            else { SoundControls.showHeadphoneSetupHint() }
        } label: {
            Image(systemName:"headphones").font(.system(size:11.5,weight:.semibold))
                .foregroundStyle(on ? Color.black : hovering ? StudioInk.ink : StudioInk.quiet)
                .frame(width:22,height:22).background(Circle().fill(on ? StudioInk.ink : .clear))
                .frame(width:24,height:24).contentShape(Rectangle())
        }
        .onHover { hovering = $0 }
        .help((on ? "Take deck \(deck) out of the headphones" : "Hear deck \(deck) in the headphones") + hint)
        .accessibilityLabel("Headphone cue, deck \(deck)").accessibilityValue(on ? "On" : "Off")
        .listenPanel($open,deck:deck)
    }
}

struct RecordButton: View {
    @ObservedObject private var recorder = Recorder.shared
    @ObservedObject private var keyboard = KeyboardPlans.shared
    @State private var hovering = false

    var body: some View {
        Button(action:recorder.toggle) {
            Image(systemName:recorder.running ? "stop.circle.fill" : "record.circle").font(.system(size:15,weight:.medium))
                .foregroundStyle(recorder.running || hovering ? StudioInk.ink : StudioInk.second)
                .frame(width:24,height:24).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help((recorder.running ? "Stop recording" : "Record the mix") + keyboard.hint("record.toggle"))
        .accessibilityLabel("Record").accessibilityValue(recorder.running ? "Recording" : "Off")
    }
}

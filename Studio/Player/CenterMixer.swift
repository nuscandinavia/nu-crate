import SwiftUI

private struct MixerSize {
    let cell, row, filterRow, level, crossfader, gap: CGFloat
    let dial, filterDial, fader, meter: CGFloat
    let marks: [Double]
    static let two = MixerSize(cell:48,row:51,filterRow:61,level:153,crossfader:28,gap:4,dial:30,filterDial:36,fader:30,meter:12,
                               marks:[0,-3,-6,-9,-12,-24,-36,-48])
    static let low = MixerSize(cell:48,row:45,filterRow:60,level:124,crossfader:28,gap:4,dial:30,filterDial:36,fader:30,meter:12,
                               marks:[0,-3,-6,-9,-12,-24,-48])
    static let twoTight = MixerSize(cell:48,row:38,filterRow:52,level:104,crossfader:28,gap:4,dial:24,filterDial:29,fader:30,meter:12,
                                    marks:[0,-6,-12,-24,-48])
    static let fourTight = MixerSize(cell:50,row:24,filterRow:28,level:44,crossfader:24,gap:2,dial:21,filterDial:25,fader:26,meter:10,
                                     marks:[0,-12,-48])
    static let four = MixerSize(cell:50,row:24,filterRow:28,level:68,crossfader:24,gap:2,dial:21,filterDial:25,fader:26,meter:10,
                                marks:[0,-6,-12,-30,-48])
    static let fourLow = MixerSize(cell:50,row:22,filterRow:26,level:66,crossfader:24,gap:2,dial:20,filterDial:24,fader:26,meter:10,
                                   marks:[0,-6,-12,-48])
}

func decibels(_ value: Double) -> String {
    if value == 0 { return "0" }
    return value.isFinite ? String(format:"%+.1f",value).replacingOccurrences(of:"-",with:"−") : "−∞"
}

// Keep both layouts centered on the window. With four decks, the same
// strips wrap underneath the knobs and retain the left/right order 3 1 | 2 4.
struct CenterMixer: View {
    let decks: [Deck]
    @Binding var active: Int
    var fit = 0
    var aside = false
    @AppStorage(EQMode.key) private var eqMode = EQMode.standard
    private var four: Bool { decks.count == 4 }
    private var size: MixerSize { four ? [.four,.fourLow,.fourTight][fit] : [.two,.low,.twoTight][fit] }
    var body: some View {
        VStack(spacing:size.gap) {
            HStack(alignment:.bottom,spacing:0) {
                if four { channel(2) }
                channel(0)
                VStack(spacing:0) {
                    if four {
                        ForEach(["Trim"] + eqMode.knobs,id:\.self) { Text($0).fixedSize().frame(height:size.row) }
                        Text("Filter").frame(height:size.row).frame(height:size.filterRow,alignment:.bottom)
                    } else {
                        Text("dB").padding(.bottom,9)
                    }
                    scale.frame(height:size.level)
                }
                .frame(width:32)
                .font(.system(size:11,weight:.medium))
                .foregroundStyle(StudioInk.quiet)
                .accessibilityHidden(true)
                channel(1)
                if four { channel(3) }
            }
            .overlay(alignment:.top) { EQSwitch() }
            .overlay(alignment:.bottom) { MasterMeter().frame(width:36,height:size.level) }
            SharedFader(deck:decks[0],four:four).frame(height:size.crossfader)
        }
        .padding(.horizontal,8).padding(.top,8)
        .frame(maxWidth:.infinity,maxHeight:.infinity,alignment:.top)
        .background(.black)
        .contentShape(Rectangle())
        .contextMenu { MixerMenu() }
    }

    private var scale: some View {
        GeometryReader { area in
            let travel = area.size.height - MeterScale.foot - MeterScale.head
            ForEach(size.marks,id:\.self) { db in
                Text(db == 0 ? "0" : "−\(Int(-db))").font(.system(size:10.5).monospacedDigit())
                    .position(x:area.size.width/2,y:MeterScale.head + travel * (1 - MeterScale.fraction(CGFloat(db))))
            }
        }
    }

    private func channel(_ index:Int) -> some View {
        MixerChannel(deck:decks[index],active:$active,four:four,size:size,aside:aside)
            .frame(width:four ? size.cell : 2*size.cell + 4)
    }
}

private struct EQSwitch: View {
    @AppStorage(EQMode.key) private var mode = EQMode.standard
    @ObservedObject private var stems = Stems.shared
    @State private var hover = false
    private func turn() {
        let modes = [EQMode.iso, .eq, .stems].filter(EQMode.choices.contains)
        mode = modes[((modes.firstIndex(of:mode) ?? 0) + 1) % modes.count]
    }
    var body: some View {
        let wide:CGFloat = mode == .stems ? 44 : 32
        Button(action:turn) {
            Text(mode.rawValue).font(.system(size:10.5,weight:.semibold)).fixedSize()
                .foregroundStyle(hover ? StudioInk.ink : StudioInk.second)
                .frame(width:wide,height:22)
                .overlay(Capsule(style:.circular).strokeBorder(hover ? StudioInk.second : StudioInk.edge))
                .frame(width:wide,height:24).contentShape(Rectangle())
        }
        .buttonStyle(.plain).onHover { hover = $0 }
        .help(mode == .stems ? "The knobs control vocals, music and drums. Click for ISO"
              : mode == .iso ? "High, mid and low cut to silence. Click for EQ"
              : "High, mid and low cut to −24 dB. Click for " + (stems.on ? "stems" : "ISO"))
        .accessibilityLabel("EQ mode").accessibilityValue(mode.rawValue)
    }
}

private struct MixerChannel: View {
    @ObservedObject var deck: Deck
    @Binding var active: Int
    let four: Bool
    let size: MixerSize
    let aside: Bool
    @AppStorage(EQMode.key) private var eqMode = EQMode.standard
    @ObservedObject private var phones = Headphones.shared
    @AppStorage(Headphones.shownKey) private var cues = true
    private var mirrored: Bool { deck.number.isMultiple(of:2) }

    var body: some View {
        VStack(spacing:size.gap) {
            HStack(spacing:0) {
            if cues, mirrored { CueSwitch(phones:phones,deck:deck.number,hint:aside ? " · Right-click for headphones, booth and mic" : "") }
            Button { active = deck.number } label: {
                Text("\(deck.number)").font(.system(size:12.5,weight:.semibold).monospacedDigit())
                    .foregroundStyle(active == deck.number ? Color.black : StudioInk.second)
                    .frame(width:22,height:22)
                    .background(Circle().fill(active == deck.number ? StudioInk.ink : .clear))
                    .frame(width:24,height:24)
                    .contentShape(Rectangle())
            }
            .contextMenu { Button("Reset channel \(deck.number)",action:deck.resetMixer) }
            .help("Select deck \(deck.number) · Right-click to reset its channel")
            .accessibilityLabel("Select deck \(deck.number)")
            .accessibilityAddTraits(active == deck.number ? .isSelected : [])
            if cues, !mirrored { CueSwitch(phones:phones,deck:deck.number,hint:aside ? " · Right-click for headphones, booth and mic" : "") }
            }
            if four {
                VStack(spacing:0) { trim; tone; filter; level }
            } else {
                HStack(spacing:4) {
                    if mirrored { strip; bank } else { bank; strip }
                }
            }
        }
    }
    private var bank: some View {
        VStack(spacing:0) {
            trim.padding(.top,4)
            tone.frame(maxHeight:.infinity,alignment:.bottom)
        }.frame(width:size.cell,height:size.filterRow + size.level)
    }
    private var strip: some View { VStack(spacing:0) { filter; level }.frame(width:size.cell) }

    @ViewBuilder private var tone: some View {
        knob(eqMode.knobs[0],$deck.eq.high,StudioEQ.range,eqMode.stamp)
        knob(eqMode.knobs[1],$deck.eq.mid,StudioEQ.range,eqMode.stamp)
        knob(eqMode.knobs[2],$deck.eq.low,StudioEQ.range,eqMode.stamp)
    }
    private var trim: some View {
        let auto = deck.auto == 0 ? "" : String(format:"%@%.1f dB",deck.auto < 0 ? "−" : "+",abs(deck.auto))
        return knob("Trim",$deck.trim,Deck.trimRange).help(auto.isEmpty ? "" : "Auto gain " + auto)
    }
    private func knob(_ title:String,_ value:Binding<Double>,_ range:ClosedRange<Double>,
                      _ read:(Double) -> String = decibels) -> some View {
        let stamp = read(value.wrappedValue)
        return MixerKnob(value:value,range:range,step:0.5,dial:size.dial,captioned:!four,title:title,stamp:stamp,
                         label:"Deck \(deck.number) " + title.lowercased(),detail:stamp + " dB")
            .frame(width:size.cell,height:size.row)
    }
    private var filter: some View {
        let amount = Int((abs(deck.filter)*100).rounded())
        let side = deck.filter < 0 ? "LP" : "HP"
        let off = deck.filter == 0
        return MixerKnob(value:$deck.filter,range:-1...1,step:0.01,dial:size.filterDial,captioned:!four,
                         title:off ? "Filter" : side,stamp:off ? "Off" : "\(side) \(amount)",engaged:!off,filter:true,
                         label:"Deck \(deck.number) filter",
                         detail:off ? "Off" : (deck.filter < 0 ? "Low-pass" : "High-pass") + " \(amount)%",
                         hint:" · Right-click for resonance")
            .resonanceOnRightClick(deck)
            .frame(width:size.cell,height:size.filterRow - (four ? 4 : 8)).padding(four ? .top : .bottom,four ? 4 : 8)
    }
    private var level: some View {
        ZStack {
            RoundedRectangle(cornerRadius:8,style:.continuous).fill(Color(white:0.085)).frame(width:size.fader)
            ChannelMeter(deck:deck).frame(width:size.meter)
            fader.frame(width:size.fader + 4)
        }
        .frame(width:size.cell,height:size.level)
    }
    private var fader: some View {
        let stamp = decibels(Deck.faderDB(deck.volume))
        return MixerFader(value:$deck.volume,horizontal:false,reset:1,
                          label:"Deck \(deck.number) level",stamp:stamp,detail:stamp + " dB")
    }
}

private struct SharedFader: View {
    @ObservedObject var deck: Deck
    let four: Bool
    private var detail:String {
        let side = deck.crossfader
        guard deck.crossfaderEnabled else { return "Off" }
        return side == 0 ? "Center" : String(format:"%.0f%% ",abs(side)*100) + (side < 0 ? "left" : "right")
    }
    private func toggle() {
        let on = !deck.crossfaderEnabled
        UserDefaults.standard.set(on,forKey:"studio.crossfader")
        deck.setCrossfaderEnabled(on)
    }
    var body: some View {
        let on = deck.crossfaderEnabled
        HStack(spacing:0) {
            RecordButton()
            Text(four ? "3 1" : "1").frame(width:20)
            MixerFader(value:Binding(get:{ (deck.crossfader + 1)/2 },set:{ deck.setCrossfader($0*2-1) }),
                       horizontal:true,reset:0.5,label:"Crossfader",stamp:nil,detail:detail,hint:" · Right-click for the curve")
                .disabled(!on).curveOnRightClick(deck)
            Text(four ? "2 4" : "2").frame(width:20)
            Button(action:toggle) {
                PowerMark(on:on).frame(width:24,height:24).contentShape(Rectangle())
            }
            .help(on ? "Turn the crossfader off" : "Turn the crossfader on")
            .accessibilityLabel("Crossfader switch")
            .accessibilityValue(on ? "On" : "Off")
        }
        .font(.system(size:11,weight:.medium).monospacedDigit())
        .foregroundStyle(StudioInk.quiet.opacity(on ? 1 : 0.5))
    }
}

private struct MixerKnob: View {
    @Binding var value: Double
    let range: ClosedRange<Double>
    let step: Double
    let dial: CGFloat
    let captioned: Bool
    let title: String
    let stamp: String
    var engaged = false
    var filter = false
    let label: String
    let detail: String
    var hint = ""
    @State private var turn: (raw:Double,y:CGFloat)?
    @GestureState private var held = false
    @State private var hovering = false
    private static let notch = 0.06

    // Both halves of the sweep have equal angles. Unity points straight up.
    private var position: Double { value / (value < 0 ? -range.lowerBound : range.upperBound) }
    private func set(_ next:Double,_ step:Double) {
        let rounded = min(range.upperBound,max(range.lowerBound,(next/step).rounded()*step))
        if rounded != value { value = rounded }
    }
    private func drag(to y:CGFloat) {
        let fine = NSEvent.modifierFlags.contains(.shift)
        let last = turn ?? (position == 0 ? 0 : position + copysign(Self.notch,position), 0)
        let limit = 1 + Self.notch
        let raw = min(limit,max(-limit,last.raw + Double(last.y - y) / (fine ? 550 : 110)))
        turn = (raw,y)
        let place = abs(raw) <= Self.notch ? 0 : raw - copysign(Self.notch,raw)
        set(place * (place < 0 ? -range.lowerBound : range.upperBound), fine ? step/5 : step)
    }
    var body: some View {
        let live = hovering || turn != nil
        let angle = 135 * position
        let rest = !filter && value == 0 && !live
        let track = rest ? 0.2 : live ? 0.48 : 0.27
        let face = engaged ? (live ? 1 : 0.88) : rest ? 0.09 : live ? 0.22 : 0.13
        VStack(spacing:1) {
            ZStack {
                Circle().trim(from:0,to:0.75)
                    .stroke(Color(white:track),style:StrokeStyle(lineWidth:2,lineCap:.round))
                    .rotationEffect(.degrees(135))
                if value != 0 {
                    Circle().trim(from:0,to:abs(angle)/360)
                        .stroke(StudioInk.ink,style:StrokeStyle(lineWidth:2.5,lineCap:.round))
                        .rotationEffect(.degrees(-90+min(0,angle)))
                }
                Circle().fill(Color(white:face)).padding(dial*(engaged ? 0.14 : 0.11))
                if !captioned && turn != nil {
                    Text(stamp).font(.system(size:10.5,weight:.semibold).monospacedDigit())
                        .foregroundStyle(Color.black).padding(.horizontal,4).frame(height:16).fixedSize()
                        .background(Capsule(style:.circular).fill(.white))
                } else {
                    Capsule(style:.circular).fill(engaged ? .black : rest ? Color(white:0.62) : StudioInk.ink).frame(width:2,height:dial*0.24)
                        .offset(y:-dial*0.25).rotationEffect(.degrees(angle))
                }
            }
            .frame(width:dial,height:dial)
            if captioned {
                Text(live ? stamp : title)
                    .font(.system(size:11,weight:.medium).monospacedDigit())
                    .foregroundStyle(live || engaged ? StudioInk.ink : filter ? StudioInk.second : StudioInk.quiet)
                    .frame(height:14)
            }
        }
        .frame(maxWidth:.infinity,maxHeight:.infinity)
        .contentShape(Rectangle())
        .zIndex(turn == nil ? 0 : 1)
        .onHover { hovering = $0 }
        .onTapGesture(count:2) { set(0,step) }
        .simultaneousGesture(DragGesture(minimumDistance:2, coordinateSpace:.local)
            .updating($held) { _, now, _ in now = true }
            .onChanged { drag(to:$0.translation.height) }
            .onEnded { _ in turn = nil })
        .onChange(of:held) { if !held { turn = nil } }
        .help("Drag up or down · Shift for fine steps · Double-click to reset" + hint)
        .accessibilityElement(children:.ignore)
        .accessibilityLabel(label)
        .accessibilityValue(detail)
        .accessibilityAdjustableAction { direction in
            let nudge = max(step,range.upperBound/20)
            set(value + (direction == .increment ? nudge : -nudge),step)
        }
        .accessibilityAction(named:"Reset") { set(0,step) }
    }
}

struct MixerFader: View {
    @Binding var value:Double
    let horizontal:Bool
    let reset:Double
    let label:String
    let stamp:String?
    let detail:String
    var hint = ""
    var catches = true
    @Environment(\.isEnabled) private var enabled
    @State private var grip:(raw:Double,at:CGFloat)?
    @GestureState private var held = false
    @State private var hovering = false

    private func set(_ fraction:Double) {
        let clamped = min(1,max(0,(fraction*240).rounded()/240))
        let next = horizontal && catches && abs(clamped - 0.5) < 0.02 ? 0.5 : clamped
        if next != value { value = next }
    }
    private func follow(_ event:DragGesture.Value,_ length:CGFloat,_ travel:CGFloat) {
        let along = { (point:CGPoint) in horizontal ? point.x : length - point.y }
        if let grip, grip.at == along(event.location) { return }
        let start = Double((along(event.startLocation) - MeterScale.foot)/travel)
        let last = grip ?? (abs(start - value)*travel < 8 ? value : start, along(event.startLocation))
        let fine = NSEvent.modifierFlags.contains(.shift)
        let raw = min(1,max(0,last.raw + Double((along(event.location) - last.at)/travel) * (fine ? 0.2 : 1)))
        grip = (raw,along(event.location))
        set(raw)
    }
    var body: some View {
        let told = grip != nil, live = enabled && (hovering || told)
        GeometryReader { area in
            let length = horizontal ? area.size.width : area.size.height
            let head = horizontal ? MeterScale.foot : MeterScale.head
            let travel = max(1,length - MeterScale.foot - head)
            let place = { (fraction:Double) -> CGPoint in
                horizontal ? CGPoint(x:MeterScale.foot + travel*fraction,y:area.size.height/2)
                    : CGPoint(x:area.size.width/2,y:head + travel*(1-fraction))
            }
            ZStack {
                if horizontal {
                    Capsule(style:.circular).fill(Color(white:enabled ? 0.12 : 0.07))
                        .frame(width:travel + 12,height:12).position(place(0.5))
                    Rectangle().fill(StudioInk.edge).frame(width:1,height:12).position(place(reset))
                }
                cap(live,told).position(place(value))
            }
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(count:2) { set(reset) }
            .simultaneousGesture(DragGesture(minimumDistance:0,coordinateSpace:.local)
                .updating($held) { _, now, _ in now = true }
                .onChanged { follow($0,length,travel) }
                .onEnded { event in
                    if grip != nil { follow(event,length,travel) }
                    grip = nil
                })
        }
        .onChange(of:held) { if !held { grip = nil } }
        .zIndex(told ? 1 : 0)
        .help(enabled ? "Shift for fine steps · Double-click to reset" + hint : "")
        .accessibilityElement(children:.ignore)
        .accessibilityLabel(label)
        .accessibilityValue(detail)
        .accessibilityAdjustableAction { direction in
            set(value + (direction == .increment ? 0.02 : -0.02))
        }
        .accessibilityAction(named:"Reset") { set(reset) }
    }
    @ViewBuilder private func cap(_ live:Bool,_ told:Bool) -> some View {
        if let stamp, told {
            Text(stamp).font(.system(size:10.5,weight:.semibold).monospacedDigit())
                .foregroundStyle(Color.black).padding(.horizontal,5).frame(height:16).fixedSize()
                .background(Capsule(style:.circular).fill(.white))
        } else {
            let shape = RoundedRectangle(cornerRadius:3.5,style:.continuous)
            shape.fill(enabled ? Color(white:live ? 1 : 0.92) : .black)
                .overlay(shape.strokeBorder(enabled ? .clear : StudioInk.edge))
                .frame(width:horizontal ? 8 : nil,height:horizontal ? 22 : 7)
                .background(RoundedRectangle(cornerRadius:5,style:.continuous).fill(.black).padding(-1.5))
        }
    }
}

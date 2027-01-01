import Combine
import SwiftUI

@MainActor final class SoundLayout: ObservableObject {
    static let shared = SoundLayout()
    @Published private(set) var rows: [Bool]
    private var watches = Set<AnyCancellable>()

    static var now: [Bool] {
        let saved = UserDefaults.standard
        return [saved.object(forKey:Effects.shownKey) as? Bool ?? true, Headphones.shared.active && saved.object(forKey:Headphones.shownKey) as? Bool ?? true,
                Booth.shared.active || Microphone.shared.active]
    }
    static var reachable: Bool { UserDefaults.standard.object(forKey:Headphones.shownKey) as? Bool ?? true }
    private init() {
        rows = Self.now
        let settings = NotificationCenter.default.publisher(for:UserDefaults.didChangeNotification).map { _ in }.eraseToAnyPublisher()
        for change in [settings, Headphones.shared.$chosen.map { _ in }.eraseToAnyPublisher(), Booth.shared.$chosen.map { _ in }.eraseToAnyPublisher(), Microphone.shared.$chosen.map { _ in }.eraseToAnyPublisher()] {
            change.receive(on:RunLoop.main).sink { [weak self] in
                MainActor.assumeIsolated {
                    guard let self, self.rows != Self.now else { return }
                    self.rows = Self.now
                }
            }.store(in:&watches)
        }
    }
}

struct PhonesRow: View {
    @ObservedObject var phones: Headphones
    @State private var open = false

    var body: some View {
        HStack(spacing:0) {
            Text("Cue").frame(width:28,alignment:.leading)
            MixerFader(value:Binding(get:{ phones.mix },set:{ phones.set(mix:$0) }),horizontal:true,reset:0.5,
                       label:"Headphone mix",stamp:nil,detail:"\(Int((phones.mix * 100).rounded()))% master")
            Text("Master").frame(width:46,alignment:.trailing)
            SoundKnob(value:Binding(get:{ phones.level },set:{ phones.set(level:$0) }),usual:0.75,label:"Headphone level",
                      hint:" · Right-click for headphones, booth and mic",read:SoundKnob.fader)
                .frame(width:32)
        }
        .opacity(phones.connected ? 1 : 0.5)
        .font(.system(size:11,weight:.medium)).foregroundStyle(StudioInk.quiet)
        .buttonStyle(.plain)
        .accessibilityElement(children:.contain)
        .accessibilityLabel("Headphones")
        .listenPanel($open)
    }
}

struct SideRow: View {
    @ObservedObject var booth: Booth
    @ObservedObject var mic: Microphone
    @State private var open = false

    var body: some View {
        HStack(spacing:0) {
            if booth.active {
                HStack(spacing:4) {
                    Text("Booth")
                    SoundKnob(value:Binding(get:{ booth.level },set:{ booth.set(level:$0) }),usual:0.75,label:"Booth level",
                              hint:" · Right-click for headphones, booth and mic",read:SoundKnob.fader)
                        .frame(width:32)
                }
                .opacity(booth.connected ? 1 : 0.5)
            }
            Spacer(minLength:0)
            if mic.active {
                HStack(spacing:4) {
                    MicSwitch(mic:mic)
                    SoundKnob(value:Binding(get:{ mic.level },set:{ mic.set(level:$0) }),usual:0.5,label:"Mic level",
                              hint:" · Right-click for headphones, booth and mic",read:SoundKnob.voice)
                        .frame(width:32)
                }
                .opacity(mic.missing == nil ? 1 : 0.5)
            }
        }
        .font(.system(size:11,weight:.medium)).foregroundStyle(StudioInk.quiet)
        .buttonStyle(.plain)
        .accessibilityElement(children:.contain)
        .accessibilityLabel("Booth and mic")
        .listenPanel($open)
    }
}

struct MicSwitch: View {
    @ObservedObject var mic: Microphone
    @State private var hovering = false

    var body: some View {
        Button(action:mic.toggle) {
            HStack(spacing:5) {
                Image(systemName:mic.on ? "mic.fill" : "mic").font(.system(size:11.5,weight:.semibold))
                Text("Mic")
            }
            .foregroundStyle(mic.on ? Color.black : hovering ? StudioInk.ink : StudioInk.second)
            .padding(.horizontal,9).frame(height:20)
            .background(Capsule(style:.circular).fill(mic.on ? StudioInk.ink : .clear))
            .overlay(Capsule(style:.circular).strokeBorder(mic.on ? .clear : hovering ? StudioInk.second : StudioInk.edge))
            .frame(height:28).contentShape(Rectangle())
        }
        .onHover { hovering = $0 }
        .help(mic.on ? "Turn the mic off" : "Turn the mic on")
        .accessibilityLabel("Mic").accessibilityValue(mic.on ? "On" : "Off")
    }
}

extension SoundKnob {
    static func fader(_ value: Double) -> String { decibels(MixKernel.faderDB(value)) + " dB" }
    static func share(_ mix: Double) -> String {
        let part = Int((mix * 100).rounded())
        return "\(100 - part) / \(part)"
    }
    static func voice(_ value: Double) -> String { decibels(Microphone.decibels(value)) + " dB" }
}

extension View {
    func listenPanel(_ open: Binding<Bool>, deck: Int? = nil) -> some View {
        background(RightClick { open.wrappedValue = true })
            .accessibilityAction(named:"Headphones, booth and mic") { open.wrappedValue = true }
            .popover(isPresented:open,arrowEdge:.bottom) {
                ListenPanel(deck:deck).studioFocusBoundary { open.wrappedValue = false }
            }
    }
}

struct ListenPanel: View {
    var deck: Int?
    @ObservedObject private var phones = Headphones.shared
    @ObservedObject private var booth = Booth.shared
    @ObservedObject private var mic = Microphone.shared
    @ObservedObject private var preview = SongPreview.shared
    @ObservedObject private var audio = AudioOutputs.shared

    var body: some View {
        VStack(alignment:.leading,spacing:8) {
            heading("Headphones")
            choice("Output",phones.choices,phones.chosen,Self.name(phones)) {
                phones.choose($0)
                if let deck, phones.active, !phones.cued.contains(deck) { phones.toggle(deck) }
            }
            if let hint = SoundHints.phones(phones) { note(hint) }
            if phones.active {
                level("Level",phones.level,0.75,SoundKnob.fader) { phones.set(level:$0) }
                level("Cue / master",phones.mix,0.5,SoundKnob.share) { phones.set(mix:$0) }
            }
            level("Preview",preview.level,0.75,SoundKnob.fader) { preview.set(level:$0) }
            if phones.active {
                if !phones.divided { toggle("Split cue",phones.apart,"Cue left · master right") { phones.set(apart:$0) } }
                toggle("Pre-EQ cue",phones.early,"Cue tap before EQ and filter") { phones.set(early:$0) }
            }
            StudioInk.rule.frame(height:1).padding(.vertical,4)
            heading("Booth")
            choice("Output",booth.choices,booth.chosen,Self.name(booth)) { booth.choose($0) }
            if let hint = SoundHints.booth(booth) { note(hint) }
            if booth.active { level("Level",booth.level,0.75,SoundKnob.fader) { booth.set(level:$0) } }
            StudioInk.rule.frame(height:1).padding(.vertical,4)
            HStack {
                heading("Mic")
                Spacer()
                if mic.active { MicSwitch(mic:mic).buttonStyle(.plain) }
            }
            choice("Input",mic.choices,mic.chosen,Self.name(mic)) { mic.choose($0) }
            if let hint = SoundHints.mic(mic) { note(hint) }
            if mic.active {
                level("Level",mic.level,0.5,SoundKnob.voice) { mic.set(level:$0) }
                if mic.on { MicMeter(mic:mic).padding(.leading,Self.label + 4).padding(.trailing,60) }
                toggle("Talkover",mic.over,"Music −12 dB while speaking") { mic.set(over:$0) }
                toggle("Mic in the booth",mic.room,"Feedback risk at high booth level") { mic.set(room:$0) }
            }
        }
        .deckPanel(320)
        .onAppear { audio.watch() }
    }
    private static let label: CGFloat = 92
    static func name(_ side: SideOutput) -> (String) -> String {
        { code in
            if code.isEmpty { return "Off" }
            if code == Headphones.split { return "Split the main output" }
            return side.outputs.first { $0.code == code }?.title ?? (code == side.chosen ? side.title : "Not connected")
        }
    }
    static func name(_ mic: Microphone) -> (String) -> String {
        { code in code.isEmpty ? "Off" : mic.inputs.first { $0.code == code }?.title ?? mic.missing ?? "Not connected" }
    }
    private func heading(_ text: String) -> some View {
        Text(text).font(StudioInk.title(16)).accessibilityAddTraits(.isHeader)
    }
    private func note(_ text: String) -> some View {
        Text(text).font(.system(size:12)).foregroundStyle(StudioInk.quiet).fixedSize(horizontal:false,vertical:true)
    }
    private func choice(_ label: String, _ values: [String], _ value: String, _ title: @escaping (String) -> String,
                        _ set: @escaping (String) -> Void) -> some View {
        HStack(spacing:8) {
            Text(label).foregroundStyle(StudioInk.second).lineLimit(1).fixedSize()
            Spacer(minLength:0)
            StudioChoice(label:label,values:values,value:Binding(get:{ value },set:set),widest:140,title:title)
        }.frame(minHeight:30)
    }
    private func level(_ label: String, _ value: Double, _ usual: Double, _ read: (Double) -> String, _ set: @escaping (Double) -> Void) -> some View {
        LevelRow(label:label,value:Binding(get:{ value },set:set),usual:usual,text:read(value),lead:Self.label)
    }
    private func toggle(_ label: String, _ on: Bool, _ hint: String, _ set: @escaping (Bool) -> Void) -> some View {
        HStack {
            Text(label).foregroundStyle(StudioInk.second).accessibilityHidden(true)
            Spacer(minLength:0)
            Toggle(label,isOn:Binding(get:{ on },set:set)).toggleStyle(.switch).labelsHidden()
        }.frame(minHeight:28).help(hint)
    }
}

struct LevelRow: View {
    let label: String
    @Binding var value: Double
    let usual: Double
    let text: String
    var lead: CGFloat?
    var spoken = ""

    var body: some View {
        HStack(spacing:4) {
            if let lead { Text(label).foregroundStyle(StudioInk.second).frame(width:lead,alignment:.leading).accessibilityHidden(true) }
            MixerFader(value:$value,horizontal:true,reset:usual,label:spoken.isEmpty ? label : spoken,stamp:nil,detail:text)
            Worded(text).font(.system(size:12).monospacedDigit()).foregroundStyle(StudioInk.second)
                .frame(width:56,alignment:.trailing).accessibilityHidden(true)
        }.frame(height:28)
    }
}

struct MicMeter: View {
    let mic: Microphone
    var body: some View {
        TimelineView(.periodic(from:.now,by:1 / 20)) { _ in
            let peak = mic.peak, level = peak <= 0 ? 0 : min(1,max(0,1 + 20 * log10(peak) / 48))
            Capsule(style:.circular).fill(Color(white:0.12)).overlay(alignment:.leading) {
                GeometryReader { area in Capsule(style:.circular).fill(StudioInk.ink).frame(width:area.size.width * level) }
            }
        }
        .frame(height:4).accessibilityHidden(true)
    }
}

@MainActor enum SoundHints {
    static func phones(_ phones: Headphones) -> String? {
        if let missing = phones.missing { return "\(missing) disconnected · reconnects automatically" }
        if phones.crowded { return "In use as master output · select another" }
        if phones.refused { return "\(phones.title) unavailable" }
        if phones.divided { return "Cue left, master right, both mono · split cable required" }
        if phones.active { return nil }
        return phones.outputs.isEmpty ? "Single output · split it or connect headphones" : nil
    }
    static func booth(_ booth: Booth) -> String? {
        if let missing = booth.missing { return "\(missing) disconnected · reconnects automatically" }
        if booth.crowded { return "In use as master output · select another" }
        if booth.refused { return "\(booth.title) unavailable" }
        return !booth.active && booth.outputs.isEmpty ? "Second output required · e.g. 4-channel interface" : nil
    }
    static func mic(_ mic: Microphone) -> String? {
        if mic.denied { return Microphone.blocked }
        if let missing = mic.missing { return "\(missing) disconnected" }
        if mic.refused { return "\(mic.title) unavailable" }
        return !mic.active && mic.inputs.isEmpty ? "No input device" : nil
    }
}

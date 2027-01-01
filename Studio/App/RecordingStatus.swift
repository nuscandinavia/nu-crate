import SwiftUI
import StudioKit

struct RecordingStatus: View {
    @ObservedObject private var recorder = Recorder.shared
    @ObservedObject private var keyboard = KeyboardPlans.shared

    var body: some View {
        if recorder.running {
            HStack(spacing:9) {
                Circle().fill(Theme.ink).frame(width:7,height:7)
                Text(Recorder.stamp(recorder.seconds)).monospacedDigit().fixedSize()
                RecordingLevel(level:recorder.level)
                Button(action:recorder.stop) {
                    Image(systemName:"stop.fill").font(.system(size:10,weight:.bold)).foregroundStyle(Theme.secondary)
                        .frame(width:28,height:32).contentShape(Rectangle())
                }.help("Stop recording"+keyboard.hint("record.toggle")).accessibilityLabel("Stop recording")
            }
            .font(.system(size:13)).padding(.leading,13).padding(.trailing,4).frame(height:32)
            .overlay(Capsule(style:.circular).strokeBorder(Color(white:0.26)).allowsHitTesting(false))
            .accessibilityElement(children:.contain).accessibilityLabel("Recording")
        } else if let result = recorder.result {
            Text(result.saved ? "Recorded" : "Stopped").font(.system(size:13)).fixedSize().outline()
                .popover(isPresented:Binding(get:{ recorder.result != nil },set:{ if !$0 { recorder.result = nil } }),arrowEdge:.bottom) {
                    RecordingSheet(result:result).preferredColorScheme(.dark)
                }
        }
    }
}

private struct RecordingLevel: View {
    let level: Double

    var body: some View {
        let db = level > 0 ? 20 * log10(level) : -60, part = min(1,max(0,(db + 48) / 48))
        ZStack(alignment:.leading) {
            Capsule(style:.circular).fill(Color(white:0.2))
            Capsule(style:.circular).fill(Theme.ink).frame(width:46 * part)
        }
        .frame(width:46,height:4)
        .overlay(alignment:.trailing) { if level >= 1 { Circle().fill(Theme.ink).frame(width:7,height:7).offset(x:10) } }
        .accessibilityElement(children:.ignore).accessibilityLabel("Level")
        .accessibilityValue(level > 0 ? "\(Int(db.rounded())) dB" : "Silent")
    }
}

struct RecordingSheet: View {
    @ObservedObject private var recorder = Recorder.shared
    let result: RecordingResult
    @State private var name: String
    @State private var issue: String?

    init(result: RecordingResult) {
        self.result = result
        _name = State(initialValue:result.name)
    }
    private var peak: String { result.peak <= -100 ? "Silent" : decibels(result.peak) + " dB" }
    private func rename() { issue = recorder.rename(name) }

    var body: some View {
        VStack(alignment:.leading,spacing:14) {
            Text(result.saved ? "Recording saved" : "Recording stopped").font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
            if let warning = result.warning {
                note(warning)
                note(result.path)
            }
            HStack(alignment:.top,spacing:0) {
                fact(result.audio ? "Length" : "Confirmed",Recorder.stamp(Int(result.confirmed)))
                fact("Peak",peak)
                fact("Tracks",result.tracks.formatted())
            }
            if result.peak > 0 { note("The mix went over 0 dB and was clipped. Lower the faders a little next time.") }
            if result.lost > 0 { note("The disk was too slow. " + (result.lost < 1.5 ? "1 s is" : "\(Int(result.lost.rounded())) s are") + " silent in the file.") }
            if result.parts.count > 1, result.saved { note("Saved as \(result.parts.count) files. One file holds 4 GB.") }
            HStack(spacing:8) {
                StudioField(title:"Name",text:$name).onSubmit(rename)
                Button(action:rename) { Text("Rename").outline() }
                    .disabled(name.trimmingCharacters(in:.whitespaces) == result.name)
                    .opacity(name.trimmingCharacters(in:.whitespaces) == result.name ? 0.4 : 1)
            }
            if let issue { note(issue) }
            HStack(spacing:8) {
                Button { issue = recorder.delete() } label: { Text("Delete").outline() }.accessibilityLabel("Delete recording")
                Spacer(minLength:0)
                Button(action:recorder.reveal) { Text("Show in Finder").outline() }
                Button { recorder.result = nil } label: { Text("Done").fontWeight(.medium).outline(true) }
            }
        }
        .font(.system(size:13)).foregroundStyle(Theme.ink).buttonStyle(.plain).tint(.white)
        .padding(18).frame(width:380).background(.black)
        .onChange(of:result.path) { name = result.name }
    }
    private func fact(_ title: String,_ value: String) -> some View {
        VStack(alignment:.leading,spacing:3) {
            Text(title).foregroundStyle(Theme.tertiary)
            Text(value).font(.system(size:16,weight:.medium)).monospacedDigit()
        }.frame(maxWidth:.infinity,alignment:.leading).accessibilityElement(children:.combine)
    }
    private func note(_ text: String) -> some View {
        Text(text).foregroundStyle(Theme.secondary).fixedSize(horizontal:false,vertical:true)
    }
}

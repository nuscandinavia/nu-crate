import AppKit
import SwiftUI
import StudioKit

struct SettingsSound: View, SettingsPane {
    @ObservedObject private var audio = AudioOutputs.shared
    @ObservedObject private var phones = Headphones.shared
    @ObservedObject private var booth = Booth.shared
    @ObservedObject private var mic = Microphone.shared
    @ObservedObject private var preview = SongPreview.shared

    private func level(_ name: String, _ light: String, _ value: Double, _ usual: Double, _ read: (Double) -> String, _ set: @escaping (Double) -> Void) -> some View {
        row(name) {
            LevelRow(label:name,value:Binding(get:{ value },set:set),usual:usual,text:read(value),spoken:light).frame(width:300)
        }.lights(light,value)
    }
    private func check(_ name: String, _ on: Bool, _ set: @escaping (Bool) -> Void) -> some View {
        check(name,Binding(get:{ on },set:set)).lights(name,on)
    }

    var body: some View {
        divider()
        heading("Headphones").onAppear { audio.watch() }
        row("Headphone output") {
            StudioChoice(label:"Headphones",values:phones.choices,value:Binding(get:{ phones.chosen },set:{ phones.choose($0) }),title:ListenPanel.name(phones))
        }.lights("Headphone output",phones.chosen)
        note(SoundHints.phones(phones) ?? (phones.active ? "Bluetooth adds latency · wired for beatmatching by ear" : "No output selected · headphone cue off"))
        if phones.active {
            level("Level","Headphone level",phones.level,0.75,SoundKnob.fader) { phones.set(level:$0) }
            level("Cue / master","Cue / master",phones.mix,0.5,SoundKnob.share) { phones.set(mix:$0) }
        }
        level("Preview level","Preview level",preview.level,0.75,SoundKnob.fader) { preview.set(level:$0) }
        note("Waveform click in the track list · headphones required while a deck plays")
        if phones.active {
            if !phones.divided { check("Split cue",phones.apart) { phones.set(apart:$0) } }
            check("Pre-EQ cue",phones.early) { phones.set(early:$0) }
        }
        divider()
        heading("Booth")
        row("Booth output") {
            StudioChoice(label:"Booth output",values:booth.choices,value:Binding(get:{ booth.chosen },set:{ booth.choose($0) }),title:ListenPanel.name(booth))
        }.lights("Booth output",booth.chosen)
        if let hint = SoundHints.booth(booth) { note(hint) }
        if booth.active { level("Level","Booth level",booth.level,0.75,SoundKnob.fader) { booth.set(level:$0) } }
        divider()
        heading("Mic")
        row("Input") {
            StudioChoice(label:"Mic input",values:mic.choices,value:Binding(get:{ mic.chosen },set:{ mic.choose($0) }),title:ListenPanel.name(mic))
        }.lights("Input",mic.chosen)
        if let hint = SoundHints.mic(mic) { note(hint) }
        if mic.active {
            level("Level","Mic level",mic.level,0.5,SoundKnob.voice) { mic.set(level:$0) }
            check("Talkover",mic.over) { mic.set(over:$0) }
            check("Mic in the booth",mic.room) { mic.set(room:$0) }
        }
        divider()
        heading("Recording")
        row("Folder",spoken:true) {
            Text((Recorder.folder.path as NSString).abbreviatingWithTildeInPath).textCase(nil).foregroundStyle(Theme.secondary)
            Button {
                let folder = Recorder.folder
                try? FileManager.default.createDirectory(at:folder,withIntermediateDirectories:true)
                NSWorkspace.shared.open(folder)
            } label: { Text("Show in Finder").outline() }
        }
        note("24-bit AIFF · tracklist as TXT and CUE")
    }
}

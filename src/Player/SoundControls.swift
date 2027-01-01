import Foundation

@MainActor enum SoundControls {
    static func showHeadphoneSetupHint() {
        SoundNotes.said.send("Choose headphones in Settings › Audio to hear a deck before the others do.")
    }
    static func toggleHeadphone(_ deck: Int) {
        let phones = Headphones.shared
        phones.toggle(deck)
        if !phones.active, phones.cued.contains(deck) { showHeadphoneSetupHint() }
    }
    static func headphoneMix(_ value: Double) { Headphones.shared.set(mix:value) }
    static func headphoneLevel(_ value: Double) { Headphones.shared.set(level:value) }
    static func toggleEffect(_ deck: Int) { Effects.shared.unit(deck)?.toggle() }
    static func chooseEffect(_ deck: Int, _ kind: Int) {
        if let kind = EffectKind(rawValue:kind) { Effects.shared.unit(deck)?.choose(kind) }
    }
    static func effectAmount(_ deck: Int, _ value: Double) { Effects.shared.unit(deck)?.set(amount:value) }
    static func effectBeats(_ deck: Int, _ beats: Double) { Effects.shared.unit(deck)?.set(beats:beats) }
    static func previewLevel(_ value: Double) { SongPreview.shared.set(level:value) }
    static func boothLevel(_ value: Double) { Booth.shared.set(level:value) }
    static func micLevel(_ value: Double) { Microphone.shared.set(level:value) }
    static func toggleRecording() { Recorder.shared.toggle() }

    static func headphoneOn(_ deck: Int) -> Bool { Headphones.shared.cued.contains(deck) }
    static func effectOn(_ deck: Int) -> Bool { Effects.shared.unit(deck)?.on ?? false }
    static var recording: Bool { Recorder.shared.running }
}

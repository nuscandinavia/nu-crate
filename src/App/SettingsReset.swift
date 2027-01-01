import SwiftUI
import StudioKit

enum SettingsDefaults {
    private static let asks = true
    static let values: [SettingsPage: [String: NSObject]] = [
        .decks: ["studio.decks": 2 as NSNumber, "studio.showPads": true as NSNumber, LoadLock.key: LoadLock.usual as NSNumber,
                 PitchEngine.key: PitchEngine.standard.rawValue as NSNumber,
                 EQMode.key: EQMode.standard.rawValue as NSString,
                 "studio.keyLock": true as NSNumber, Deck.tempoRangeKey: 10 as NSNumber, "studio.quantizeBeats": 1 as NSNumber, BeatJump.key: BeatJump.usual as NSNumber,
                 "studio.cueWaits": true as NSNumber, "studio.cueGrace": 60.0 as NSNumber,
                 "studio.showMixer": true as NSNumber, Effects.shownKey: true as NSNumber, Headphones.shownKey: true as NSNumber, "studio.crossfader": true as NSNumber, CrossCurve.key: CrossCurve.standard as NSNumber, FilterPeak.key: FilterPeak.standard as NSNumber, "studio.ghostCues": true as NSNumber, WaveTone.key: false as NSNumber,
                 "studio.zoom": 1 as NSNumber, WaveShape.key: WaveShape.standard.rawValue as NSString],
        .stems: [Stems.key: false as NSNumber, Stems.limitKey: Stems.standard as NSNumber, Stems.aheadKey: true as NSNumber,
                 StemGlue.key: StemGlue.standard as NSNumber, StemGlue.depthKey: StemGlue.usual as NSNumber],
        .audio: [AudioOutputs.key: "" as NSString, Headphones.key: NSNull(), SongPreview.levelKey: 0.75 as NSNumber, Headphones.splitKey: false as NSNumber, Headphones.earlyKey: false as NSNumber,
                 Booth.key: "" as NSString, Booth.levelKey: 0.75 as NSNumber,
                 Microphone.key: "" as NSString, Microphone.levelKey: 0.5 as NSNumber, Microphone.overKey: false as NSNumber, Microphone.roomKey: false as NSNumber, "studio.headroom": 6 as NSNumber, MasterLimiter.key: MasterLimiter.standard as NSNumber, Loudness.key: false as NSNumber],
        .analysis: [AnalysisSettings.enabled: true as NSNumber, TempoRange.low: NSNull(), TempoRange.high: NSNull(), AnalysisSettings.grid: true as NSNumber, AnalysisSettings.hot: true as NSNumber,
                    AnalysisSettings.memory: true as NSNumber, AnalysisSettings.key: true as NSNumber, AnalysisSettings.auto: false as NSNumber, AnalysisSettings.ask: asks as NSNumber,
                    StemModel.key: StemModel.usual.rawValue as NSString, CueProfile.key: (CueProfile.all.first?.id ?? "") as NSString, "studio.useEvidence": true as NSNumber, CodexAsk.key: CodexAsk.usual.rawValue as NSString],
        .browser: ["studio.keyHighlights": true as NSNumber, "studio.showRelative": true as NSNumber, "studio.showAdjacent": true as NSNumber,
                   "studio.camelot": true as NSNumber, "studio.artFill": true as NSNumber, RowSize.key: RowSize.initial as NSNumber,
                   PlayRule.delay: PlayRule.standard as NSNumber, PlayRule.fader: true as NSNumber, MyTags.comments: MyTags.commented as NSNumber],
        .controllers: [MidiCenter.key: true as NSNumber],
        .data: [FileTags.key: FileTags.defaultOn as NSNumber, FileTags.notes: true as NSNumber],
        .usb: [DeviceMenus.key: NSNull(), PlayerSetup.key: NSNull(), ImportKind.main: true as NSNumber]
            .merging(ImportKind.allCases.map { ($0.key, $0.usual as NSNumber) }) { $1 }
    ]

    static func changed(_ page: SettingsPage) -> [String: Any] {
        (values[page] ?? [:]).reduce(into: [:]) { found, item in
            if let now = UserDefaults.standard.object(forKey: item.key), !item.value.isEqual(now) { found[item.key] = now }
        }
    }
    @MainActor static func apply(_ settings: [String: Any], to page: SettingsPage, _ lib: Library) {
        for key in (values[page] ?? [:]).keys {
            switch key {
            case AudioOutputs.key: AudioOutputs.shared.choose(settings[key] as? String ?? "")
            case Headphones.key: Headphones.shared.choose(settings[key] as? String ?? "")
            case Headphones.splitKey: Headphones.shared.set(apart: settings[key] as? Bool ?? false)
            case Headphones.earlyKey: Headphones.shared.set(early: settings[key] as? Bool ?? false)
            case SongPreview.levelKey: SongPreview.shared.set(level: settings[key] as? Double ?? 0.75)
            case Booth.key: Booth.shared.choose(settings[key] as? String ?? "")
            case Booth.levelKey: Booth.shared.set(level: settings[key] as? Double ?? 0.75)
            case Microphone.key: Microphone.shared.choose(settings[key] as? String ?? "")
            case Microphone.levelKey: Microphone.shared.set(level: settings[key] as? Double ?? 0.5)
            case Microphone.overKey: Microphone.shared.set(over: settings[key] as? Bool ?? false)
            case Microphone.roomKey: Microphone.shared.set(room: settings[key] as? Bool ?? false)
            case DeviceMenus.key, PlayerSetup.key: lib.stick.restore(settings[key] as? Data, key)
            case "studio.decks":
                let decks = settings[key] as? Int ?? 2
                if lib.count != decks { lib.setCount(decks) }
            case MyTags.comments: lib.setTagComments(settings[key] as? Bool ?? MyTags.commented)
            default:
                if let value = settings[key] { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
            }
        }
    }
}

struct SettingsReset: View {
    @ObservedObject var lib: Library
    let page: SettingsPage
    @State private var before: [String: Any]?
    @State private var differs = false

    var body: some View {
        HStack {
            if differs {
                Button { reset() } label: { Text("Reset this page").underlined() }
            } else if let before {
                Text("Page reset").foregroundStyle(Theme.tertiary)
                Button {
                    SettingsDefaults.apply(before, to: page, lib)
                    self.before = nil
                    look()
                } label: { Text("Undo").underlined() }
            }
        }
        .font(Theme.text(13)).frame(height: differs || before != nil ? 22 : 0).padding(.top, differs || before != nil ? 4 : 0)
        .onAppear(perform: look)
        .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification).receive(on: RunLoop.main)) { _ in look() }
        .onChange(of: lib.count) { look() }
    }

    private func look() {
        let next = !SettingsDefaults.changed(page).isEmpty || page == .decks && lib.count != 2
        if next != differs { differs = next }
        if next { before = nil }
    }
    private func reset() {
        var saved = SettingsDefaults.changed(page)
        if page == .decks { saved["studio.decks"] = lib.count }
        SettingsDefaults.apply([:], to: page, lib)
        differs = false
        before = saved
    }
}

private extension Text {
    func underlined() -> some View { underline(color: Theme.tertiary).foregroundStyle(Theme.secondary) }
}

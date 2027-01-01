import SwiftUI
import StudioKit

struct SettingsAnalysis: View, SettingsPane {
    @ObservedObject var lib: Library
    @AppStorage(AnalysisSettings.enabled) private var enabled = true
    @AppStorage(AnalysisSettings.grid) private var grid = true
    @AppStorage(AnalysisSettings.key) private var key = true
    @AppStorage(AnalysisSettings.hot) private var hot = true
    @AppStorage(AnalysisSettings.memory) private var memory = true
    @AppStorage(AnalysisSettings.auto) private var auto = false
    @AppStorage(AnalysisSettings.ask) private var ask = false
    @AppStorage(CueProfile.key) private var chosen = CueProfile.all.first?.id ?? ""
    @State private var caption = ProfileCaption()
    @State private var state = AnalysisState.now
    @State private var keyless = [String]()
    @State private var bare = 0

    private var waiting: Int { state.running ? max(0, state.total - state.finished) : bare }
    private var profile: CueProfile? { CueProfile.all.first { $0.id == chosen } ?? CueProfile.all.first }

    var body: some View {
        if let absent = AnalysisEngine.absent {
            heading("Local analysis")
            note(absent + " · Beatgrids, keys and cues from Rekordbox used as is")
        } else {
            local
        }
        divider().onChange(of: lib.history.count, initial: true) { bare = lib.allIDs.count { lib.tracks[$0].map { $0.hot.isEmpty && $0.memory.isEmpty && !$0.protected } == true } }
        CodexOffer(waiting: waiting)
        divider()
        if AnalysisEngine.absent == nil {
            rest
            divider()
        }
        heading("Changes")
        row("Saved changes", spoken: true) { Text(lib.history.count.formatted()).monospacedDigit() }
    }

    @ViewBuilder private var local: some View {
        HStack(spacing: 14) {
            Text("Local analysis").font(Theme.brand(16)).accessibilityHidden(true)
            Spacer()
            Toggle("Local analysis", isOn: $enabled).toggleStyle(.switch).labelsHidden()
                .onChange(of: enabled) { if !enabled, Analyses.shared.running { Analyses.shared.cancel() } }
        }.followsAnalysis($state)
            .onChange(of: lib.history.count, initial: true) { keyless = lib.allIDs.filter { lib.tracks[$0]?.key.isEmpty == true } }
        note("Beatgrid, key and cue detection · on this Mac · no audio upload")
        if state.running { AnalysisNow(title: lib.tracks[state.current ?? ""]?.title ?? "Next track", state: state) }
        Group {
            HStack(spacing: 24) {
                check("Beatgrid", $grid)
                Rule(vertical: true).frame(height: 18)
                check("Key", $key)
            }.padding(.top, 2)
            HStack(spacing: 24) {
                check("Hot cues", $hot)
                Rule(vertical: true).frame(height: 18)
                check("Memory cues", $memory)
            }
            if !grid && !key && !hot && !memory { note("Nothing selected · analysis inactive") }
            if key, !keyless.isEmpty {
                row(trackCount(keyless.count) + " without key", spoken: true) {
                    Button { Analyses.shared.keys.start(keyless, in: lib) } label: { Text("Analyze key").outline() }
                }
            }
            divider()
            HStack(spacing: 14) {
                heading("Cue profile").padding(.bottom, -5)
                Spacer()
                if let profile {
                    StudioChoice(label: "Cue profile", values: CueProfile.all.map(\.id), value: Binding(get: { profile.id }, set: { chosen = $0 })) { id in
                        CueProfile.all.first { $0.id == id }?.name ?? id
                    }
                }
            }
            if let profile {
                HStack(spacing: 10) {
                    if !caption.name.isEmpty { Text(caption.name).fontWeight(.medium).foregroundStyle(Theme.ink) }
                    Text(caption.text.isEmpty ? profile.summary : caption.text).foregroundStyle(Theme.secondary)
                }.font(Theme.text(13)).lineLimit(1).frame(height: 18).frame(maxWidth: .infinity, alignment: .leading)
                ProfileDemo(profile: profile, hot: hot, memory: memory, running: enabled, caption: $caption).id(profile.id).padding(.top, 2)
            } else {
                note("Cue profile missing · reinstall NU CRATE")
            }
            divider()
            Group { TempoRangeRows(lib: lib) }.disabled(!grid).opacity(grid ? 1 : 0.5)
        }.buttonStyle(SettingsPress()).disabled(!enabled).opacity(enabled ? 1 : 0.5)
    }

    private var rest: some View {
        Group {
            heading("Audio decomposition")
            note("Source separation for cue placement · beatgrid and key from the full mix").padding(.bottom, 8)
            StemChoice(seconds: { Analyses.average(for: $0) })
            divider()
            heading("Automation")
            check("Auto-analyze tracks without cues", $auto)
            choose("Existing cues", [true, false], $ask) { $0 ? "Ask first" : "Replace" }
            note("Manual cues always kept")
        }.buttonStyle(SettingsPress()).disabled(!enabled).opacity(enabled ? 1 : 0.5)
    }
}

import SwiftUI
import StudioKit

enum SettingsPage: String, CaseIterable, Identifiable {
    case analysis = "Analysis", decks = "Decks", stems = "Stems", audio = "Audio", browser = "Browser", controllers = "Controllers", usb = "USB", arrivals = "Import", shortcuts = "Shortcuts", data = "Files and backups"
    case about = "About"
    static var allCases: [SettingsPage] { SettingsSection.allCases.flatMap(\.pages) }
    var id: String { rawValue }
    @MainActor static var tops = [SettingsPage: CGFloat]()
    @MainActor static var wanted: SettingsPage?
}

enum SettingsSection: String, CaseIterable, Identifiable {
    case analysis = "Analysis", decks = "Decks", stems = "Stems", audio = "Audio", library = "Library", controls = "Controls", usb = "USB"
    case about = "About"
    init(_ page: SettingsPage) { self = Self.allCases.first { $0.pages.contains(page) } ?? .analysis }
    var id: String { rawValue }
    var pages: [SettingsPage] {
        switch self {
        case .analysis: [.analysis]
        case .decks: [.decks]
        case .stems: [.stems]
        case .audio: [.audio]
        case .library: Arrivals.shown ? [.browser, .arrivals, .data] : [.browser, .data]
        case .controls: [.shortcuts, .controllers]
        case .usb: [.usb]
        case .about: [.about]
        }
    }
    var symbol: String {
        switch self {
        case .decks: "rectangle.split.1x2"
        case .stems: "square.stack.3d.up"
        case .audio: "hifispeaker"
        case .analysis: "waveform"
        case .library: "music.note.list"
        case .controls: "slider.vertical.3"
        case .usb: "externaldrive"
        case .about: "info.circle"
        }
    }
    static var main: [Self] { allCases.filter { $0 != .about } }
}

struct SettingsView: View {
    @ObservedObject var lib: Library
    var room: CGFloat?
    var titleBar: AnyView?
    static let size = CGSize(width: 880, height: 820)
    static let hoverFill = Color(white: 22.0 / 255)
    @State private var page = SettingsPage.wanted ?? .analysis
    @State private var backups = false
    @State private var lastPage = [SettingsSection: SettingsPage]()

    private var height: CGFloat { min(Self.size.height, (room ?? NSScreen.main?.visibleFrame.height ?? 850) - 130) }
    private var scrollInset: CGFloat {
        guard height < 700 else { return page == .decks ? 16 : page == .analysis ? 24 : 0 }
        switch page {
        case .decks, .audio: return 12
        case .analysis, .stems, .shortcuts, .controllers: return 24
        default: return 0
        }
    }

    private var section: Binding<SettingsSection> {
        Binding(get: { SettingsSection(page) }, set: { next in
            backups = false
            let now = SettingsSection(page)
            guard next != now else { return }
            lastPage[now] = page
            page = lastPage[next] ?? next.pages[0]
        })
    }

    var body: some View {
        VStack(spacing: 0) {
            if let titleBar {
                titleBar.overlay { parts }
                Rule()
            }
            panes
        }
        .frame(width: Self.size.width)
        .textCase(.uppercase)
        .onChange(of: page) { SceneFocus.shared.rest() }
        .onAppear { SettingsPage.wanted = nil }
        .onDisappear { SettingsPage.tops = [:]; SceneFocus.shared.rest() }
        .task { await SceneSound.load() }
    }

    private var panes: some View {
        HStack(spacing: 0) {
            VStack(spacing: 5) {
                ForEach(SettingsSection.main) { item in
                    SettingsTab(item: item, page: section)
                }
                Spacer()
                SettingsTab(item: .about, page: section)
            }.padding(14).frame(width: 176)
            Rule(vertical: true)
            if page == .data, backups { LibraryBackupsPage(lib: lib) { backups = false } } else {
            VStack(spacing: 0) {
                if titleBar == nil, SettingsSection(page).pages.count > 1 {
                    parts.frame(height: 58)
                    Rule()
                }
                if page == .data, backups { LibraryBackupsPage(lib: lib) { backups = false } } else {
                    scene
                    content
                }
            }
            }
        }
        .frame(height: height)
    }

    private var content: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                switch page {
                case .decks: SettingsDecks(lib: lib)
                case .stems: SettingsStems()
                case .audio:
                    SettingsAudio()
                    SettingsSound()
                case .analysis: SettingsAnalysis(lib: lib)
                case .browser: SettingsBrowser(lib: lib)
                case .controllers: MidiSettings(lib: lib)
                case .usb: SettingsUsb(lib: lib)
                case .arrivals: ArrivalsPage(lib: lib)
                case .shortcuts: SettingsShortcuts()
                case .data: SettingsData(lib: lib, backups: $backups)
                case .about: SettingsAbout(height: height)
                }
                SettingsReset(lib: lib, page: page)
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 28).padding(.top, 24).padding(.bottom, 16)
            .background(SettingsScroll(page: page))
        }.id(page).padding(.bottom, scrollInset)
    }

    @ViewBuilder private var parts: some View {
        let section = SettingsSection(page)
        if section.pages.count > 1 {
            StudioSegments(label: section.rawValue, values: section.pages, value: Binding(get: { page }, set: { (page, backups) = ($0, false) }), hoverFill: Self.hoverFill, title: \.rawValue)
        }
    }
    @ViewBuilder private var scene: some View {
        switch page {
        case .decks: pinned(SettingsDeckScene(count: lib.count))
        case .audio: pinned(SettingsAudioScene())
        default: EmptyView()
        }
    }
    @ViewBuilder private func pinned(_ scene: some View) -> some View {
        scene.padding(.horizontal, 28).padding(.top, 24).padding(.bottom, 16)
        Rule()
    }
}

private struct SettingsTab: View {
    let item: SettingsSection
    @Binding var page: SettingsSection
    @State private var hover = false

    var body: some View {
        let on = page == item
        Button { page = item } label: {
            HStack(spacing: 10) {
                Group {
                    if item == .usb { UsbMark(height: 17) } else { Image(systemName: item.symbol) }
                }.frame(width: 18).accessibilityHidden(true)
                Text(item.rawValue).accessibilityLabel(item.rawValue)
                Spacer()
                if item == .about { UpdateMark(selected: on) }
            }.padding(.horizontal, 12).frame(height: 35).contentShape(Rectangle())
            .foregroundStyle(on ? .black : hover ? Theme.ink : Theme.secondary)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(on ? Theme.ink : hover ? SettingsView.hoverFill : .clear))
        }.onHover { hover = $0 }.accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct SettingsScroll: NSViewRepresentable {
    let page: SettingsPage

    final class Probe: NSView {
        var page = SettingsPage.decks
        private var restored = false
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func layout() {
            super.layout()
            guard !restored, let scroll = enclosingScrollView, bounds.height > 1 else { return }
            restored = true
            let clip = scroll.contentView, page = page
            clip.scroll(to: NSPoint(x: 0, y: min(SettingsPage.tops[page] ?? 0, max(0, bounds.height - clip.bounds.height))))
            scroll.reflectScrolledClipView(clip)
            clip.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(moved), name: NSView.boundsDidChangeNotification, object: clip)
        }
        @objc private func moved(_ note: Notification) {
            if window != nil, let clip = note.object as? NSClipView { SettingsPage.tops[page] = max(0, clip.bounds.minY) }
        }
    }
    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.page = page
        return probe
    }
    func updateNSView(_ probe: Probe, context: Context) {}
}

protocol SettingsPane {}
extension SettingsPane {
    func heading(_ title: String) -> some View {
        Text(title).font(Theme.brand(16)).padding(.bottom, 5).accessibilityAddTraits(.isHeader)
    }
    func divider() -> some View { Rule().padding(.vertical, 9) }
    func row<Control: View>(_ name: String, spoken: Bool = false, @ViewBuilder _ control: () -> Control) -> some View {
        HStack(spacing: 14) { Text(name).accessibilityHidden(!spoken); Spacer(minLength: 0); control() }.frame(minHeight: 29)
    }
    func check(_ name: String, _ flag: Binding<Bool>) -> some View {
        row(name) { Toggle(name, isOn: flag).toggleStyle(.switch).labelsHidden() }
    }
    func choose<V: Hashable>(_ name: String, _ values: [V], _ binding: Binding<V>, _ label: @escaping (V) -> String) -> some View {
        row(name) { StudioSegments(label: name, values: values, value: binding, title: label) }
    }
    func note(_ text: String) -> some View {
        Worded(text).font(Theme.text(13)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
    }
}

struct SettingsDecks: View, SettingsPane {
    @ObservedObject var lib: Library
    @AppStorage("studio.showMixer") private var mixer = true
    @AppStorage(Effects.shownKey) private var effects = true
    @AppStorage(Headphones.shownKey) private var phones = true
    @AppStorage("studio.showPads") private var pads = true
    @AppStorage("studio.keyLock") private var keyLock = true
    @AppStorage(PitchEngine.key) private var pitchEngine = PitchEngine.standard
    @AppStorage(EQMode.key) private var eqMode = EQMode.standard
    @AppStorage(FilterPeak.key) private var peak = FilterPeak.standard
    @AppStorage(CrossCurve.key) private var curve = CrossCurve.standard
    @AppStorage(LoadLock.key) private var protect = LoadLock.usual
    @AppStorage("studio.zoom") private var zoom = 1
    @AppStorage("studio.quantizeBeats") private var quantize = 1
    @AppStorage(BeatJump.key) private var jump = BeatJump.usual
    @AppStorage("studio.cueWaits") private var waits = true
    @AppStorage("studio.cueGrace") private var grace = 60.0
    @AppStorage("studio.crossfader") private var crossfader = true
    @AppStorage(Deck.tempoRangeKey) private var tempo = 10
    @AppStorage("studio.ghostCues") private var ghostCues = true
    @AppStorage(WaveShape.key) private var shape = WaveShape.standard
    @AppStorage(WaveTone.key) private var colored = false

    private var zoomTitle: String { zoom < 0 ? "1/\(1 << -zoom)×" : "\((1 << zoom).formatted())×" }
    private var zoomView: String {
        let beats = 36 / pow(2, Double(zoom))
        return beats < 8 ? "\(beats.formatted(.number.precision(.significantDigits(1...2)))) beats in view" : "\((beats / 4).formatted()) bars in view"
    }
    private var graceTitle: String { grace == 0 ? "Off" : "\(Int(grace)) ms" }
    private func stepped(_ change: Int) -> Double { min(150, max(0, ((grace / 10).rounded() + Double(change)) * 10)) }
    private func stepper(_ title: String, _ less: String, _ more: String, _ allowed: @escaping (Int) -> Bool, _ change: @escaping (Int) -> Void) -> some View {
        func step(_ symbol: String, _ name: String, _ by: Int) -> some View {
            Button { change(by) } label: {
                Image(systemName: symbol).font(.system(size: 12, weight: .semibold)).frame(width: 36, height: 29).contentShape(Rectangle())
            }.buttonRepeatBehavior(.enabled).disabled(!allowed(by)).help(name).accessibilityLabel(name).accessibilityValue(title)
        }
        return HStack(spacing: 0) {
            step("minus", less, -1)
            Worded(title).font(.system(size: 12.5, weight: .medium)).frame(width: 62)
            step("plus", more, 1)
        }.overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge).allowsHitTesting(false))
    }

    var body: some View {
        heading("Playback")
        choose("Decks", [2, 4], Binding(get: { lib.count }, set: { lib.setCount($0) })) { String($0) }.lights("Decks", lib.count)
        check("Hot cue pads", $pads).onChange(of: pads) { for deck in lib.units { deck.showPads = pads } }.lights("Hot cue pads", pads)
        check("Load lock on playing decks", $protect).lights("Load lock on playing decks", protect)
        choose("Tempo range", Deck.tempoRanges.map { Int($0) }, $tempo) { "±\($0)%" }.lights("Tempo range", tempo)
        choose("Quantize to", [1, 4], $quantize) { $0 == 1 ? "1 beat" : "1 bar" }.lights("Quantize to", quantize)
        row("Beat jump") {
            Text("Shift \(BeatJump.small(jump))").foregroundStyle(Theme.secondary)
            StudioSegments(label: "Beat jump", values: BeatJump.choices, value: $jump) { "\($0) bars" }
        }.lights("Beat jump", jump)
        check("Hot cue quantize", $waits).lights("Hot cue quantize", waits)
        row("Late press margin") {
            stepper(graceTitle, "Shorter margin", "Longer margin", { stepped($0) != grace }) { grace = stepped($0) }
        }.monospacedDigit().accessibilityElement(children: .contain).accessibilityLabel("Late press margin")
        .disabled(!waits).opacity(waits ? 1 : 0.5).lights("Late press margin", grace)
        divider()
        heading("Waveforms")
        row("Shape") { WaveformChoice() }.padding(.bottom, 8).lights("Shape", shape)
        check("Section colors", $colored).lights("Section colors", colored)
        check("16-bar guides in overview", $ghostCues).lights("16-bar guides in overview", ghostCues)
        row("Starting zoom") {
            Text(zoomView).foregroundStyle(Theme.secondary)
            stepper(zoomTitle, "Zoom out", "Zoom in", { Deck.zoomRange.contains(Double(zoom + $0)) }) { zoom += $0 }
        }.monospacedDigit().accessibilityElement(children: .contain).accessibilityLabel("Starting zoom")
        .onChange(of: zoom) { for deck in lib.units { deck.adjustZoom(Double(zoom) - deck.zoomLevel) } }.lights("Starting zoom", zoom)
        divider()
        heading("NU PITCH")
        choose("Pitch engine", PitchEngine.allCases, $pitchEngine) { "NU PITCH \($0.rawValue)" }.lights("Pitch engine", pitchEngine)
        note("Master tempo algorithms · all decks · switchable during playback")
        check("Master tempo on launch", $keyLock).lights("Master tempo on launch", keyLock)
        divider()
        heading("Mixer")
        check("Center mixer", $mixer).lights("Center mixer", mixer)
        check("Effects", $effects).lights("Effects", effects)
        check("Headphones", $phones).lights("Headphones", phones)
        check("Crossfader", $crossfader).onChange(of: crossfader) { for deck in lib.units { deck.setCrossfaderEnabled(crossfader) } }.lights("Crossfader", crossfader)
        row("Crossfader curve") { CrossfaderCurve(deck: lib.units[0], small: true) }.disabled(!crossfader).opacity(crossfader ? 1 : 0.5).lights("Crossfader curve", curve)
        row("Filter resonance") { FilterResonance(deck: lib.units[0], small: true) }.lights("Filter resonance", peak)
        row("EQ mode") { BandChoice() }.padding(.top, 4).lights("EQ mode", eqMode)
    }
}

struct SettingsAudio: View, SettingsPane {
    @ObservedObject private var audio = AudioOutputs.shared
    @AppStorage("studio.headroom") private var headroom = 6
    @AppStorage(Loudness.key) private var auto = false
    @AppStorage(MasterLimiter.key) private var limiter = MasterLimiter.standard

    var body: some View {
        heading("Output").onAppear { audio.watch() }
        row("Master output") {
            StudioChoice(label: "Master output", values: audio.offered,
                         value: Binding(get: { audio.chosen }, set: { audio.choose($0) }), title: audio.called)
        }.lights("Master output", audio.chosen)
        if let missing = audio.missing { note("\(missing) disconnected · system default active") }
        else if audio.refused { note("\(audio.called(audio.chosen)) unavailable · system default active") }
        else if audio.chosen.isEmpty { note("Follows macOS sound output") }
        else { note("NU CRATE only · macOS output unchanged") }
        divider()
        heading("Level")
        choose("Headroom", [6, 0], $headroom) { $0 == 0 ? "None" : "6 dB" }.lights("Headroom", headroom)
        check("Limiter", $limiter).lights("Limiter", limiter)
        check("Auto gain", $auto).lights("Auto gain", auto)
    }
}

struct SettingsBrowser: View, SettingsPane {
    @ObservedObject var lib: Library
    @AppStorage(PlayRule.delay) private var delay = PlayRule.standard
    @AppStorage(PlayRule.fader) private var faderOnly = true
    @AppStorage("studio.keyHighlights") private var highlights = true
    @AppStorage("studio.showRelative") private var relative = true
    @AppStorage("studio.showAdjacent") private var adjacent = true
    @AppStorage("studio.camelot") private var camelot = true

    var body: some View {
        heading("Track list")
        row("Cover") { BrowserArtChoice() }.padding(.bottom, 4)
        row("Rows") { RowChoice() }.padding(.bottom, 2)
        row("Mark played after") {
            let seconds = PlayRule.range.contains(delay) ? delay : PlayRule.standard
            Slider(value: Binding(get: { Double(seconds) }, set: { delay = Int($0.rounded()) }),
                   in: Double(PlayRule.range.lowerBound)...Double(PlayRule.range.upperBound))
                .frame(width: 208).accessibilityLabel("Mark played after")
                .accessibilityValue(seconds == 1 ? "1 second" : "\(seconds) seconds")
            Text("\(seconds) s").textCase(nil).monospacedDigit().frame(width: 36, alignment: .trailing).accessibilityHidden(true)
            Text("Fader up only").accessibilityHidden(true)
            Toggle("Fader up only", isOn: $faderOnly).toggleStyle(.switch).labelsHidden()
                .accessibilityLabel("Fader up only")
                .help("Session and History time counts only with channel and crossfader open")
        }
        row("Session: \(lib.played.count.formatted()) played", spoken: true) {
            Button { lib.resetPlayed() } label: { Text("Clear played marks").outline() }.disabled(lib.played.isEmpty)
        }
        MyTagComments(lib: lib)
        divider()
        heading("Harmonic mixing")
        HStack(alignment: .top, spacing: 36) {
            VStack(alignment: .leading, spacing: 10) {
                check("Key highlights", $highlights).lights("Key highlights", highlights)
                Group {
                    check("Relative major and minor", $relative).lights("Relative major and minor", relative)
                    check("Neighboring keys", $adjacent).lights("Neighboring keys", adjacent)
                }.disabled(!highlights).opacity(highlights ? 1 : 0.5)
                choose("Keys", [true, false], $camelot) { $0 ? "Camelot" : "Musical" }.lights("Keys", camelot)
            }
            KeyWheel(master: lib.masterKey.isEmpty ? "8A" : lib.masterKey, loaded: !lib.masterKey.isEmpty).frame(width: 192, height: 192)
        }
    }
}

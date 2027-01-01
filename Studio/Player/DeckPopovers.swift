import SwiftUI

struct PanelButton: ButtonStyle {
    var inset: CGFloat = 12
    var corner: CGFloat = 15
    var edge = StudioInk.edge
    var line: CGFloat = 1
    var filled = false

    func makeBody(configuration: Configuration) -> some View { Face(style: self, configuration: configuration) }

    private struct Face: View {
        let style: PanelButton
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        @State private var hovering = false
        var body: some View {
            let shape = RoundedRectangle(cornerRadius: style.corner, style: .circular)
            configuration.label
                .lineLimit(1)
                .padding(.horizontal, style.inset)
                .frame(height: 30)
                .foregroundStyle(style.filled ? Color.black : StudioInk.ink)
                .background(shape.fill(style.filled ? StudioInk.ink
                    : !enabled ? .clear : configuration.isPressed ? .white.opacity(0.22) : hovering ? StudioInk.hover : .clear))
                .overlay(shape.strokeBorder(style.filled ? .clear : style.edge, lineWidth: style.line))
                .opacity(enabled || style.filled ? 1 : 0.4)
                .contentShape([.interaction, .focusEffect], shape)
                .onHover { hovering = $0 }
        }
    }
}

extension View {
    func deckPanel(_ width: CGFloat) -> some View {
        font(.system(size: 13, weight: .medium))
            .buttonStyle(PanelButton())
            .tint(StudioInk.ink)
            .foregroundStyle(StudioInk.ink)
            .padding(16).frame(width: width)
            .background(.black)
    }
}

private struct PanelStep: View {
    let icon: String
    let label: String
    let action: () -> Void
    var body: some View {
        Button(action: action) { Image(systemName: icon).frame(width: 30) }
            .buttonStyle(PanelButton(inset: 0))
            .help(label).accessibilityLabel(label)
    }
}

struct MemoryPanel: View {
    @ObservedObject var deck: Deck
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            let picked = deck.pickedMemory
            HStack {
                Text("Memory cues").font(StudioInk.title(16))
                Spacer()
                if let picked { Text(StudioInk.stamp(picked.at)).monospacedDigit().foregroundStyle(StudioInk.second) }
            }
            if !deck.memory.isEmpty {
                let signs = deck.grid.memory.map { deck.sign(.memory($0.at)) }
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 7), count: signs.contains { $0 != nil } ? 3 : 5), spacing: 7) {
                    ForEach(deck.grid.memory, id: \.at) { cue in
                        Button {
                            deck.editingMemory = cue.at
                            deck.call(memory: cue.at)
                        } label: {
                            HStack(spacing: 4) {
                                Text(String(StudioInk.stamp(cue.at).prefix(while: { $0 != "." })))
                                if let loop = deck.sign(.memory(cue.at)) { LoopSign(); Text(loop.size.short) }
                            }
                            .monospacedDigit().frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PanelButton(inset: 0, edge: Color(cgColor: cue.ink), line: 1.5))
                        .background(RoundedRectangle(cornerRadius: 15, style: .circular).fill(.white.opacity(cue == picked ? 0.22 : 0)))
                        .accessibilityLabel("Memory cue at " + StudioInk.stamp(cue.at))
                        .accessibilityValue(deck.sign(.memory(cue.at))?.spoken ?? "")
                        .accessibilityAddTraits(cue == picked ? .isSelected : [])
                    }
                }
            }
            if let picked {
                HStack(spacing: 7) {
                    CueSwatches(list: CueSwatch.memory, shown: picked.shade, columns: CueSwatch.memory.count) { deck.setMemoryColor(picked.at, $0) }.layoutPriority(1)
                    Button("Auto") { deck.setMemoryColor(picked.at, nil) }.fixedSize().disabled(deck.colors.memory(picked.at) == nil)
                        .help("Back to the automatic color")
                }
                LoopRows(deck: deck, home: .memory(picked.at))
            }
            FreeLoopRows(deck: deck)
            if let beyond = deck.beyond { Text(beyond).foregroundStyle(StudioInk.quiet).fixedSize(horizontal: false, vertical: true) }
            HStack(spacing: 7) {
                Button(deck.loopRange == nil ? "Set" : "Save loop") {
                    let at = deck.loopRange?.lowerBound ?? deck.position
                    deck.addMemory()
                    deck.editingMemory = at
                }.help("Add a memory cue at the playhead")
                Button("Clear") { deck.removeMemory() }.help("Clear the memory cue at the playhead")
                Spacer()
                Button("Undo") { deck.undo() }.disabled(!deck.canUndo).help("Undo the last cue or grid edit")
            }
            if let message = deck.error { Text(message).font(.caption) }
        }
        .deckPanel(332)
        .onAppear { if deck.editingMemory == nil { deck.editingMemory = deck.pickedMemory?.at } }
    }
}

struct HotCuePanel: View {
    @ObservedObject var deck: Deck
    let letter: String
    @State private var guide: Bool
    init(deck: Deck, letter: String) {
        (self.deck, self.letter) = (deck, letter)
        _guide = State(initialValue: GridStage.wanted(deck))
    }
    private var cue: StudioGrid.Cue? { deck.grid.cues.first { $0.slot == letter } }
    var body: some View {
        if guide { GridGuide(number: deck.number, done: next).deckPanel(GridGuide.wide + 32) } else { editor }
    }
    private func next() {
        guide = false
        NoteLesson.shared.begin(deck)
    }
    private var editor: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Text("Hot cue " + letter).font(StudioInk.title(16))
                Spacer()
                if let cue { Text(StudioInk.stamp(cue.at)).monospacedDigit().foregroundStyle(StudioInk.second) }
            }
            if let cue {
                HStack(spacing: 5) {
                    ForEach(Deck.letters, id: \.self) { target in
                        Button { finish { deck.reassign(letter, to: target) } } label: { Text(target).frame(maxWidth: .infinity) }
                            .buttonStyle(PanelButton(inset: 0, corner: 5, filled: target == letter))
                            .disabled(target == letter)
                            .help(target == letter ? "Current letter" : "Move to " + target)
                            .accessibilityAddTraits(target == letter ? .isSelected : [])
                    }
                }
                HStack(spacing: 7) {
                    kind("Vocal", true, cue)
                    kind("Instrumental", false, cue)
                    Button("Auto") { finish { deck.setHotColor(letter, nil) } }.disabled(!deck.colored(letter))
                        .help("Back to the automatic color")
                }
                CueSwatches(list: CueSwatch.hot, shown: cue.shade, columns: 7) { code in finish { deck.setHotColor(letter, code) } }
                LoopRows(deck: deck, home: .pad(letter))
            }
            HStack(spacing: 7) {
                Button(deck.loopRange == nil ? "Set here" : "Save loop") { finish { deck.setHere(letter) } }
                    .help(cue == nil ? "Add this hot cue at the playhead" : "Within half a beat it corrects the beatgrid and every cue follows. Further away it moves this hot cue")
                if cue != nil { Button("Clear") { finish { deck.clear(letter) } }.help("Clear this hot cue") }
                Spacer(minLength: 0)
                Button("Undo") { finish { deck.undo() } }.disabled(!deck.canUndo).help("Undo the last cue or grid edit")
            }
        }
        .deckPanel(304)
    }
    private func kind(_ name: String, _ pink: Bool, _ cue: StudioGrid.Cue) -> some View {
        let on = cue.rgb == nil && cue.pink == pink
        return Button { if !on { finish { deck.setVocal(letter, pink) } } } label: {
            Text(name).foregroundStyle(on ? StudioInk.ink : StudioInk.second).frame(maxWidth: .infinity)
        }
        .buttonStyle(PanelButton(inset: 0, edge: on ? Color(cgColor: cue.ink) : StudioInk.edge, line: on ? 1.5 : 1))
        .accessibilityAddTraits(on ? .isSelected : [])
    }
    private func finish(_ edit: () -> Void) {
        deck.editingPad = nil
        edit()
    }
}

struct PanelStepper: View {
    let title, value: String
    let help: (less: String, more: String)
    let limits: (less: Bool, more: Bool)
    let less, more: () -> Void
    init(_ title: String, _ value: String, _ help: (less: String, more: String), limits: (less: Bool, more: Bool) = (false, false), _ less: @escaping () -> Void, _ more: @escaping () -> Void) {
        (self.title, self.value, self.help, self.limits, self.less, self.more) = (title, value, help, limits, less, more)
    }
    var body: some View {
        HStack(spacing: 6) {
            Text(title).foregroundStyle(StudioInk.second)
            Spacer()
            PanelStep(icon: "minus", label: help.less, action: less).disabled(limits.less)
            Text(value).monospacedDigit().frame(width: 76)
            PanelStep(icon: "plus", label: help.more, action: more).disabled(limits.more)
        }
    }
}

private struct TempoSection: View {
    @ObservedObject var deck: Deck
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 12) { controls }.disabled(!deck.loaded)
            TempoRangeRow()
            TempoSnapRow()
        }
    }
    @ViewBuilder private var controls: some View {
        HStack {
            Text("Tempo").font(StudioInk.title(16))
            Spacer()
            if deck.synced {
                Label("Linked", systemImage: "link").font(.caption).foregroundStyle(StudioInk.second)
                    .help("Moves the linked decks together").padding(.trailing, 4)
            }
            Button("Reset", action: deck.resetPitch).disabled(deck.rate == 1)
                .help("Restore the original playback speed")
        }
        .frame(height: 30)
        TempoEntry(deck: deck, kind: .playback)
        PanelStepper("Speed", TempoSlider.label(deck.rate), ("Decrease speed", "Increase speed"), { deck.changeRate(-0.001) }, { deck.changeRate(0.001) })
    }
}

private struct TempoRangeRow: View {
    @AppStorage(Deck.tempoRangeKey) private var percent = 10
    var body: some View {
        HStack {
            Text("Range").foregroundStyle(StudioInk.second)
            Spacer(minLength: 16)
            StudioSegments(label: "Tempo range for all decks", values: Deck.tempoRanges.map { Int($0) },
                           value: Binding { Deck.tempoRange(percent) } set: { percent = $0 }, fill: true) { "±\($0)%" }
                .buttonStyle(.plain)
        }
    }
}

private struct TempoSnapRow: View {
    @AppStorage(Deck.tempoSnapKey) private var snap = true
    var body: some View {
        HStack {
            Text("Tempo snap").foregroundStyle(StudioInk.second)
            Spacer()
            Toggle("Tempo snap", isOn: $snap)
                .toggleStyle(.switch).controlSize(.mini).labelsHidden()
        }
        .frame(height: 30).help("The fader stops on whole BPM")
    }
}

private struct PitchEngineRow: View {
    @AppStorage(PitchEngine.key) private var engine = PitchEngine.standard
    var body: some View {
        HStack {
            Text("Pitch engine").foregroundStyle(StudioInk.second)
            Spacer()
            StudioSegments(label: "Pitch engine NU PITCH", values: PitchEngine.allCases, value: $engine) { "\($0.rawValue)" }
                .buttonStyle(.plain)
        }
    }
}

struct TempoPanel: View {
    @ObservedObject var deck: Deck
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TempoSection(deck: deck)
            StudioInk.rule.frame(height: 1)
            Text("NU PITCH").font(StudioInk.title(16)).frame(height: 30)
            PitchEngineRow()
        }
        .deckPanel(288)
        .id(deck.id)
    }
}

struct GridPanel: View {
    @ObservedObject var deck: Deck
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Beatgrid").font(StudioInk.title(16))
            if deck.missingMap {
                Text("The beatgrid could not be read. Sync, beat loops and beat jump are off.").font(.system(size: 12)).foregroundStyle(StudioInk.second)
            } else if deck.varies {
                HStack(alignment: .top, spacing: 7) {
                    Text("The tempo changes during this track. Sync, loops and jumps follow it.").font(.system(size: 12)).foregroundStyle(StudioInk.second)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button("Undo") { deck.undo() }.disabled(!deck.canUndo).help("Undo the last cue edit")
                }
            } else {
                HStack(spacing: 7) {
                    Button("Align beat") { deck.setGrid() }.help("Set the beat at the playhead. The grid and all cues move with it, and a hot cue within 2 beats lands on the playhead")
                    Button("Align bar") { deck.setDownbeat() }.help("Start a bar at the playhead. The grid and all cues move with it, and a hot cue within 2 beats lands on the playhead")
                    Spacer()
                    Button("Undo") { deck.undo() }.disabled(!deck.canUndo).help("Undo the last cue or grid edit")
                }
                PanelStepper("Nudge", "1 ms", ("Move the grid 1 ms earlier", "Move the grid 1 ms later"), { deck.nudgeGrid(-0.001) }, { deck.nudgeGrid(0.001) })
                TempoEntry(deck: deck, kind: .grid)
                HStack(spacing: 7) {
                    Text("Half or double").foregroundStyle(StudioInk.second)
                    Spacer()
                    ForEach([(name: "½×", factor: 0.5), (name: "2×", factor: 2)], id: \.name) { step in
                        Button(step.name) { deck.turnBPM(step.factor) }.disabled(!deck.turns(step.factor))
                            .help(String(format: "%.2f BPM · Cues stay in place", deck.bpm * step.factor))
                            .accessibilityLabel(step.factor < 1 ? "Halve the BPM" : "Double the BPM")
                    }
                }
            }
            StudioInk.rule.frame(height: 1)
            TempoSection(deck: deck)
            StudioInk.rule.frame(height: 1)
            HStack {
                Text("NU PITCH").font(StudioInk.title(16))
                Spacer()
                Button("Reset") { deck.setKey(semitones: 0) }.disabled(deck.keyShift == 0)
                    .help("Restore the original key")
            }
            .frame(height: 30)
            PitchEngineRow()
            PanelStepper("Key shift", deck.keyLabel + (deck.sounding.isEmpty ? "" : " · " + deck.sounding), ("Decrease shift", "Increase shift"),
                    { deck.setKey(semitones: deck.keyShift - 1) }, { deck.setKey(semitones: deck.keyShift + 1) })
            HStack {
                Text("Natural voices").foregroundStyle(StudioInk.second)
                Spacer()
                Toggle("Natural voices", isOn: Binding { deck.formants } set: { deck.setFormants($0) })
                    .toggleStyle(.switch).controlSize(.mini).labelsHidden()
            }
            .frame(height: 30)
            .help("Voices and instruments keep their own character when the key moves")
            if let message = deck.error { Text(message).font(.caption) }
        }
        .deckPanel(288)
        .id(deck.id)
    }
}

private struct TempoEntry: View {
    @ObservedObject var deck: Deck
    let kind: DeckTempo
    @State private var draft: String?
    @State private var invalid = false
    @FocusState private var focused: Bool
    private var label: String { kind == .grid ? "Grid BPM" : "Playback BPM" }
    private var value: Double { kind == .grid ? deck.bpm : deck.tells.bpm }
    private var limits: String {
        let range = kind.range(deck)
        let low = ceil(range.lowerBound * 100 - 1e-8) / 100
        let high = floor(range.upperBound * 100 + 1e-8) / 100
        return String(format: "%.2f–%.2f BPM · Up to 2 decimals", low, high)
    }
    private func discard() {
        draft = nil
        invalid = false
    }
    var body: some View {
        VStack(alignment: .trailing, spacing: 5) {
            HStack(spacing: 6) {
                Text(label).foregroundStyle(StudioInk.second)
                Spacer()
                if kind == .grid {
                    PanelStep(icon: "minus", label: "Decrease grid BPM") { discard(); deck.changeBPM(-0.01) }.disabled(deck.bpm <= 20)
                }
                TextField(label, text: Binding(get: { draft ?? String(format: kind == .grid || deck.tells.exact ? "%.2f" : "%.1f", value) },
                                               set: { draft = $0; invalid = false }))
                    .textFieldStyle(.plain).monospacedDigit().multilineTextAlignment(.center)
                    .frame(width: 76, height: 30)
                    .overlay(Capsule(style:.circular).strokeBorder(focused ? StudioInk.ink : StudioInk.edge).allowsHitTesting(false))
                    .focused($focused).defaultFocus($focused, false)
                    .accessibilityLabel(label)
                    .help(limits + " · Return to apply")
                    .onSubmit {
                        if let draft, !kind.commit(draft, to: deck) {
                            invalid = true
                            return
                        }
                        discard()
                        focused = false
                    }
                    .onExitCommand { discard(); focused = false }
                    .onChange(of: focused) { if !focused { discard() } }
                    .onChange(of: value) { if !focused || deck.tells.exact { discard() } }
                if kind == .grid {
                    PanelStep(icon: "plus", label: "Increase grid BPM") { discard(); deck.changeBPM(0.01) }.disabled(deck.bpm >= 400)
                }
            }
            if invalid { Text(limits).font(.system(size: 12)).foregroundStyle(StudioInk.second) }
        }
    }
}

struct MixerPanel: View {
    @ObservedObject var deck: Deck
    @AppStorage(EQMode.key) private var eqMode = EQMode.standard
    var body: some View {
        VStack(spacing: 10) {
            HStack {
                Text("Deck \(deck.number)").font(StudioInk.title(16))
                Spacer()
                Button("Reset", action: deck.resetMixer)
                    .help("Reset trim, EQ, filter and level on this deck")
            }
            VStack(spacing: 2) {
                row("Trim", $deck.trim, Deck.trimRange, step: 0.5)
                row(eqMode.knobs[0], $deck.eq.high, StudioEQ.range, step: 0.5) { eqMode.stamp($0) + " dB" }
                row(eqMode.knobs[1], $deck.eq.mid, StudioEQ.range, step: 0.5) { eqMode.stamp($0) + " dB" }
                row(eqMode.knobs[2], $deck.eq.low, StudioEQ.range, step: 0.5) { eqMode.stamp($0) + " dB" }
                HStack {
                    Text("Knobs").foregroundStyle(StudioInk.second)
                    Spacer()
                    StudioSegments(label: "EQ mode", values: [.iso, .eq] + EQMode.choices.filter { $0 == .stems }, value: $eqMode, height: 26) { $0.rawValue }
                }
                .padding(.top, 6)
            }
            StudioInk.rule.frame(height: 1)
            VStack(spacing: 2) {
                row("Filter", $deck.filter, -1...1, step: 0.02) {
                    $0 == 0 ? "Off" : String(format: "%@ %.0f%%", $0 < 0 ? "LP" : "HP", abs($0) * 100)
                }
                .resonanceOnRightClick(deck)
                row("Level", $deck.volume, 0...1, step: 0.01, reset: 1) { decibels(Deck.faderDB($0)) + " dB" }
            }
            StudioInk.rule.frame(height: 1)
            HStack(spacing: 7) {
                Text("Crossfader").font(StudioInk.title(16))
                Spacer()
                Button("Center") { deck.setCrossfader(0) }
                    .help("Center the crossfader for all decks").disabled(!deck.crossfaderEnabled)
                Button(deck.crossfaderEnabled ? "Turn off" : "Turn on") {
                    let on = !deck.crossfaderEnabled
                    UserDefaults.standard.set(on, forKey: "studio.crossfader")
                    deck.setCrossfaderEnabled(on)
                }
                .help("When off, every deck plays at its own level")
            }
            HStack(spacing: 12) {
                Text(deck.fourChannels ? "1  3" : "1")
                MixerFader(value: Binding(get: { (deck.crossfader + 1) / 2 }, set: { deck.setCrossfader($0 * 2 - 1) }), horizontal: true, reset: 0.5, label: "Crossfader", stamp: nil,
                           detail: "\(Int(((deck.crossfader + 1) * 50).rounded())) percent right")
                    .frame(height: 30)
                Text(deck.fourChannels ? "2  4" : "2")
            }
            .monospacedDigit().foregroundStyle(StudioInk.second.opacity(deck.crossfaderEnabled ? 1 : 0.4))
            .disabled(!deck.crossfaderEnabled)
            .curveOnRightClick(deck)
            SoundPanel(deck: deck.number)
        }
        .deckPanel(306)
    }
    private func row(_ title: String, _ value: Binding<Double>, _ range: ClosedRange<Double>, step: Double, reset: Double = 0,
                     label: (Double) -> String = { decibels($0) + " dB" }) -> some View {
        let text = label(value.wrappedValue), low = range.lowerBound, high = range.upperBound
        let place = { (at: Double) in low < 0 ? 0.5 + at / (at < 0 ? -low : high) / 2 : at }
        let read = { (at: Double) in low < 0 ? (at * 2 - 1) * (at < 0.5 ? -low : high) : at }
        return HStack(spacing: 8) {
            Text(title).frame(width: 38, alignment: .leading).foregroundStyle(StudioInk.second)
            MixerFader(value: Binding(get: { place(value.wrappedValue) }, set: { value.wrappedValue = (read($0) / step).rounded() * step }),
                       horizontal: true, reset: place(reset), label: title, stamp: nil, detail: text)
            Button { value.wrappedValue = reset } label: {
                Text(text).font(.system(size: 12).monospacedDigit()).frame(width: 56, alignment: .trailing)
                    .foregroundStyle(value.wrappedValue == reset ? StudioInk.quiet : StudioInk.ink)
            }
            .buttonStyle(PanelButton(inset: 7, edge: .clear)).padding(.trailing, -7)
            .help("Reset " + title.lowercased())
        }
        .frame(height: 30)
    }
}

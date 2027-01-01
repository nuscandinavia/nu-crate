import SwiftUI

enum StudioInk {
    static let ink = Color(white: 0.96)
    static let second = Color(white: 0.75)
    static let quiet = Color(white: 0.59)
    static let edge = Color(white: 0.24)
    static let rule = Color(white: 0.15)
    static let hover = Color.white.opacity(0.12)
    static func title(_ size: CGFloat) -> Font {
        NSFont(name:"MontserratThin-Medium", size: size) != nil
            ? .custom("MontserratThin-Medium", fixedSize: size) : .system(size: size, weight: .semibold)
    }
    static func stamp(_ seconds: Double) -> String {
        let ms = max(0, Int((seconds * 1000).rounded()))
        return clock(ms / 1000) + String(format: ".%03d", ms % 1000)
    }
    static func clock(_ seconds: Int) -> String {
        seconds < 3600 ? String(format: "%d:%02d", seconds / 60, seconds % 60) : String(format: "%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }
}

struct DeckPanel: View {
    static var height: CGFloat { 476 + SoundRows.height }
    let decks: [Deck]
    @Binding var active: Int
    var onTrackDrop: ((String, Int) -> Bool)? = nil
    var onEject: ((Int) -> Void)? = nil
    @AppStorage("studio.showMixer") private var showMixer = true
    private var four: Bool { decks.count > 2 }
    @AppStorage(WaveShape.key) private var shape = WaveShape.standard
    @ObservedObject private var layout = SoundLayout.shared
    @ObservedObject private var room = DeckRoom.shared
    var body: some View {
        let sizes = DeckSizes(decks.count, shape)
        VStack(spacing: 0) {
            LaneStack(decks: decks, active: $active, height: sizes.lane + 1, onTrackDrop: onTrackDrop)
            HStack(spacing: 0) {
                column(0, sizes)
                StudioInk.rule.frame(width: 1)
                if showMixer && (decks.count == 2 || decks.count == 4) {
                    VStack(spacing:0) {
                        CenterMixer(decks:decks,active:$active,fit:sizes.mixer,aside:sizes.aside)
                        SoundRows(decks:decks.map(\.number),rows:sizes.rows).frame(height:sizes.sound)
                    }.frame(width:248)
                    StudioInk.rule.frame(width: 1)
                }
                column(1, sizes)
            }.frame(height:sizes.controls)
        }
        .frame(height: sizes.height)
        .background(Color.black)
        .foregroundStyle(StudioInk.ink)
        .font(.system(size:13, weight:.medium))
        .buttonStyle(.plain)
        .tint(StudioInk.ink)
        .onChange(of: decks.map(ObjectIdentifier.init), initial: true) {
            for d in decks { d.connect(decks) }
        }
    }
    private func column(_ side: Int, _ sizes: DeckSizes) -> some View {
        VStack(spacing: 0) {
            ForEach(decks.filter { ($0.number-1) % 2 == side }, id: \.number) { deck in
                if deck.number > 2 { StudioInk.rule.frame(height: 1) }
                DeckModule(deck: deck, active: $active, compact: four, sizes: sizes, onEject: onEject)
                    .frame(minWidth: 0, maxWidth: .infinity)
                    .frame(height:four ? (sizes.controls - 1) / 2 : sizes.controls)
                    .modifier(DeckDropTarget(number:deck.number,action:onTrackDrop))
            }
        }.frame(minWidth:0,maxWidth:.infinity)
    }
}

struct DeckDropTarget: ViewModifier {
    let number: Int
    let action: ((String, Int) -> Bool)?
    @State private var targeted = false
    @Environment(\.trackMenu) private var lib
    static let prefix = "nu-studio-track:"

    // A single catalog identifier, never a path or a list of tracks. The host
    // checks this identifier against its current snapshot before loading.
    static func identifier(_ payloads:[String]) -> String? {
        guard payloads.count == 1, let text = payloads.first, text.hasPrefix(prefix) else { return nil }
        let parts = text.dropFirst(prefix.count).split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        guard let id = parts.first, parts.count == 1 || UUID(uuidString: String(parts[1])) != nil,
              (1...128).contains(id.utf8.count),
              id.allSatisfy({ $0.isASCII && ($0.isNumber || $0.isLetter || $0 == "-" || $0 == "_") }) else { return nil }
        return String(id)
    }

    func body(content:Content) -> some View {
        content.contentShape(Rectangle())
            .overlay {
                if targeted, action != nil {
                    RoundedRectangle(cornerRadius:6,style:.continuous)
                        .strokeBorder(Color.white.opacity(0.8),lineWidth:1.5)
                        .padding(3).allowsHitTesting(false)
                }
            }
            .dropDestination(for:SongDrop.self) { items,_ in
                let files = SongDrop.files(items)
                if action != nil, !files.isEmpty { return lib?.addFiles(files, to:.deck(number)) ?? false }
                guard let id = Self.identifier(SongDrop.songs(items)) else { return false }
                if DeckGrip.returns(id,to:number) { return true }
                guard action?(id,number) == true else { return false }
                StudioFront.take()
                return true
            } isTargeted: { targeted = $0 && DeckGrip.lifted?.deck != number }
    }
}

private struct LaneStack: View {
    let decks: [Deck]
    @Binding var active: Int
    let height: CGFloat
    let onTrackDrop: ((String, Int) -> Bool)?
    @StateObject private var bonds = LaneBonds()
    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(decks.enumerated()), id: \.element.number) { row, deck in
                let below = bonds.tie(row)
                StudioLane(deck: deck, above: bonds.tie(row - 1), below: below, active: $active)
                    .frame(height: height)
                    .overlay(alignment: .bottom) {
                        StudioInk.rule.frame(height: 1).opacity(below == nil ? 1 : 0).allowsHitTesting(false)
                            .animation(.easeOut(duration: 0.18), value: below == nil)
                    }
                    .modifier(DeckDropTarget(number:deck.number,action:onTrackDrop))
            }
        }
        .overlay(alignment: .topLeading) {
            ForEach(Array(zip(decks, decks.dropFirst()).enumerated()), id: \.offset) { row, pair in
                LaneLock(link: bonds.links.indices.contains(row) ? bonds.links[row] : .none, pair: "Decks \(pair.0.number) and \(pair.1.number)", height: height - 20)
                    .offset(y: (CGFloat(row) + 0.5) * height + 10)
            }
        }
        .onChange(of: decks.map(ObjectIdentifier.init), initial: true) { bonds.follow(decks) }
    }
}

private struct LaneLock: View {
    let link: LaneLink
    let pair: String
    let height: CGFloat
    var body: some View {
        let on = link.holds
        VStack(spacing: 4) {
            line(on)
            Image(systemName: on ? "lock.fill" : "lock.open.fill").font(.system(size: 9, weight: .semibold))
                .foregroundStyle(on ? StudioInk.ink : StudioInk.quiet)
                .frame(width: 20, height: 12).background(.black)
            line(on)
        }
        .frame(width: 20, height: height)
        .opacity(link == .none ? 0 : 1)
        .animation(.easeOut(duration: 0.18), value: on)
        .animation(.easeOut(duration: 0.18), value: link == .none)
        .allowsHitTesting(false)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(pair).accessibilityValue(on ? "Beats locked" : "Sync on, beats not locked")
        .accessibilityHidden(link == .none)
    }
    private func line(_ on: Bool) -> some View {
        StudioInk.quiet.frame(width: 1).frame(maxHeight: .infinity).opacity(on ? 1 : 0)
    }
}

private struct StudioLane: View {
    @ObservedObject var deck: Deck
    let above, below: LaneTie?
    @Binding var active: Int
    var body: some View {
        ZStack {
            if deck.loaded {
                WaveSurface(session: deck, revision: deck.revision, span: deck.span, overview: false, above: above, below: below) {
                    active = deck.number
                }
                if !deck.waveReady {
                    Text(deck.error ?? "Reading audio…").font(.system(size:12)).foregroundStyle(StudioInk.quiet)
                        .padding(.trailing,8).background(.black)
                        .frame(maxWidth:.infinity,alignment:.leading).allowsHitTesting(false)
                }
            } else {
                StudioInk.rule.frame(height: 1)
            }
        }
        .padding(.horizontal, 20)
        .frame(maxHeight:.infinity)
        .overlay(alignment: .leading) {
            Text("\(deck.number)")
                .font(.system(size: 11, weight: .medium).monospacedDigit())
                .foregroundStyle(deck.number == active ? StudioInk.ink : StudioInk.quiet)
                .frame(width: 20)
                .allowsHitTesting(false)
        }
        .overlay { EndSpot(deck: deck) }
        .clipped()
    }
}

private struct StudioTime: View {
    let clock: StudioClock
    let duration: Double
    let compact: Bool
    let hint: String
    let slip: SlipMark
    let openMemories: () -> Void
    @State private var elapsed = false
    @State private var shapes = 0
    private func tenths(_ clock: Int) -> Int { elapsed ? clock : max(0, Int(duration*10) - clock) }
    private func text(_ clock: Int) -> String {
        let tenths = tenths(clock)
        return (elapsed ? "" : "−") + StudioInk.clock(tenths/10) + ".\(tenths%10)"
    }
    var body: some View {
        let _ = shapes, help = elapsed ? "Show remaining time" : "Show elapsed time"
        VStack(alignment:.trailing,spacing:0) {
            HStack(spacing:compact ? 5 : 7) {
                slip.equatable().background(DeckGrip.Stop())
                Button {
                    elapsed.toggle()
                } label: {
                    Readout(size:compact ? 12 : 13,ink:StudioInk.second,text:text(clock.tenths),feed:clock.$tenths.map(text).eraseToAnyPublisher()) { shapes += 1 }
                        .offset(y:compact ? 1.5 : 2)
                        .frame(height:compact ? 17 : 24).contentShape(Rectangle())
                }
                .help(help)
                .accessibilityHidden(true)
                .overlay(Spoken(label:elapsed ? "Elapsed time" : "Remaining time",help:help,value:{
                    let tenths = tenths(clock.tenths)
                    return (tenths < 36_000 ? "" : "\(tenths/36_000) hours ") + "\(tenths/600%60) minutes \(tenths/10%60) seconds"
                }) { elapsed.toggle() }.allowsHitTesting(false))
            }
            MemoryButton(clock:clock,compact:compact,hint:hint,open:openMemories).equatable()
        }
        .frame(minWidth:compact ? 52 : 58,alignment:.trailing)
        .fixedSize()
    }
}

private struct MemoryButton: View, Equatable {
    let clock: StudioClock
    let compact: Bool
    let hint: String
    let open: () -> Void
    @State private var hovering = false
    @State private var shapes = 0
    nonisolated static func == (a: Self, b: Self) -> Bool { a.clock === b.clock && a.compact == b.compact }
    private static func text(_ next: MemoryCountdown?) -> String { next.map { "\($0.bars) · \($0.remainder)" } ?? "—" }
    private static func spoken(_ next: MemoryCountdown?) -> String {
        next.map { "\($0.bars) bars and \($0.remainder) beats to the cue at \(StudioInk.stamp($0.at))" } ?? "No cue ahead"
    }
    var body: some View {
        let _ = shapes, next = clock.countdown, ends = next == nil
        let help = (ends ? "No memory cue ahead" : "Bars and beats to the next memory cue") + " · Click for all of them" + hint
        Button(action:open) {
            HStack(spacing:5) {
                MemoryMark.icon(compact ? 8 : 9)
                Readout(size:compact ? 11.5 : 12.5,ink:ends ? StudioInk.quiet : StudioInk.ink,text:Self.text(next),
                        feed:clock.$countdown.map(Self.text).eraseToAnyPublisher()) { shapes += 1 }
            }
            .foregroundStyle(ends ? StudioInk.quiet : StudioInk.ink)
            .padding(.horizontal,5).frame(minWidth:30).frame(height:compact ? 16 : 20)
            .background(RoundedRectangle(cornerRadius:5,style:.continuous).fill(hovering ? StudioInk.hover : .clear))
            .contentShape(Rectangle())
        }
        .accessibilityHidden(true)
        .overlay(Spoken(label:"Memory cues",help:help,value:{ Self.spoken(clock.countdown) },press:open).allowsHitTesting(false))
        .padding(.horizontal,-5)
        .onHover { hovering = $0 }
        .help(help)
    }
}

private struct DeckModule: View {
    @ObservedObject var deck: Deck
    @AppStorage("studio.ghostCues") private var ghostCues = true
    @AppStorage("studio.showMixer") private var showMixer = true
    @ObservedObject private var service = Stems.shared
    @AppStorage(CueKernel.notation) private var camelot = true
    @Binding var active: Int
    let compact: Bool
    let sizes: DeckSizes
    var onEject: ((Int) -> Void)?
    @State private var volumePanel = false
    private var height: CGFloat { compact ? 28 : 38 }
    private var strip: CGFloat { service.on ? sizes.stems : sizes.strip }
    private var selected: Bool { active == deck.number }
    private var leads: Bool { deck.isMaster && deck.syncState != .off }
    private func activate() { active = deck.number }
    @ObservedObject private var keyboard = KeyboardPlans.shared
    private func hint(_ command: String) -> String { keyboard.hint(command, deck.number) }

    var body: some View {
        GeometryReader { geo in
            let narrow = geo.size.width < 575
            HStack(spacing:compact ? 8 : 10) {
                if !deck.number.isMultiple(of:2) { tempoSlider }
                content(narrow:narrow, tight:compact && geo.size.width < 690, short:compact && geo.size.width < 530)
                if deck.number.isMultiple(of:2) { tempoSlider }
            }
            .padding(.horizontal, narrow ? 10 : 14)
            .frame(width:geo.size.width,height:geo.size.height)
        }
        .contentShape(Rectangle())
        .simultaneousGesture(TapGesture().onEnded { activate() })
    }
    private var tempoSlider: some View {
        TempoSlider(deck:deck,rate:deck.rate,bpm:deck.gridded && !deck.varies ? deck.bpm : 0,loaded:deck.loaded,synced:deck.synced,activate:activate).equatable().frame(height:sizes.slider)
    }

    private func content(narrow: Bool, tight: Bool, short: Bool) -> some View {
        VStack(spacing: compact ? 5 : 12) {
            header(narrow: narrow, tight: tight, short: short).frame(height: compact ? 33 : 44)
            if deck.loaded {
                WaveSurface(session: deck, revision: deck.revision, span: deck.span, overview: true,
                            ghosts: ghostCues, activate: activate)
                    .frame(maxWidth:.infinity).frame(height:strip).clipped()
                    .overlay { EndSpot(deck: deck, strip: true) }
            } else {
                StudioInk.rule.frame(height: 1).frame(height:strip)
            }
            if service.on {
                StemRow(stems:deck.stems,number:deck.number,compact:compact,activate:activate).disabled(!deck.loaded).opacity(deck.loaded ? 1 : 0.5)
            }
            if !compact {
                HStack(spacing:narrow ? 5 : 8) {
                    toggles(tight:narrow)
                    Spacer(minLength:0)
                    if !showMixer { mixer }
                    loop
                }
                .frame(height:32)
                .disabled(!deck.loaded)
            }
            HStack(spacing: compact && narrow ? 5 : 7) {
                Button {
                    activate()
                    deck.playPause()
                } label: {
                    Image(systemName: deck.sounds ? "pause.fill" : "play.fill")
                        .font(.system(size: 13, weight:.semibold))
                        .frame(width:compact && narrow ? 36 : (compact ? 46 : 56),height:height)
                        .foregroundStyle(.black).background(Capsule(style:.circular).fill(StudioInk.ink))
                        .contentShape([.interaction,.focusEffect],Capsule(style:.circular))
                }.help((deck.sounds ? "Pause" : "Play") + hint("play"))
                    .accessibilityLabel(deck.sounds ? "Pause" : "Play")
                Button {
                    activate()
                    deck.cueDown()
                    deck.cueUp()
                } label: {
                    Text("Cue").frame(width:compact && narrow ? 38 : (compact ? 48 : 56),height:height)
                        .modifier(DeckHover(shape:Capsule(style:.circular)))
                        .overlay(Capsule(style:.circular).strokeBorder(deck.held == "Cue" ? StudioInk.ink : StudioInk.edge))
                }
                .overlay(GateTarget(down:{ activate(); deck.cueDown() }, up:deck.cueUp, menu:nil))
                .help("Hold to preview · Play to continue" + hint("cue"))
                if !compact || !narrow { StudioInk.rule.frame(width:1,height:20).padding(.horizontal,2) }
                if deck.showPads {
                    let cues = deck.grid.cues
                    ForEach(Deck.letters, id:\.self) { letter in
                        HotPad(deck:deck,letter:letter,cue:cues.first { $0.slot == letter },loop:deck.padLoop(letter),pressed:deck.held == letter || deck.silent.pad == letter,waiting:deck.queued == letter,
                               open:deck.editingPad == letter && !deck.teaching,flash:deck.flashes[letter] ?? 0,height:height,hint:padKey(letter),activate:activate).equatable()
                    }
                } else {
                    Spacer(minLength:0)
                }
                if compact {
                    if !showMixer { mixer }
                    loop
                }
            }.frame(height:height)
            .disabled(!deck.loaded)
        }
    }

    private func header(narrow: Bool, tight: Bool, short: Bool) -> some View {
        HStack(spacing: short ? 7 : narrow ? 9 : 12) {
            let loaded = onEject != nil && !deck.id.isEmpty
            let ejects = loaded && deck.canUnload
            Button {
                activate()
                if loaded { onEject?(deck.number) }
            } label: {
                DeckCover(number:deck.number,selected:selected,side:compact ? 33 : 44,
                          path:deck.path,artwork:deck.artwork,override:deck.artOverride,ejects:ejects)
            }
            .help(ejects ? "Eject" : loaded ? deck.pauseToEject : "Select deck \(deck.number)")
            .accessibilityLabel(ejects ? "Eject deck \(deck.number)" : loaded ? deck.pauseToEject : "Deck \(deck.number)")
            .accessibilityAddTraits(selected ? .isSelected : [])
            VStack(alignment:.leading, spacing:0) {
                Group {
                    if deck.loaded { Text(deck.title) } else { Text("Load track") }
                }
                .font(StudioInk.title(compact ? 14 : 17)).frame(height:compact ? 17 : 24)
                credit
                    .font(.system(size:compact ? 11.5 : 13))
                    .foregroundStyle(deck.error == nil ? StudioInk.quiet : StudioInk.ink)
                    .frame(height:compact ? 16 : 20)
                    .help(deck.error ?? "")
            }.frame(minWidth:20,maxWidth:.infinity,alignment:.leading).modifier(DeckTrackMenu(id:deck.id,number:deck.number))
            if compact {
                HStack(spacing:narrow ? tight ? 3 : 6 : tight ? 5 : 6) {
                    toggles(tight:tight)
                }.disabled(!deck.loaded).background(DeckGrip.Stop())
            }
            if deck.loaded {
                StudioTime(clock:deck.clock, duration:deck.duration, compact:compact, hint:hint("memory.show"), slip:slip) {
                    activate()
                    deck.showMemory.toggle()
                }
                .popover(isPresented:$deck.showMemory,arrowEdge:.bottom) { MemoryPanel(deck:deck).onExitCommand { deck.showMemory=false } }
                tempo(tight:short)
            }
        }.lineLimit(1).modifier(DeckGrip(id:deck.id,number:deck.number))
    }
    private func tempo(tight: Bool) -> some View {
        let width: CGFloat = tight ? 54 : compact ? 65 : 72
        return VStack(alignment:.trailing,spacing:0) {
            gridButton {
                Text(deck.gridded ? shownTempo : "–")
                    .font(.system(size:compact ? 15 : 19,weight:.semibold).monospacedDigit())
                    .frame(minWidth:width,alignment:.trailing).frame(height:compact ? 17 : 24)
            }
            .accessibilityLabel("Tempo and key")
            .accessibilityValue(spokenTempo)
            HStack(spacing:0) {
                KeyLight(fit:deck.keyFit,hint:hint("key.sync"),compact:compact) {
                    activate()
                    deck.toggleKeySync()
                }
                .equatable().background(DeckGrip.Stop())
                gridButton { keyLine(tight:tight) }.accessibilityHidden(true)
            }
        }
        .fixedSize()
        .popover(isPresented:$deck.showGrid) { GridPanel(deck:deck).studioFocusBoundary { deck.showGrid=false } }
    }
    private func keyLine(tight: Bool) -> some View {
        HStack(spacing:compact ? 5 : 7) {
            Text(CueKernel.label(deck.key,shift:deck.semitones,camelot:camelot)).foregroundStyle(StudioInk.ink)
            if deck.keyShift != 0 { Text(deck.keyLabel).foregroundStyle(StudioInk.second) }
            if !tight || deck.rate != 1 { Text(TempoSlider.label(deck.rate)).foregroundStyle(deck.rate == 1 ? StudioInk.quiet : StudioInk.second) }
        }
        .font(.system(size:compact ? 11.5 : 12.5,weight:.medium).monospacedDigit())
        .frame(height:compact ? 16 : 20)
    }
    private var shownTempo: String {
        let told = deck.tells
        return String(format:told.exact ? "%.2f" : "%.1f",told.bpm)
    }
    @ViewBuilder private var credit: some View {
        let name = Text(deck.error ?? (deck.loaded ? deck.artist : "Select a track in the library"))
        if deck.error == nil, deck.missingMap {
            Text("Beatgrid unavailable")
        } else if deck.error == nil, deck.varies {
            ViewThatFits(in:.horizontal) {
                HStack(spacing:0) {
                    if !deck.artist.isEmpty { name.layoutPriority(-1).frame(minWidth:0,idealWidth:36,alignment:.leading) }
                    Text((deck.artist.isEmpty ? "" : " · ") + "Tempo changes").fixedSize()
                }
                name
            }
        } else { name }
    }
    private var spokenTempo: String {
        let key = deck.key.isEmpty ? "" : ", key " + deck.sounding, shift = deck.keyShift == 0 ? "" : ", shifted " + deck.keyLabel
        return (deck.gridded ? shownTempo + " BPM, " : "No BPM, ") + (deck.varies ? "tempo changes, " : "") + TempoSlider.label(deck.rate) + key + shift
    }
    private func gridButton(@ViewBuilder _ label: () -> some View) -> some View {
        let face = label()
        return Button {
            activate()
            deck.showGrid.toggle()
        } label: { face.contentShape(Rectangle()) }
        .help("Beatgrid, tempo and key" + hint("grid.show"))
    }
    private var slip: SlipMark {
        SlipMark(on:deck.silent.on,hint:hint("slip"),compact:compact) {
            activate()
            deck.toggleSlip()
        }
    }
    @ViewBuilder private func toggles(tight: Bool) -> some View {
        syncControl(tight:tight)
        DeckToggle(label:"Master",icon:compact && tight ? "crown.fill" : nil,on:deck.isMaster,
                   value:!deck.isMaster ? "Off" : leads ? "On, linked decks follow" : "On",
                   help:(!deck.isMaster ? "Lead the tempo from this deck" : leads ? "This deck leads the tempo · Linked decks follow it" : "This deck leads the tempo") + hint("master"),
                   weight:.role,compact:compact,tight:tight) {
            activate()
            deck.setMaster()
        }
        .equatable()
        .padding(.trailing,tight ? compact ? 0 : 3 : compact ? 3 : 6)
        DeckToggle(label:"Q",name:"Quantize",on:deck.quantize,
                   help:deck.quantize ? "Quantize on · Cues, loops and jumps keep the beat" : "Quantize off · Cues, loops and jumps start the moment you press",
                   weight:.setting,compact:compact,tight:tight) {
            activate()
            deck.toggleQuantize()
        }
        .equatable()
        DeckToggle(label:"MT",name:"Master tempo",on:deck.keyLock,
                   help:(deck.keyLock ? "Master tempo on · The key stays when the tempo changes" : "Master tempo off · The key follows the tempo") + hint("keylock"),
                   weight:.setting,compact:compact,tight:tight) {
            activate()
            deck.toggleKeyLock()
        }
        .equatable()
    }
    private var loop: some View {
        LoopBox(deck:deck,beats:deck.loopBeats,size:deck.loopSize,active:deck.loopRange != nil,compact:compact,
                keys:[hint("loop.half"),keyboard.mark("loop",deck.number).isEmpty ? hint("loop.new") : hint("loop"),hint("loop.double")],activate:activate).equatable().padding(.trailing,compact ? -6 : -8)
    }
    private var mixer: some View {
        Button {
            activate()
            volumePanel.toggle()
        } label: {
            Image(systemName:deck.volume == 0 ? "speaker.slash" : "speaker.wave.2").font(.system(size:compact ? 13 : 15,weight:.medium))
                .frame(width:compact ? 26 : 34,height:compact ? 25 : 32)
                .foregroundStyle(volumePanel ? StudioInk.ink : StudioInk.second)
                .background(RoundedRectangle(cornerRadius:5,style:.continuous).fill(volumePanel ? StudioInk.edge : .clear))
                .contentShape(Rectangle())
        }
        .help("Level, EQ, filter and crossfader").accessibilityLabel("Mixer")
        .popover(isPresented:$volumePanel) { MixerPanel(deck: deck).onExitCommand { volumePanel=false } }
    }
    private func syncControl(tight: Bool) -> some View {
        DeckToggle(label:"Sync",on:deck.syncOn,
                   value:deck.synced ? deck.syncState.summary : deck.syncOn ? "On" : deck.apart ? "Off, tempos more than 20% apart" : "Off",
                   help:deck.synced ? deck.syncState.summary + " · Release the link"
                       : deck.syncOn ? "On · The next track follows the leading deck"
                       : deck.apart ? "Tempos are more than 20% apart · Press to match anyway"
                       : deck.isMaster ? "Follow another deck instead of leading" : "Match this deck to the leading deck",
                   weight:.role,compact:compact,tight:tight) {
            activate()
            deck.toggleSync()
        }
        .equatable()
    }
    private func padKey(_ letter: String) -> String {
        hint("hotcue." + letter.lowercased())
    }
}

private struct DeckHover<Edge: Shape>: ViewModifier {
    let shape: Edge
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false
    func body(content: Content) -> some View {
        content.background(shape.fill(hovering && enabled ? StudioInk.hover : .clear))
            .contentShape(.focusEffect,shape).onHover { hovering = $0 }
    }
}

private struct HotPad: View, Equatable {
    let deck: Deck
    let letter: String
    let cue: StudioGrid.Cue?
    let loop: PadLoop?
    let pressed, waiting, open: Bool
    let flash: Int
    let height: CGFloat
    let hint: String
    let activate: () -> Void
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.deck === b.deck && a.letter == b.letter && a.cue == b.cue && a.loop == b.loop && a.pressed == b.pressed && a.waiting == b.waiting && a.open == b.open && a.flash == b.flash && a.height == b.height && a.hint == b.hint
    }
    var body: some View {
        let color = cue.map { Color(cgColor:$0.ink) } ?? StudioInk.edge
        let menu = Binding(get:{ deck.editingPad == letter && !deck.teaching },set:{ if !deck.teaching { deck.editingPad = $0 ? letter : nil } })
        let lit = pressed || loop?.running == true
        Button {
            activate()
            deck.trigger(letter)
            deck.release(letter)
        } label: {
            PadFace(letter:letter,loop:loop)
                .frame(minWidth:19,maxWidth:.infinity).frame(height:height)
                .foregroundStyle(lit ? Color.black : cue == nil ? StudioInk.quiet : StudioInk.ink)
                .background(RoundedRectangle(cornerRadius:5).fill(lit ? (cue == nil ? StudioInk.quiet : color) : waiting ? color.opacity(0.4) : .clear))
                .background(PadFlash(turn:flash,color:color))
                .modifier(DeckHover(shape:RoundedRectangle(cornerRadius:5)))
                .overlay(RoundedRectangle(cornerRadius:5).strokeBorder(color,lineWidth:cue == nil ? 1 : 1.5))
        }
        .overlay(GateTarget(down:{ activate(); deck.trigger(letter) }, up:{ deck.release(letter) },
                            menu:{ activate(); deck.edit(pad:letter) }))
        .help(cue.map { StudioInk.stamp($0.at) + " · Right-click to edit" + hint } ?? "Set hot cue " + letter + hint)
        .accessibilityLabel("Hot cue " + letter)
        .accessibilityValue(cue.map { StudioInk.stamp($0.at) + (loop.map { ", " + $0.spoken } ?? "") } ?? "Empty")
        .accessibilityAction(named:"Edit hot cue") { deck.edit(pad:letter) }
        .popover(isPresented:menu,arrowEdge:.bottom) { HotCuePanel(deck:deck,letter:letter).onExitCommand { deck.editingPad=nil } }
    }
}

private struct PadFlash: View {
    let turn: Int
    let color: Color
    var body: some View {
        RoundedRectangle(cornerRadius:5).fill(color)
            .keyframeAnimator(initialValue:0.0,trigger:turn) { $0.opacity($1) } keyframes: { _ in
                LinearKeyframe(0.7,duration:0.08)
                LinearKeyframe(0.7,duration:0.12)
                CubicKeyframe(0,duration:0.7)
            }
    }
}

// Deliver the physical press before a SwiftUI click completes. A right click never
// starts playback. NSView also owns the mouse-up outside the original rectangle.
private struct GateTarget: NSViewRepresentable {
    let down: () -> Void
    let up: () -> Void
    let menu: (() -> Void)?
    final class Pad: NSView {
        var actions: GateTarget?
        private var release: (() -> Void)?
        override var mouseDownCanMoveWindow: Bool { false }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(nil)
            if event.modifierFlags.contains(.control) {
                actions?.menu?()
                return
            }
            release = actions?.up
            actions?.down()
        }
        override func mouseUp(with event: NSEvent) { cancel() }
        override func rightMouseDown(with event: NSEvent) {
            window?.makeFirstResponder(nil)
            actions?.menu?()
        }
        func cancel() {
            let action = release
            release = nil
            action?()
        }
    }
    func makeNSView(context: Context) -> Pad { Pad() }
    func updateNSView(_ view: Pad, context: Context) { view.actions = self }
    static func dismantleNSView(_ view: Pad, coordinator: ()) { view.cancel(); view.actions = nil }
}

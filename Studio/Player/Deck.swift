import AVFoundation
import AppKit
import Combine
import os

@_silgen_name("nu_mix_can_unload") private func mixCanUnload(_ playing: Bool, _ cueHeld: Bool) -> Bool

/// A pitch change belongs to this transport. Only an explicit grid edit
/// invokes the planner and adds a journal entry.
enum DeckTempo {
    case grid, playback

    static func parse(_ input: String) -> Double? {
        let text = input.trimmingCharacters(in:.whitespacesAndNewlines)
            .replacingOccurrences(of:",", with:".")
        let parts = text.split(separator:".", omittingEmptySubsequences:false)
        guard (1...2).contains(parts.count), (1...3).contains(parts[0].count),
              parts.count == 1 || (1...2).contains(parts[1].count),
              parts.allSatisfy({ $0.utf8.allSatisfy { (48...57).contains($0) } }) else { return nil }
        return Double(text)
    }

    @MainActor func range(_ deck: Deck) -> ClosedRange<Double> {
        switch self {
        case .grid: return 20...400
        case .playback: return (deck.reads * 0.5)...(deck.reads * 2)
        }
    }

    @MainActor func commit(_ input: String, to deck: Deck) -> Bool {
        guard deck.loaded, let bpm = Self.parse(input), range(deck).contains(bpm) else { return false }
        switch self {
        case .grid:
            if bpm != deck.bpm || !deck.gridded { deck.changeBPM(bpm - deck.bpm) }
        case .playback:
            deck.setTempo(bpm / deck.reads)
        }
        return true
    }
}

private extension CuePlan {
    func matches(_ other: CuePlan) -> Bool {
        func near(_ a: [Double], _ b: [Double]) -> Bool {
            a.count == b.count && zip(a.sorted(), b.sorted()).allSatisfy { abs($0 - $1) < 0.0001 }
        }
        return bpm == other.bpm && near([first], [other.first]) && near(memory, other.memory)
            && near(pinkMemory, other.pinkMemory) && Set(pinkHot) == Set(other.pinkHot) && hot.count == other.hot.count
            && hot.allSatisfy { slot, t in other.hot[slot].map { abs($0 - t) < 0.0001 } == true }
    }
}

@MainActor final class EditOrder {
    private var number = 0
    private var forward = [() -> Bool]()
    private var replaying = false

    func record() -> Int {
        if !replaying { discardRedo() }
        number += 1
        return number
    }
    func undone(_ again: @escaping () -> Bool) { forward.append(again) }
    func discardRedo() { forward.removeAll() }
    func undoOther(_ apply: @autoclosure () -> Bool) -> Bool {
        let was = forward.count
        guard apply() else { return false }
        if forward.count == was { discardRedo() }
        return true
    }
    func redo() {
        guard let again = forward.popLast() else { return }
        replaying = true
        defer { replaying = false }
        if !again() { forward.append(again) }
    }
}

@MainActor final class Deck: ObservableObject {
    let number: Int
    private(set) var id = "", uuid = "", title = "", artist = "", key = "", genre = "", path = ""
    var recording: (String, String, String) { (id, uuid, path) }
    private(set) var artwork: String?, artOverride: String?
    private(set) var duration = 0.0, bpm = 120.0, first = 0.0
    private(set) var gridded = true
    private(set) var missingMap = false
    private(set) var tempo: TempoMap?
    @Published private(set) var pace = 0.0
    var reads: Double { tempo == nil ? bpm : pace }
    private var even: (bpm: Double, first: Double, map: TempoMap?)?
    private(set) var hot: [String: Double] = [:], memory: [Double] = []
    private(set) var pinkHot: [String] = [], pinkMemory: [Double] = []
    private(set) var vocals: [[Double]] = []
    private var tints: [StudioGrid.Cue] = []
    private(set) var colors = CueColors()
    private(set) var loops = CueLoops() { didSet { player?.setActive(loops.active?.range) } }
    private(set) var loopHome: LoopHome?
    private(set) var protected = false
    var beyond: String?
    var guarded: Bool { protected || !loops.isEmpty || tempo != nil || missingMap }
    private var free = false
    private var usualBeats: Double?
    let handLoop = HandLoop()
    private var offbeat = false
    private(set) var lastLoop: (home: LoopHome?, mark: CueLoops.Mark)?
    private var returns = false
    var onEdit: ((Deck, String) -> Void)?
    var grid: StudioGrid {
        func cue(_ slot: String, _ at: Double, _ pink: Bool) -> StudioGrid.Cue {
            if let code = slot == "M" ? colors.memory(at) : colors.hot[slot] {
                return StudioGrid.Cue(slot: slot, at: at, pink: pink, rgb: CueSwatch.rgb(slot == "M", code))
            }
            let tint = tints.isEmpty || pink || colorLocks[slot] != nil ? nil : tints.first { $0.slot == slot && $0.at == at }
            return StudioGrid.Cue(slot: slot, at: at, pink: pink, rgb: tint?.rgb)
        }
        let hotCues = hot.map { cue($0.key, $0.value, pinkHot.contains($0.key)) }
        let memoryCues = memory.map { cue("M", $0, pinkMemory.contains($0)) }
        let cues = hotCues + memoryCues
        return StudioGrid(bpm: bpm, origin: first, cues: cues, loops: loops.spans(cues), tempo: tempo, missingMap: missingMap)
    }
    let clock = StudioClock()
    private(set) lazy var stems = StemDeck(self)
    let cueTimes = CurrentValueSubject<Double, Never>(0)
    var position: Double { clock.time }
    var beat: Double { 60 / bpm }
    var span: Double { 36 * beat * (master.map { ratio * MixKernel.density($0.bpm) } ?? MixKernel.density(bpm)) / pow(2, zoomLevel) }
    var loaded: Bool { !id.isEmpty && duration > 0 }
    private(set) var bands = WaveBands()
    private var request: DispatchWorkItem?
    private var halted = OSAllocatedUnfairLock(initialState: false)
    @Published private(set) var revision = 0
    @Published private(set) var waveReady = false
    @Published private(set) var playing = false
    @Published private(set) var held: String?
    @Published var silent = SilentSong()
    @Published var reversal = Reversal.off
    @Published var keySynced = false
    @Published var keyFit = KeyFit.unknown
    let zooms = PassthroughSubject<Void, Never>()
    private(set) var zoomLevel = 1.0 { didSet { zooms.send() } }
    @Published private(set) var rate = 1.0
    @Published private(set) var keyLock = true
    @Published private(set) var keyShift = 0.0
    @Published private(set) var formants = true
    static let keyRange = -12.0...12.0
    @Published private(set) var isMaster = false
    @Published private(set) var synced = false
    @Published private(set) var syncState: StudioLock = .off
    @Published var autoSync = true
    private(set) var apart = false
    private var ungridded = false
    private var timed = 120.0
    var pending: Double? { didSet { hurry() } }
    @Published var queued: String? { didSet { hurry() } }
    private var phase = PhaseMonitor()
    @Published private(set) var loopRange: Range<Double>?
    static let loopSizes = [1.0, 2, 4, 8, 16, 32, 64, 128]
    static let zoomRange = -5.0...15.0
    static let trimRange = -12.0...12.0
    static let tempoRanges = [6.0, 10, 16, 50]
    nonisolated static let tempoRangeKey = "studio.tempoRange"
    static func tempoRange(_ saved: Int) -> Int { tempoRanges.contains(Double(saved)) ? saved : 10 }
    nonisolated static let tempoSnapKey = "studio.tempoSnap"
    static var tempoSnaps: Bool { UserDefaults.standard.object(forKey: tempoSnapKey) as? Bool ?? true }
    @Published private(set) var loopBeats = 16.0
    @Published private(set) var quantize = true
    @Published private(set) var crossfaderEnabled = UserDefaults.standard.object(forKey:"studio.crossfader") as? Bool ?? true
    @Published var trim = 0.0 { didSet { player?.setTrim(trimGain) } }
    private(set) var auto = 0.0
    private var loudness: Loudness?
    private var leveled = 0.0
    @Published var filter = 0.0 { didSet { player?.setFilter(filter) } }
    let inMix = CurrentValueSubject<Bool, Never>(true)
    @Published var volume = 1.0 { didSet { applyFader() } }
    @Published var eq = StudioEQ() { didSet { player?.setEQ(eq); stems.push(quick:false) } }
    @Published private(set) var crossfader = 0.0
    private var curve = CrossCurve.saved
    @Published var error: String?
    @Published var showMemory = false { didSet { if !showMemory { editingMemory = nil } } }
    @Published var editingMemory: Double?
    @Published var showGrid = false
    @Published var showPads = true
    @Published var editingPad: String? { didSet { if editingPad == nil { GridStage.shared.leave(number) } } }
    @Published var teaching = false
    @Published private(set) var flashes = [String: Int]()
    func flash(_ letters: Set<String>) { for letter in letters { flashes[letter, default: 0] += 1 } }
    private weak var master: Deck?
    private var ratio = 1.0
    var finished = false
    private var seeking = (rest:0.0, until:0.0)
    private struct Slide {
        var asked = 0.0, sent = 0.0, hopped = 0.0
        var last = ProcessInfo.processInfo.systemUptime
        var until = Double.infinity
        var held = true
        var base: Double?
    }
    private var slide: Slide? { didSet { hurry() } }
    var hurried: Bool { gripped || coasting || slide != nil || queued != nil || pending != nil || held != nil || auto != wantedAuto || duration - position < 0.3 * rate }
    private func hurry() { if playing, hurried { StudioFrames.shared.hurry() } }
    var shown: Double { position + clock.slip }
    private var group = NSHashTable<Deck>.weakObjects()
    private(set) var player: StudioTransport?
    var reading: MeterReading { player?.reading ?? .init() }
    // Meter frames go straight to the visible strips, never through the
    // deck's ObservableObject (which also owns both waveform views).
    weak var meterView: MixerMeterView? {
        didSet { player?.setMeter(meterView != nil && playing) }
    }
    private var lostFocus: AnyCancellable?
    private var settings: AnyCancellable?
    private var generation = UUID()
    private var locks: [String] = []
    var settled: ((Deck) -> [String])?
    private(set) var followed: [String] = []
    private var colorLocks = [String:Bool]()
    var manualColors:[String:Bool]{colorLocks}
    private struct Edit {
        let layout: CuePlan
        let locks: [String]
        let colorLocks:[String:Bool]
        let colors: CueColors
        let loops: CueLoops
        let gridded: Bool
    }
    var editOrder = EditOrder()
    private var edits: [(order: Int, edit: Edit)] = []
    var undoOrder: Int { edits.last?.order ?? 0 }
    var canUndo: Bool { !edits.isEmpty }

    init(number: Int) {
        self.number = number
        isMaster = number == 1
        settings = NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
            .receive(on: RunLoop.main).sink { [weak self] _ in self?.levelLoudness(); self?.recross() }
        lostFocus = NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)
            .sink { [weak self] _ in self?.releaseHeld(); self?.releasePad(); self?.slipReverse(false) }
    }

    func connect(_ decks: [Deck]) {
        if let lead = group.allObjects.first(where:\.isMaster), !decks.contains(where: { $0 === lead }) {
            let left = decks.filter { $0.master === lead }
            (left.first(where:\.playing) ?? left.first)?.setMaster()
        }
        let previous = group.allObjects
        group = .weakObjects()
        for deck in decks { group.add(deck) }
        if let first = decks.first {
            if first.crossfader != crossfader { crossfader = first.crossfader }
            if first.crossfaderEnabled != crossfaderEnabled { crossfaderEnabled = first.crossfaderEnabled }
        }
        applyFader()
        if let master, !decks.contains(where: { $0 === master }) { breakSync() }
        if isMaster, let other = decks.first(where: { $0.isMaster }), self !== other { isMaster = false }
        if !decks.contains(where: { $0.isMaster }), self === decks.first { isMaster = true }
        for old in previous where !decks.contains(where: { $0 === old }) {
            if old.playing { old.pause() }
            old.breakSync()
            old.group = .weakObjects()
        }
        followKeys()
        if !previous.contains(where: { $0 === self }) { follow() }
    }

    var mates: [Deck] { group.allObjects.filter { $0 !== self }.sorted { $0.number < $1.number } }
    var fourChannels: Bool { group.allObjects.count > 2 }
    var mixGain: Double {
        let side = crossfaderEnabled ? MixKernel.cross(crossfader, right:number.isMultiple(of:2)) : 1
        return MixKernel.gain(Self.faderDB(volume)) * side
    }
    private func applyFader() {
        let gain = mixGain
        player?.setFader(gain)
        if inMix.value != (gain > 0) { inMix.send(gain > 0) }
    }
    private var trimGain: Double {
        MixKernel.gain(min(Self.trimRange.upperBound, max(Self.trimRange.lowerBound, trim)) + auto)
    }
    private var wantedAuto: Double { Loudness.on ? loudness?.gain() ?? 0 : 0 }
    func levelLoudness() {
        guard !playing, auto != wantedAuto else { return }
        auto = wantedAuto
        player?.setTrim(trimGain)
        objectWillChange.send()
    }
    private func glideLoudness() {
        let now = ProcessInfo.processInfo.systemUptime, passed = min(0.1, max(0, now - leveled)), rest = wantedAuto - auto
        leveled = now
        guard rest != 0 else { return }
        auto = abs(rest) < 0.01 ? wantedAuto : auto + max(-passed * 4, min(passed * 4, rest))
        player?.setTrim(trimGain)
        if auto == wantedAuto { objectWillChange.send() }
    }
    private func recross() {
        guard curve != CrossCurve.saved else { return }
        curve = CrossCurve.saved
        applyFader()
    }
    private func mixAll(_ change: (Deck) -> Void) {
        let channels = group.allObjects
        StudioRack.shared.batch {
            for deck in channels.isEmpty ? [self] : channels {
                change(deck)
                deck.applyFader()
            }
        }
    }
    func setCrossfader(_ value: Double) {
        guard value.isFinite else { return }
        let target = min(1, max(-1, value))
        mixAll { if $0.crossfader != target { $0.crossfader = target } }
    }
    func setCrossfaderEnabled(_ on: Bool) {
        mixAll { if $0.crossfaderEnabled != on { $0.crossfaderEnabled = on } }
    }
    func resetMixer() {
        eq = StudioEQ()
        trim = 0
        filter = 0
        volume = 1
        stems.reset()
    }
    static func faderDB(_ position: Double) -> Double { MixKernel.faderDB(position) }
    func toggleQuantize() { quantize.toggle() }
    func double(from other: Deck) {
        guard other !== self, other.loaded, loaded, other.recording == recording, let source = other.player, let player else { return }
        do { if other.sounds { try player.prepare() } } catch { self.error = "No sound output. Check Settings › Audio"; return }
        pause()
        breakSync()
        if other.master === self { other.setMaster() }
        let leader = other.master ?? other
        if !leader.isMaster { leader.setMaster() }
        if quantize != other.quantize { quantize = other.quantize }
        if keyLock != other.keyLock { keyLock = other.keyLock }
        if keyShift != other.keyShift { keyShift = other.keyShift }
        if keySynced != other.keySynced { keySynced = other.keySynced }
        if formants != other.formants { formants = other.formants }
        rate = other.rate
        loudness = loudness ?? other.loudness
        auto = other.auto
        other.adopt()
        loopBeats = other.loopBeats
        (loopHome, free, usualBeats, lastLoop, returns) = (other.loopHome, other.free, other.usualBeats, other.lastLoop, other.returns)
        forgetHand()
        loopRange = other.loopRange
        offbeat = other.offbeat
        cueTimes.send(other.cueTimes.value)
        let at = other.turned ? other.song : other.current()
        StudioRack.shared.batch {
            player.setTrim(trimGain)
            player.setKeyLock(keyLock)
            player.setKey(keyShift, formants:formants)
            player.setTempo(rate)
            player.setLoop(loopRange, soft: free)
            copySlip(other, player)
            if other.sounds {
                player.mirror(source, to:at)
                player.play()
            } else { player.park(at) }
            stems.mirror(other.stems)
        }
        clock.time = at
        followKeys()
        if autoSync && !missingMap && !leader.missingMap { link(to:leader, ratio:other.scale) }
        queued = other.queued
        if other.sounds { started() } else { restartPhase() }
        turn(like:other)
    }

    func updateArtwork(_ artwork: String?, override: String?) {
        guard artwork != self.artwork || override != artOverride else { return }
        objectWillChange.send()
        self.artwork = artwork
        artOverride = override
    }
    func updateInfo(key:String, genre:String, title:String? = nil, artist:String? = nil) {
        guard key != self.key || genre != self.genre ||
                (title ?? self.title) != self.title || (artist ?? self.artist) != self.artist else { return }
        // Refresh the labels without invalidating the cached waveform tiles.
        objectWillChange.send()
        self.key = key
        self.genre = genre
        if let title { self.title = title }
        if let artist { self.artist = artist }
        followKeys()
    }

    // The browser owns the edit journal and undo for this committed layout.
    // Preserve the playing transport, including its speed and any active loop.
    func become(_ id: String, uuid: String) { self.id = id; self.uuid = uuid }

    func applyBrowserLayout(_ plan: CuePlan, colorLocks: [String:Bool]? = nil, colors: CueColors? = nil, loops: CueLoops? = nil, protected: Bool? = nil) {
        Self.apply(plan, colorLocks:colorLocks, colors:colors, loops:loops, protected:protected, to:[self])
    }

    private func setTempoMap(_ next: TempoMap?, changing: Bool) -> Bool {
        let missing = changing && next == nil
        guard missing != missingMap || next != tempo else { return false }
        missingMap = missing
        tempo = next
        player?.setMap(next)
        hearTempo(fresh:true)
        return true
    }

    static func apply(_ plan: CuePlan, colorLocks: [String:Bool]? = nil, colors: CueColors? = nil, loops: CueLoops? = nil, protected: Bool? = nil,
                      tempo: TempoMap? = nil, changing: Bool? = nil, calm: Bool = false, keep: Bool = false, to decks: [Deck]) {
        let met = calm ? [] : decks.filter { $0.playing && $0.synced && $0.meets }
        let moved = decks.filter { deck in
            let replaced = changing.map { deck.setTempoMap(tempo, changing:$0) } ?? false
            return deck.take(plan, known:!deck.missingMap && (20...400).contains(plan.bpm), colorLocks:colorLocks, colors:colors, loops:loops, protected:protected, keep:keep) || replaced
        }
        if !moved.isEmpty { retime(moved, meeting:met) }
    }

    private func take(_ plan: CuePlan, known: Bool, colorLocks: [String:Bool]?, colors: CueColors?, loops: CueLoops?, protected: Bool?, keep: Bool = false) -> Bool {
        adopt()
        let next = known ? plan.bpm : 120
        let timing = next != bpm || plan.first != first
        install(plan)
        bpm = next
        gridded = known
        if let colorLocks { self.colorLocks = colorLocks }
        self.colors = colors ?? CueColors()
        self.loops = loops ?? CueLoops()
        if let protected { self.protected = protected }
        if !keep { edits.removeAll() }
        clock.setMemories(missingMap ? [] : memory, beat:beat, duration:duration, tempo:tempo)
        player?.pin(cuePoints)
        revision += 1
        return timing
    }

    func load(id: String, uuid: String = "", title: String, artist: String, key: String, genre: String,
              path: String, duration: Double, bpm: Double, first: Double,
              hot: [String: Double], memory: [Double], pinkHot: [String] = [],
              pinkMemory: [Double] = [], vocals: [[Double]] = [], colorLocks:[String:Bool]=[:], colors: CueColors? = nil, loops: CueLoops? = nil, protected: Bool = false,
              artwork: String? = nil, artOverride: String? = nil, tints: [StudioGrid.Cue] = [], analysis: String = "", tempo: TempoMap? = nil, varies: Bool = false) {
        handOver(idle:autoSync)
        pause()
        setSlip(false)
        reversal = .off
        leaveHand()
        request?.cancel()
        halted.withLock { $0 = true }
        generation = UUID()
        editingPad = nil
        showGrid = false
        breakSync()
        for other in followers { other.breakSync() }
        rate = 1
        keyShift = 0
        forgetHand()
        offbeat = false
        loopRange = nil
        if let usualBeats { loopBeats = usualBeats }
        (loopHome, free, usualBeats, lastLoop) = (nil, false, nil, nil)
        finished = false
        error = nil
        become(id, uuid: uuid)
        self.title = title
        self.artist = artist
        self.genre = genre
        self.key = key
        self.path = path
        self.artwork = artwork
        self.artOverride = artOverride
        self.vocals = vocals
        self.tints = tints
        self.colorLocks=colorLocks
        self.colors = colors ?? CueColors()
        self.loops = loops ?? CueLoops()
        self.protected = protected
        self.duration = duration.isFinite ? min(86_400, max(0, duration)) : 0
        missingMap = varies && tempo == nil
        gridded = (20...400).contains(bpm) && !missingMap
        self.tempo = gridded ? tempo : nil
        ungridded = !gridded
        apart = false
        self.bpm = gridded ? bpm : 120
        timed = self.bpm
        self.first = first.isFinite && abs(first) < max(60, self.duration) ? first : 0
        let end = self.duration + 1
        self.hot = hot.filter { (0..<end).contains($0.value) && Self.letters.contains($0.key) }
        self.memory = Array(Set(memory.filter { (0..<end).contains($0) })).sorted()
        self.pinkHot = pinkHot.filter { self.hot[$0] != nil }
        self.pinkMemory = pinkMemory.filter { self.memory.contains($0) }
        edits.removeAll()
        locks.removeAll()
        let start = self.memory.first ?? 0
        clock.time = start
        cueTimes.send(start)
        hearTempo(fresh:true)
        waveReady = false
        bands = WaveBands()
        stems.clear()
        revision += 1
        defer {
            clock.setMemories(missingMap ? [] : self.memory, beat:beat, duration:self.duration, tempo:self.tempo)
            followKeys()
        }
        try? player?.load(nil)
        loudness = nil
        auto = 0
        guard !path.isEmpty else { error = "This track has no file. See Library check"; return }
        let url = URL(fileURLWithPath: path)
        loudness = Loudness.known(url)
        auto = wantedAuto
        player?.setTrim(trimGain)
        guard !Self.clouded(path) else { return bring(url, analysis) }
        begin(url, analysis)
    }

    nonisolated(unsafe) static var clouded: (String) -> Bool = { path in
        var about = stat()
        return lstat(path, &about) == 0 && about.st_flags & 0x4000_0000 != 0
    }

    private func bring(_ url: URL, _ analysis: String) {
        error = "Downloading this track from the cloud"
        let token = generation
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            try? FileManager.default.startDownloadingUbiquitousItem(at: url)
            let file = Darwin.open(url.path, O_RDONLY)
            var byte: UInt8 = 0
            let there = file >= 0 && read(file, &byte, 1) == 1
            if file >= 0 { close(file) }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == token else { return }
                self.error = there ? nil : "This track could not be downloaded"
                guard there else { return }
                self.begin(url, analysis)
                self.clock.setMemories(self.missingMap ? [] : self.memory, beat: self.beat, duration: self.duration, tempo: self.tempo)
            }
        }
    }

    private func begin(_ url: URL, _ analysis: String) {
        let start = cueTimes.value
        guard let file = try? AVAudioFile(forReading: url), file.length > 0, file.processingFormat.sampleRate > 0 else {
            error = Self.silence(path)
            return
        }
        self.duration = Double(file.length) / file.processingFormat.sampleRate
        open(file, at:bounded(start))
        follow()
        let token = generation
        let halt = OSAllocatedUnfairLock(initialState: false)
        let work = DispatchWorkItem { [weak self] in
            let value = autoreleasepool { (try? WaveBands.build(url) { halt.withLock { $0 } })?.outlined(analysis) }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == token else { return }
                if let value {
                    self.bands = value
                    self.waveReady = true
                    if self.loudness == nil {
                        self.loudness = value.loudness
                        self.levelLoudness()
                    }
                    if self.loudness == nil { self.listen(url, token) }
                } else { self.error = "The waveform could not be read" }
                self.revision += 1
            }
        }
        request = work
        halted = halt
        (duration > 1200 ? WaveBands.long : WaveBands.queue).async(execute: work)
    }

    private static func silence(_ path: String) -> String {
        let parts = path.split(separator: "/", maxSplits: 2).map(String.init)
        if !path.hasPrefix("/") || path.hasPrefix("/v4/catalog/") { return "Streaming tracks cannot be played here" }
        if parts.count > 2, parts[0] == "Volumes", Darwin.access("/Volumes/" + parts[1], F_OK) != 0 { return "“\(parts[1])” is not connected" }
        let file = Darwin.open(path, O_RDONLY | O_NONBLOCK)
        if file >= 0 {
            Darwin.close(file)
            return "This file cannot be played"
        }
        return errno == ENOENT || errno == ENOTDIR ? "The track file was not found" : "NU CRATE is not allowed to read this file"
    }

    private func listen(_ url: URL, _ token: UUID) {
        Loudness.queue.async { [weak self] in
            guard let found = autoreleasepool(invoking: { Loudness.measure(url) }) else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.generation == token, self.loudness == nil else { return }
                self.loudness = found
                self.levelLoudness()
            }
        }
    }

    var canUnload: Bool { mixCanUnload(playing, held != nil) }
    var pauseToEject: String { "Pause deck \(number) to eject it." }
    @discardableResult func eject() -> Bool {
        guard !id.isEmpty, canUnload else { return false }
        showMemory = false
        load(id:"", title:"", artist:"", key:"", genre:"", path:"", duration:0, bpm:0, first:0, hot:[:], memory:[])
        isMaster = false
        error = nil
        return true
    }

    nonisolated static let letters = Array("ABCDEFGH").map(String.init)
    func bounded(_ t: Double) -> Double { min(max(0, t), max(0, duration - 0.0001)) }
    var cuePoints: [Double] { [cueTimes.value] + memory + Array(hot.values) + [loops.active?.at, handLoop.start].compactMap { $0 } }
    func markCue(_ t: Double) {
        cueTimes.send(t)
        player?.pin(cuePoints)
    }
    func current() -> Double { moving ? player?.seconds(at: StudioRack.host) ?? position : position }
    private func snapped(_ t: Double) -> Double {
        quantize && gridded ? tempo?.snap(t, step:1, end:duration) ?? MixKernel.snap(t, first:first, step:beat, end:duration) : bounded(t)
    }
    var quantum: Double { UserDefaults.standard.integer(forKey:"studio.quantizeBeats") == 4 ? 4 : 1 }

    private func open(_ file: AVAudioFile, at start: Double) {
        do {
            let player = try self.player ?? StudioTransport()
            if self.player == nil {
                self.player = player
                player.report = { [weak self] message, stopped in
                    if stopped { self?.pause() }
                    if message != nil || self?.error == StudioTransport.readError { self?.error = message }
                }
                player.setTrim(trimGain)
                player.setFilter(filter)
                applyFader()
                player.setEQ(eq)
                player.setKeyLock(keyLock)
                player.setMeter(false)
            }
            try player.load(file)
            if let tempo { player.setMap(tempo) }
            player.setTempo(rate)
            player.setKey(keyShift, formants:formants)
            player.setLoop(nil)
            player.setActive(loops.active?.range)
            player.park(start)
            player.pin(cuePoints)
            SoundLinks.shared.loaded(self)
            stems.loaded()
        } catch { self.error = "This file cannot be played" }
    }
    func launch(_ t: Double, align: Bool) {
        guard loaded else { return }
        letGo()
        finished = false
        do {
            guard let player else { throw CocoaError(.fileNoSuchFile) }
            try player.prepare()
            var target = bounded(t)
            let stays = gripped && target == position
            if let master, mixed(with:master) { rate = min(2, max(0.5, fitting(master, ratio))) }
            if let range = loopRange, target >= range.upperBound, !turned { setLoop(nil) }
            StudioRack.shared.batch {
                if slips, !playing { player.stay() }
                player.setLoop(loopRange, soft: free)
                player.setTempo(rate)
                if !stays { player.seek(target) }
                if align, !stays, let reference {
                    target = meet(reference, within:quantize ? quantum : 1, from:target)
                }
                player.play()
            }
            clock.time = max(0, target)
            error = player.readIssue
            started()
        } catch {
            pause()
            self.error = "No sound output. Check Settings › Audio"
        }
    }
    private func started() {
        player?.setMeter(meterView != nil)
        playing = true
        StudioFrames.shared.add(self)
        restartPhase()
        if isMaster { for d in followers { d.restartPhase() } }
    }

    func tick(host:UInt64) {
        guard let player else { pause(); return }
        glideLoudness()
        watchSong(player, host)
        guard !swings(player, host) else { return }
        adopt()
        carry(player, host)
        let pos = player.seconds(at:host)
        if player.turned {
            if pos <= 0, player.under(at:host) == nil {
                if held != nil { releaseHeld() } else { pause() }
                return
            }
        } else if pos >= duration, !songGoesOn(player, host) {
            if held != nil { releaseHeld() } else { end() }
            return
        }
        clock.time = max(0, pos)
        if tempo != nil || player.chased != nil { followPace(player) }
        if let meterView { meterView.show(player.reading) }
        stems.feel(player.glued)
        if queued != nil || pending != nil, player.settled, !player.hopping {
            if let queued, let t = hot[queued] {
                if let call = stored(queued), pos > t - 0.2, pos < call.mark.end { enter(call) } else if abs(pos - t) < 0.2 || loopRange?.contains(pos) == false { leave(t) }
            }
            queued = nil
            player.feed()
            if let beats = pending { pending = nil; if loopRange == nil { loop(beats) } }
        }
        guard synced else { return }
        guard let master else { breakSync(); return }
        guard master.playing, let leader = master.player, !strayed, !master.strayed else {
            if syncState != .armed { restartPhase() }
            return
        }
        guard player.settled, leader.settled else { return }
        if let chase = player.chased, chase.cycle == 0 || tempo?.usable(player.song(at:host)) == false || master.tempo?.usable(leader.song(at:host)) == false {
            phase = PhaseMonitor()
            updateLock(.armed)
            return
        }
        let beats = master.beats(at:leader.song(at:host)), chased = player.chased != nil
        var cycle = player.chased?.cycle ?? quantum * min(1, ratio)
        if loopRange != nil { cycle = min(cycle, loopBeats) }
        if master.loopRange != nil { cycle = min(cycle, master.loopBeats * ratio) }
        updateLock(phase.observe(host:host, masterBeats:beats * ratio, followerBeats:self.beats(at:player.song(at:host)),
                                 masterTempo:chased ? 0 : master.bpm * master.rate * ratio, followerTempo:chased ? 0 : bpm * rate, cycle:cycle))
    }
    private func end() {
        pause()
        clock.time = 0
        finished = true
        handOver()
    }

    func pause() {
        letGo()
        adopt()
        if playing {
            clock.time = bounded(current())
            leaveSlip()
            player?.stop()
            if reversal != .off { player?.stay() }
            player?.park(position)
            playing = false
            stems.feel(nil)
            queued = nil
            pending = nil
            coasting = false
            if !gripped { rest() }
            restartPhase()
            if isMaster { for d in followers { d.restartPhase() } }
            held = nil
            handOver()
        }
        held = nil
    }
    func playPause() {
        if held != nil { held = nil; takeLead(); return }
        if silent.on, playing { return silent.rests ? slipPlay() : slipPause() }
        if playing { pause() } else { launch(position, align: true); takeLead() }
    }
    private func takeLead() {
        guard playing, held == nil, !isMaster, !group.allObjects.contains(where: { $0 !== self && $0.running }) else { return }
        setMaster()
    }
    #if STUDIO_PLAYER_TESTS
    func now(_ host: UInt64) -> Double { player?.seconds(at:host) ?? position }
    #endif
    private var running: Bool { loaded && playing && held == nil }
    func seek(_ t: Double) {
        guard loaded, t.isFinite else { return }
        endSlipPause()
        adopt()
        finished = false
        guard playing, quantize, reference != nil else { place(bounded(t)); return }
        let time = ProcessInfo.processInfo.systemUptime
        let wanted = t - position + (time < seeking.until ? seeking.rest : 0)
        let by = leap(to:position + wanted)
        seeking = (wanted - by, time + 0.3)
    }
    func drag(by seconds: Double, lasting: Double = .infinity) {
        guard loaded, seconds.isFinite else { return }
        finished = false
        let now = ProcessInfo.processInfo.systemUptime
        var next = slide.flatMap { now > $0.until || ($0.base == nil) != playing ? nil : $0 } ?? Slide()
        next.held = true
        next.until = now + lasting
        next.asked += seconds
        if !playing {
            let base = next.base ?? position
            next.base = base
            place(bounded(base + next.asked))
        }
        slide = next
    }
    func bend(by seconds: Double) {
        guard loaded, seconds.isFinite else { return }
        if adjustLoop(by: seconds) { return }
        guard playing, let player else { return drag(by:seconds, lasting:0.4) }
        player.lean(seconds, to:bounded(current() + seconds))
    }
    private(set) var gripped = false
    private var coasting = false
    var moving: Bool { playing || gripped || coasting }
    func grip(at host: UInt64 = 0) {
        guard loaded, !gripped, let player else { return }
        adopt()
        letGo()
        finished = false
        try? player.prepare()
        StudioRack.shared.batch {
            if !moving {
                if let loopRange, position >= loopRange.upperBound, !turned { setLoop(nil) }
                player.seek(position)
                player.setMeter(meterView != nil)
            }
            player.hold(at:host, from:position)
        }
        gripped = true
        coasting = false
        StudioFrames.shared.add(self)
        StudioFrames.shared.hurry()
    }
    func roll(by seconds: Double, at host: UInt64 = 0) {
        guard gripped, seconds.isFinite, seconds != 0 else { return }
        player?.turn(seconds, at:host)
    }
    func ungrip(throwing speed: Double = 0, within slow: Double = 0, thrown: Bool = false, at host: UInt64 = 0) {
        guard gripped else { return }
        gripped = false
        coasting = true
        player?.release(throwing:speed, within:slips && sounds && !thrown ? 0 : slow, at:host)
    }
    private func swings(_ player: StudioTransport, _ host: UInt64) -> Bool {
        guard gripped || coasting else { return false }
        let swinging = gripped || player.swinging
        clock.time = bounded(player.seconds(at:host))
        player.swing(to:position)
        meterView?.show(player.reading)
        guard !swinging else { return true }
        coasting = false
        player.settle(at:position)
        if playing { restartPhase() } else { rest() }
        return !playing
    }
    private func rest() {
        player?.setMeter(false)
        meterView?.show(.init())
        StudioFrames.shared.remove(self)
    }
    private func leaveHand() {
        guard gripped || coasting else { return }
        gripped = false
        coasting = false
        rest()
    }
    func drop() {
        if playing { slide?.held = false } else { slide = nil }
    }
    func letGo() {
        slide = nil
        if clock.slip != 0 { clock.slip = 0 }
    }
    private func carry(_ player: StudioTransport, _ host: UInt64) {
        guard var next = slide, next.base == nil else { return }
        let now = ProcessInfo.processInfo.systemUptime, passed = min(0.1, max(0, now - next.last))
        next.last = now
        if now > next.until { next.held = false }
        let step = quantize ? reference.map { quantum * beat * min(1, scale / $0.scale) } ?? 0 : 0
        var rest = next.asked - next.sent
        if player.settled {
            if step > 0 {
                if abs(rest) > step * (next.held ? 0.6 : 0.5) {
                    next.sent += slip(player, host, (rest / step).rounded() * step, step:step)
                }
            } else if rest != 0, abs(rest) <= 0.1 || !next.held || now - next.hopped >= 0.12 {
                next.sent += slip(player, host, rest, step:0)
                if abs(rest) > 0.1 { next.hopped = now }
            }
            rest = next.asked - next.sent
            if !next.held {
                if abs(rest) < 0.0005 { return letGo() }
                rest *= exp(-passed / 0.045)
                next.asked = next.sent + rest
            }
        }
        slide = next
        clock.slip = rest
    }
    private func slip(_ player: StudioTransport, _ host: UInt64, _ wanted: Double, step: Double) -> Double {
        let now = player.seconds(at:host)
        if step > 0, let tempo, let loopRange, loopRange.contains(now), abs(wanted) > 0.1, !free {
            let first = tempo.beat(loopRange.lowerBound), size = tempo.beat(loopRange.upperBound) - first
            let past = (tempo.beat(now) - first + (wanted / step).rounded() * step / beat).truncatingRemainder(dividingBy:size)
            let to = tempo.time(first + (past < 0 ? past + size : past))
            player.shift(to - now, to:to)
            return wanted
        }
        if let loopRange, loopRange.contains(now), abs(wanted) > 0.1 {
            let size = loopRange.upperBound - loopRange.lowerBound
            let past = (now + wanted - loopRange.lowerBound).truncatingRemainder(dividingBy:size)
            let to = loopRange.lowerBound + (past < 0 ? past + size : past)
            player.shift(to - now, to:to)
            return wanted
        }
        var by = wanted
        if step > 0, let tempo {
            by = tempo.step(from:now, beats:(wanted / step).rounded() * step / beat, end:duration) - now
        } else if step > 0 {
            while now + by < 0 { by += step }
            while now + by >= duration { by -= step }
        } else { by = bounded(now + by) - now }
        guard by * wanted > 0 else { return 0 }
        if step == 0, abs(by) <= 0.1 { player.lean(by, to:now + by) } else { player.shift(by, to:now + by) }
        return by
    }
    func leave(_ t: Double) {
        if let loopRange, !loopRange.contains(t) { StudioRack.shared.batch { moveSong(); setLoop(nil) } }
    }
    func setLoop(_ range: Range<Double>?) {
        noteLoop(range)
        if range != nil {
            keepLoop()
            if loopBeats != loopBeats.rounded() { offbeat = true }
        }
        if range == nil, let mark = runningLoop {
            (lastLoop, returns) = ((loopHome, mark), true)
            if let usualBeats { loopBeats = usualBeats }
            (loopHome, free, usualBeats, offbeat) = (nil, false, nil, false)
        }
        loopRange = range
        player?.setLoop(range, soft: free)
        for deck in [self] + followers { deck.tie() }
    }
    private func place(_ t: Double) {
        letGo()
        leave(t)
        if moving { player?.seek(t) } else { player?.park(t) }
        clock.time = t
        hearTempo()
    }
    @discardableResult func leap(to t: Double, into call: LoopCall? = nil) -> Double {
        letGo()
        leave(t)
        let step = quantum * beat
        guard let call else { return shift(landing(on:t, from:current()), step:step) }
        var by = 0.0
        StudioRack.shared.batch {
            by = shift(landing(on:t, from:current()), step:step)
            enter(call)
        }
        return by
    }
    static var grace: Double {
        let stored = UserDefaults.standard.object(forKey:"studio.cueGrace") as? Double ?? 60
        return min(200, max(0, stored)) / 1000
    }
    static var waits: Bool { UserDefaults.standard.object(forKey:"studio.cueWaits") as? Bool ?? true }
    func drop(on letter: String) {
        guard let player, let t = hot[letter] else { return }
        if varies, turned {
            if queued != nil { queued = nil }
            leap(to:t, into:stored(letter))
            return
        }
        let now = current(), step = quantum * beat, slack = Self.grace * rate
        let waiting = wait(on:t, from:now, step:step, slack:slack) > 0
        let call = stored(letter)
        letGo()
        if !waiting { leave(t) }
        let at = waiting ? now : max(0, now + landing(on:t, from:now))
        StudioRack.shared.batch {
            if varies { player.hop(to:t, beats:quantum, slack:slack, from:at, loop:waiting ? call?.mark.range : nil) }
            else { player.hop(to:t, step:step, slack:slack, from:at, loop:waiting ? call?.mark.range : nil) }
            if !waiting, let call { enter(call) }
        }
        clock.time = at
        if queued != (waiting ? letter : nil) { queued = waiting ? letter : nil }
    }
    private func shift(_ wanted: Double, step: Double) -> Double {
        let now = current()
        var by = wanted
        while now + by < 0 { by += step }
        while now + by >= duration { by -= step }
        guard by * wanted > 0 else { return 0 }
        player?.shift(by, to:now + by)
        clock.time = max(0, now + by)
        return by
    }
    // Frame updates can pause during tracking. Use the transport at command time.
    func jump(_ beats: Double) {
        guard !missingMap else { error = "Beatgrid unavailable"; return }
        guard loaded else { return }
        endSlipPause()
        adopt()
        finished = false
        let now = current(), t = after(now, beats)
        guard tempo?.covers(now, t) != false else { error = "Beatgrid unavailable here"; return }
        guard playing, quantize else { place(bounded(t)); return }
        letGo()
        leave(t)
        _ = shift(tempo.map { $0.step(from:now, beats:beats, end:duration) - now } ?? beat * beats, step:beat)
    }
    func cueDown() {
        guard held == nil, loaded else { return }
        if playing || finished { pause(); place(cueTimes.value); finished = false; return }
        if abs(position - cueTimes.value) > 0.00001 {
            place(snapped(position))
            cueTimes.send(position)
            player?.pin(cuePoints)
            return
        }
        launch(position, align:quantize)
        if playing { held = "Cue" }
    }
    func cueUp() { release("Cue") }
    func trigger(_ letter: String) {
        guard loaded else { return }
        adopt()
        guard let t = hot[letter] else { setHot(letter); return }
        if silent.on, playing, held == nil { return slipCue(letter, at:t) }
        let call = stored(letter)
        let gated = held.map { $0 != letter } ?? (!playing && !finished)
        let running = playing && !gated
        held = nil
        cueTimes.send(t)
        if running && quantize && gridded { if Self.waits { drop(on:letter) } else { leap(to:t, into:call) } }
        else {
            if let call { enter(call) } else { leave(t) }
            launch(t, align:quantize)
        }
        if gated, playing { held = letter } else { takeLead() }
    }
    func release(_ letter: String) { if held == letter { releaseHeld() } else if silent.pad == letter { releasePad() } }
    func releaseHeld() {
        guard held != nil else { return }
        pause()
        place(cueTimes.value)
    }
    func memoryJump(_ direction: Int) {
        guard loaded else { return }
        endSlipPause()
        adopt()
        let now = current()
        let slack = playing && quantize && !missingMap ? quantum * (tempo?.length(now) ?? beat) * 0.51 : 0
        guard let t = direction > 0 ? memory.first(where:{ $0 > now + max(0.1, slack) })
                                    : memory.last(where:{ $0 < now - max(0.2, slack) }) else { return }
        finished = false
        call(memory:t)
    }
    func zoom(_ direction: Int) { adjustZoom(direction == 0 ? 1 - zoomLevel : Double(direction)) }
    func adjustZoom(_ change: Double) {
        let next = min(Self.zoomRange.upperBound, max(Self.zoomRange.lowerBound, zoomLevel + change))
        for deck in group.allObjects where deck.zoomLevel != next { deck.zoomLevel = next }
        if zoomLevel != next { zoomLevel = next }
    }

    func loop(_ beats: Double) {
        guard !missingMap else { error = "Beatgrid unavailable"; return }
        guard loaded, (0.125...128).contains(beats) else { return }
        adopt()
        if holdLoop(beats) { return }
        if loopRange != nil {
            if beats == loopBeats { exitLoop() } else { free = false; resize(beats) }
            return
        }
        if playing, queued != nil { pending = beats; return }
        let edge = quantize ? tempo?.snap(current(), step:min(1, beats), end:duration) ?? MixKernel.snap(current(), first:first, step:min(1, beats) * beat, end:duration) : current()
        let start = turned ? after(edge, -beats) : edge, end = after(start, beats)
        guard tempo?.covers(start, end) != false else { error = "Beatgrid unavailable here"; return }
        guard start >= 0, end <= duration else { error = "Loop exceeds track"; return }
        loopBeats = beats
        setLoop(start..<end)
        if !playing, !turned { place(start) }
    }
    func toggleLoop() {
        adopt()
        if loopRange == nil, queued == nil, returns, let lastLoop, lingers(lastLoop.mark) { return enter(again:lastLoop) }
        toggleBeats()
    }
    func toggleBeats() {
        adopt()
        if loopRange == nil { loop(loopBeats) } else { exitLoop() }
    }
    func resizes(_ factor: Double) -> Bool {
        (free || !Self.loopSizes.contains(loopBeats) ? 0.125...128 : 1...128).contains(loopBeats * factor)
    }
    func resizeLoop(_ factor: Double) {
        guard !missingMap else { error = "Beatgrid unavailable"; return }
        adopt()
        if resizes(factor) { resize(loopBeats * factor) }
    }
    private func change(_ range: Range<Double>?, from old: Double, to beats: Double) {
        StudioRack.shared.batch {
            let lost = offbeat || old != old.rounded(), whole = beats == beats.rounded()
            setLoop(range)
            offbeat = range != nil && (lost || !whole)
            guard lost, whole, beats >= 1, !free else { return }
            offbeat = false
            if playing, quantize, let reference { clock.time = meet(reference, within:1, from:current(), inside:true) }
        }
    }
    func settleLoop() {
        if offbeat, !free, let loopRange { change(loopRange, from: loopBeats, to: loopBeats) }
    }
    private func resize(_ beats: Double) {
        if let old = loopRange {
            let end = after(old.lowerBound, beats)
            guard tempo?.covers(old.lowerBound, end) != false else { error = "Beatgrid unavailable here"; return }
            guard end <= duration else { error = "Loop exceeds track"; return }
            change(old.lowerBound..<end, from:loopBeats, to:beats)
            if !playing, position >= end { place(old.lowerBound) }
        } else { returns = false }
        loopBeats = beats
        for deck in [self] + followers { deck.tie() }
    }

    private func breakSync() {
        let old = master
        master = nil
        ratio = 1
        if synced { synced = false }
        tie()
        phase = PhaseMonitor()
        if syncState != .off { syncState = .off }
        old?.reflectFollowers()
    }
    private var followers: [Deck] { group.allObjects.filter { $0.master === self } }
    private func restartPhase() {
        guard synced else { return }
        phase = PhaseMonitor()
        updateLock(playing && master?.playing == true && !strayed && master?.strayed != true ? .acquiring : .armed)
    }
    private func updateLock(_ state:StudioLock) {
        guard state != syncState else { return }
        syncState = state
        master?.reflectFollowers()
    }
    private func reflectFollowers() {
        guard isMaster else { return }
        let states = followers.map(\.syncState)
        let next:StudioLock
        if states.contains(.drift) { next = .drift }
        else if states.contains(.acquiring) { next = .acquiring }
        else if states.contains(.armed) { next = .armed }
        else if states.contains(.locked) { next = .locked }
        else { next = .off }
        if syncState != next { syncState = next }
    }
    private var scale: Double { isMaster ? 1 : ratio }
    private var beats: Double { beats(at:shown) }
    func link(with other: Deck) -> LaneLink {
        guard loaded, other.loaded, let leader = master ?? (isMaster ? self : nil), other === leader || other.master === leader else { return .none }
        let locked = [self, other, leader].allSatisfy { (deck: Deck) in
            guard deck.playing == playing, !deck.turned, abs(deck.clock.slip) < 0.02 * deck.beat else { return false }
            if deck === leader { return true }
            return playing && !deck.strays && !leader.strays ? deck.syncState == .locked : abs((deck.beats - leader.beats * deck.ratio).remainder(dividingBy:min(1, deck.ratio))) < 0.012
        }
        guard locked else { return .waiting }
        return varies || other.varies ? .held : LaneLink(scales:(scale, other.scale), beats:(beats, other.beats))
    }
    private var reference: Deck? {
        guard let leader = master ?? (isMaster ? self : nil) else { return nil }
        let others = ([leader] + leader.followers).filter { $0 !== self && $0.playing }
        return others.first { $0 === leader } ?? others.min { $0.number < $1.number }
    }
    var syncOn: Bool {
        guard loaded, partner != nil else { return autoSync }
        return isMaster ? autoSync && !followers.isEmpty : synced
    }
    var partner: Deck? {
        let others = group.allObjects.filter { $0 !== self && $0.loaded }.sorted { $0.number < $1.number }
        let linked = others.filter { $0.master === self }
        return others.first(where:\.isMaster) ?? linked.first(where:\.playing)
            ?? others.first(where:\.playing) ?? linked.first ?? others.first
    }
    private func follow() {
        defer { for other in group.allObjects where other !== self { other.objectWillChange.send() } }
        guard autoSync, gridded, loaded, !isMaster, !playing, error == nil, let leader = partner, leader.gridded, leader.player?.reel != nil else { return }
        apart = !MixKernel.near(leader:leader.here * leader.rate, follower:here)
        if apart { autoSync = false } else { sync(to:leader) }
    }
    private func link(to leader: Deck, ratio: Double) {
        objectWillChange.send()
        master = leader
        self.ratio = ratio
        if !synced { synced = true }
        tie()
    }
    private func mixed(with other: Deck) -> Bool { gridded && other.gridded && (varies || other.varies) }
    private func fitting(_ leader: Deck, _ ratio: Double) -> Double { ratio * leader.here * leader.rate / here }
    private var chart: TempoMap? {
        if let tempo { return tempo }
        if even?.bpm != bpm || even?.first != first { even = (bpm, first, TempoMap(first:first, bpm:bpm)) }
        return even?.map
    }
    private func tie() {
        guard let player else { return }
        guard synced, let master, let leader = master.player, loaded, master.loaded, mixed(with:master) else {
            if player.chased != nil {
                if playing, let next = steadied(player.pace) { rate = next }
                player.chase(nil)
            }
            return
        }
        var cycle = min(1, ratio)
        if loopRange != nil { cycle = free ? 0 : Self.common(loopBeats, within:cycle) }
        if master.loopRange != nil { cycle = master.free ? 0 : Self.common(master.loopBeats * ratio, within:cycle) }
        StudioRack.shared.batch {
            player.setMap(chart)
            leader.setMap(master.chart)
            player.chase(Chase(leader:leader.slot, ratio:ratio, cycle:cycle))
        }
    }
    private func steadied(_ next: Double) -> Double? { Self.rates.contains(next) && abs(next - rate) > 0.0004 ? next : nil }
    private func followPace(_ player: StudioTransport) {
        hearTempo()
        if player.chased != nil, master?.playing == true, let next = steadied(player.pace) { rate = next }
    }
    private func hearTempo(fresh: Bool = false) {
        guard let tempo else { return }
        let next = (tempo.bpm(position) * 10).rounded() / 10
        if next != pace { pace = next }
        SoundLinks.shared.bend(self, fresh:fresh)
    }
    var tells: (bpm: Double, exact: Bool) {
        guard synced, let master, mixed(with:master) else { return (reads * rate, tempo == nil) }
        if !master.playing || syncState != .locked || player?.chased?.cycle == 0 { return (reads * rate, false) }
        return (ratio * master.reads * master.rate, master.tempo == nil)
    }
    private func handOver(idle: Bool = false) {
        guard isMaster else { return }
        let others = group.allObjects.filter { $0 !== self && $0.loaded }.sorted { $0.number < $1.number }
        let running = others.filter(\.running), ready = running.isEmpty && idle ? others.filter(\.gridded) : running
        (ready.first { $0.master === self } ?? ready.first)?.setMaster()
    }
    func setMaster() {
        guard loaded, !isMaster else { return }
        let others = group.allObjects.filter { $0 !== self }
        if let old = master {
            let own = ratio
            let members = old.followers.filter { $0 !== self }
            breakSync()
            isMaster = true
            old.isMaster = false
            if old.autoSync { old.link(to:self, ratio:1 / own) } else { old.syncState = .off }
            for deck in members { deck.link(to:self, ratio:deck.ratio / own) }
            for deck in members + [old] { deck.restartPhase() }
        } else {
            let paused = others.filter { $0.synced && !$0.playing }
            for deck in others {
                if deck.isMaster { deck.isMaster = false }
                deck.breakSync()
            }
            isMaster = true
            for deck in paused { deck.follow() }
        }
        reflectFollowers()
        followKeys()
    }
    private func meet(_ other: Deck, within beats: Double, from t: Double, inside: Bool = false) -> Double {
        guard let player, let source = other.player else { return t }
        if mixed(with:other), let chart, let lead = other.chart { return meet(other, source, player, chart, lead, within:beats, from:t, inside:inside) }
        let slope = scale / other.scale * other.bpm / bpm
        let offset = first - slope * other.first
        let period = beats * beat
        var target = turned || other.strayed ? t : t + (offset + slope * other.song - t).remainder(dividingBy:period)
        if inside, target < 0 || target >= duration {
            let by = target < 0 ? period : -period
            player.shift(by, to:t + by)
            target += by
        }
        player.align(source, slope:slope, offset:offset, period:period, to:target)
        if playing, let queued { drop(on:queued) }
        return target
    }
    private func meet(_ other: Deck, _ source: StudioTransport, _ player: StudioTransport, _ chart: TempoMap, _ lead: TempoMap,
                      within beats: Double, from t: Double, inside: Bool) -> Double {
        let ratio = scale / other.scale
        var target = turned || other.strayed ? t : chart.meet(t, lead, at:other.song, ratio:ratio, step:beats)
        if inside, target < 0 || target >= duration {
            let to = chart.time(chart.beat(target) + (target < 0 ? beats : -beats))
            player.shift(to - target, to:to)
            target = to
        }
        StudioRack.shared.batch {
            player.setMap(chart)
            source.setMap(lead)
            player.meet(source, ratio:ratio, rate:isMaster ? rate : nil, beats:beats, to:target)
        }
        if playing, let queued { drop(on:queued) }
        return target
    }

    static let apart = "The tempos are too far apart to sync"
    static let outside = "Cues fall outside the track with this grid"
    func sync(to leader: Deck) {
        guard leader !== self, leader.loaded, loaded else { error = "Load a track on both decks first"; return }
        guard !missingMap, !leader.missingMap else { error = "Beatgrid unavailable"; return }
        guard gridded, leader.gridded else { error = "Set the BPM first"; return }
        let tempo = leader.bpm * leader.rate
        let ratio = mixed(with:leader) ? MixKernel.octave(leader:leader.here * leader.rate, follower:here) : MixKernel.octave(leader:tempo, follower:bpm)
        let next = mixed(with:leader) ? fitting(leader, ratio) : ratio * tempo / bpm
        guard Self.rates.contains(next) else { error = Self.apart; return }
        if !leader.isMaster { leader.setMaster() }
        breakSync()
        isMaster = false
        link(to:leader, ratio:ratio)
        StudioRack.shared.batch {
            setRate(next)
            if playing, leader.playing { clock.time = meet(leader, within:4, from:current(), inside:true) }
        }
        error = nil
        restartPhase()
        leader.reflectFollowers()
    }
    func toggleSync() {
        // Releasing a link preserves the current speed and position. No engine
        // restart, hidden seek, or continuously repeated phase correction.
        apart = false
        if syncOn {
            autoSync = false
            if synced { breakSync() }
            return
        }
        autoSync = true
        if isMaster, !followers.isEmpty { return }
        if let leader = partner { sync(to:leader) }
    }
    private static let rates = 0.5...2.0
    private func setRate(_ next: Double) {
        rate = abs(next - 1) < 1e-9 ? 1 : next
        player?.setTempo(rate)
        if !keyLock { followKeys() }
    }
    func setTempo(_ next: Double) {
        guard next.isFinite else { return }
        let wanted = min(Self.rates.upperBound, max(Self.rates.lowerBound, next))
        guard abs(wanted - rate) > 1e-9 else { return }
        if synced, let master { return master.setTempo(mixed(with:master) ? master.rate * wanted / rate : wanted * bpm / (ratio * master.bpm)) }
        StudioRack.shared.batch {
            setRate(wanted)
            for deck in followers { deck.followTempo() }
        }
    }
    func changeRate(_ delta: Double) { setTempo(rate + delta) }
    func stepTempo(up: Bool) {
        guard loaded else { return }
        setTempo(Self.tempoSnaps && gridded && !varies ? MixKernel.nextTempo(bpm, from: rate, up: up) : rate + (up ? 0.01 : -0.01))
    }
    func resetPitch() { if loaded { setTempo(1) } }
    private func followTempo() {
        guard let master else { return }
        let next = mixed(with:master) ? fitting(master, ratio) : ratio * master.bpm * master.rate / bpm
        guard Self.rates.contains(next) else {
            breakSync()
            error = Self.apart
            return
        }
        if abs(next - rate) > 1e-12 { setRate(next) }
    }
    private static func retime(_ decks: [Deck], meeting: [Deck]) {
        for deck in decks {
            let turn = MixKernel.octave(leader:deck.timed, follower:deck.bpm)
            deck.timed = deck.bpm
            if !deck.gridded {
                deck.ungridded = true
                for other in deck.followers + [deck] where other.synced { other.breakSync() }
            }
            if deck.synced { deck.ratio *= turn }
            for other in deck.followers { other.ratio /= turn }
            for other in [deck] + deck.followers { other.tie() }
        }
        StudioRack.shared.batch {
            for deck in decks { deck.followTempo() }
            for deck in meeting where deck.synced && deck.playing {
                if let reference = deck.reference { deck.clock.time = deck.meet(reference, within:1, from:deck.current(), inside:true) }
            }
            for deck in decks { for other in deck.followers { other.followTempo() } }
        }
        for deck in decks { for other in [deck] + deck.followers { other.restartPhase() } }
        for deck in decks where deck.ungridded && deck.gridded {
            deck.ungridded = false
            deck.follow()
        }
    }
    private var twins: [Deck] { group.allObjects.filter { $0 !== self && $0.loaded && $0.recording == recording } }
    private var meets: Bool {
        guard let other = reference else { return false }
        if mixed(with:other) { return abs((beats(at:current()) - other.beats(at:other.song) * scale / other.scale).remainder(dividingBy:1)) < 0.02 }
        let slope = scale / other.scale * other.bpm / bpm
        return abs((first + slope * (other.song - other.first) - current()).remainder(dividingBy:beat)) < 0.02 * beat
    }
    func toggleKeyLock() {
        keyLock.toggle()
        player?.setKeyLock(keyLock)
        if !keyLock { keySynced = false }
        followKeys()
    }
    func setKey(semitones: Double) {
        guard semitones.isFinite else { return }
        keySynced = false
        tune(semitones)
        followKeys()
    }
    func tune(_ semitones: Double) {
        keyShift = max(Self.keyRange.lowerBound, min(Self.keyRange.upperBound, semitones))
        player?.setKey(keyShift, formants:formants)
    }
    var semitones: Int { Int((keyShift + (keyLock ? 0 : 12 * log2(rate))).rounded()) }
    var sounding: String { CueKernel.label(key, shift:semitones) }
    var keyLabel: String {
        let steps = Int(keyShift.rounded())
        return steps == 0 ? "0" : (steps < 0 ? "−" : "+") + String(abs(steps))
    }
    func setFormants(_ on: Bool) {
        formants = on
        player?.setKey(keyShift, formants:formants)
    }

    private var state: Edit {
        Edit(layout: CuePlan(bpm: bpm, first: first, hot: hot, memory: memory,
                             pinkHot: pinkHot, pinkMemory: pinkMemory), locks: locks, colorLocks: colorLocks, colors: colors, loops: loops, gridded: gridded)
    }
    private func checkpoint(_ edit: Edit? = nil) {
        if edits.count >= 64 { edits.removeFirst() }
        edits.append((editOrder.record(), edit ?? state))
        error = nil
    }
    private func finish(_ action: String, timing: Bool = false, looped: Bool = false) {
        clock.setMemories(missingMap ? [] : memory, beat:beat, duration:duration, tempo:tempo)
        revision += 1
        player?.pin(cuePoints)
        let moved = twins.filter { $0.take(state.layout, known:gridded, colorLocks:colorLocks, colors:colors, loops:loops, protected:nil) }
        if timing {
            if loopRange != nil, !looped { exitLoop() }
            if !looped { lastLoop = nil }
            Self.retime([self] + moved, meeting:[self])
        }
        onEdit?(self, action)
    }
    private func install(_ plan: CuePlan) {
        bpm = plan.bpm
        first = plan.first
        hot = plan.hot
        memory = plan.memory
        pinkHot = plan.pinkHot
        pinkMemory = plan.pinkMemory
    }
    func undo() {
        guard let previous = edits.popLast()?.edit else { return }
        let next = state, track = id
        restore(previous, "Undo")
        editOrder.undone { [weak self] in
            guard let self, self.id == track, self.state.layout.matches(previous.layout), self.gridded == previous.gridded,
                  self.colorLocks == previous.colorLocks, self.colors == previous.colors, self.loops == previous.loops else { return true }
            self.checkpoint()
            self.restore(next, "Redo")
            return true
        }
    }
    private func restore(_ previous: Edit, _ action: String) {
        let timing = previous.layout.bpm != bpm || previous.layout.first != first
        install(previous.layout)
        locks = previous.locks
        colorLocks=previous.colorLocks
        colors = previous.colors
        loops = previous.loops
        gridded = previous.gridded
        error = nil
        finish(action, timing: timing)
    }
    private func shift(_ t: Double, to b: Double) -> Double {
        let phase = t.truncatingRemainder(dividingBy: 240 / b)
        return phase < 0 ? phase + 240 / b : phase
    }
    private func revise(_ description: String, target: String? = nil, at: Double? = nil, source: String? = nil,
                        anchor: Double? = nil, nextBPM: Double? = nil, carry: Double = 0) {
        guard loaded else { return }
        guard (!missingMap && tempo == nil) || anchor == nil && nextBPM == nil else { error = Self.severalTempos; return }
        let b = nextBPM ?? bpm
        guard (20...400).contains(b), b.isFinite else { return }
        let gridTime = anchor.map { shift($0, to: b) }
        let timing = gridTime != nil || nextBPM != nil
        if guarded { return amend(description, target: target, at: at, source: source, grid: gridTime, bpm: timing ? b : nil, carry: carry) }
        guard gridded || nextBPM != nil else { error = "Set the BPM first"; return }
        if b == bpm, abs(carry) < 0.0001, let gridTime, abs((gridTime - first).remainder(dividingBy:240 / b)) < 0.0001 { return }
        // Preserve beat indices across a tempo correction. The native planner resolves
        // phase wrapping, structural dependencies, protected anchors and phrase markers.
        let rescale: (Double) -> Double = { [first,bpm] t in first + (t - first) * bpm / b + carry }
        var old = hot.mapValues(rescale)
        old["G"] = hot["G"]
        var prior = memory.map(rescale)
        if carry != 0 {
            old = old.filter { (0..<duration).contains($0.value) }
            prior.removeAll { !(0..<duration).contains($0) }
        }
        let protected = locks.filter { $0 != target && $0 != source }
        let heard = target == nil || source != nil || timing || !waveReady ? nil : bands.sound
        var result = CueKernel.plan(bpm: b, first: carry == 0 ? first : gridTime ?? first, duration: duration, hot: old, memory: prior,
                                    slot: target, at: at, grid: gridTime,
                                    locks: timing ? [] : protected, vocals: vocals, genre: genre, source: source,
                                    settled: heard == nil ? [] : settled?(self) ?? [], sound: heard)
        if result == nil, timing, hot.isEmpty {
            // A recording with no drop anchor can still take a corrected static grid.
            let p = gridTime ?? first
            let delta = p - first - ((p-first)*b/240).rounded() * 240 / b
            let moved = prior.map { $0 + delta }
            if p < duration, moved.allSatisfy({ (0..<duration).contains($0) }) {
                result = CuePlan(bpm: b, first: p, hot: [:], memory: moved,
                                 pinkHot: [], pinkMemory: pinkMemory.map { rescale($0) + delta })
            }
        }
        guard let plan = result, target == nil || plan.hot[target!] != nil else { error = Self.outside; return }
        guard protected.allSatisfy({ plan.hot[$0] != nil }) else { error = "This would remove a protected cue"; return }
        let before = state
        let originalHot = hot, originalPink = pinkHot, originalMemory = memory, originalPinkMemory = pinkMemory
        install(plan)
        if vocals.isEmpty {
            // Missing voice evidence must never convert the whole recording to blue.
            pinkHot = hot.compactMap { slot, t in
                if timing { return originalPink.contains(slot) ? slot : nil }
                let previous = originalHot.filter { $0.value <= t + 0.002 }.max { $0.value < $1.value }
                return previous.map { originalPink.contains($0.key) } == true ? slot : nil
            }.sorted()
            pinkMemory = memory.filter { t in
                let previous: Double?
                if timing { previous = originalMemory.min { abs(rescale($0) - t) < abs(rescale($1) - t) } }
                else { previous = originalMemory.last { $0 <= t + 0.002 } }
                return previous.map { originalPinkMemory.contains($0) } == true
            }
        }
        if let source, let target, let manual=colorLocks.removeValue(forKey:source) {
            colorLocks[target]=manual
        }
        for (slot, pink) in colorLocks where hot[slot] != nil {
            pinkHot.removeAll{$0==slot}
            if pink{pinkHot.append(slot)}
        }
        matchCues()
        locks = protected
        if let target { locks.append(target) }
        if gridded, colorLocks == before.colorLocks, state.layout.matches(before.layout) {
            install(before.layout)
            error = nil
            return
        }
        checkpoint(before)
        colors = colors.carried(from: before.layout, to: state.layout, source: source, target: target)
        loops = loops.carried(from: before.layout, to: state.layout, source: source, target: target)
        if let target, colors.hot[target] == nil, colorLocks[target] == nil { colors.hot[target] = hot[target].flatMap(shared) }
        gridded = true
        followed = plan.followed ?? []
        finish(description, timing: timing)
        followed = []
    }
    static let reach = 2.0
    private func beside(_ point: Double) -> (key: String, value: Double)? {
        guard gridded, !varies else { return nil }
        let found = hot.filter { $0.key != "G" }.min { abs($0.value - point) < abs($1.value - point) }
        return found.flatMap { abs($0.value - point) <= Self.reach * beat + 0.002 ? $0 : nil }
    }
    private func align(_ name: String, bar: Bool) {
        let point = position, cue = beside(point)
        let nearest = (((cue?.value ?? point) - first) / beat).rounded()
        revise(cue.map { "\(name) at \($0.key)" } ?? name, anchor: bar ? point : point - nearest * beat, carry: cue.map { point - $0.value } ?? 0)
    }
    func setGrid() { align("Align beat", bar: false) }
    func setDownbeat() { align("Align bar", bar: true) }
    func nudgeGrid(_ seconds: Double) { revise("Nudge grid", anchor: first + seconds) }
    func changeBPM(_ delta: Double) {
        guard !missingMap, tempo == nil else { error = Self.severalTempos; return }
        let b = ((bpm + delta) * 100).rounded() / 100
        if gridded, let scale = MixKernel.doubled(bpm, b) { turn(to: b, scale) } else if b != bpm || !gridded { revise("Change BPM", nextBPM: b) }
    }
    func turns(_ factor: Double) -> Bool { gridded && !varies && (20...400).contains(bpm * factor) }
    func turnBPM(_ factor: Double) { if turns(factor) { turn(to: bpm * factor, 1) } }
    private func turn(to next: Double, _ scale: Double) {
        guard loaded else { return }
        let before = state, plan = before.layout.turned(to: next, scale)
        guard (Array(plan.hot.values) + plan.memory).allSatisfy({ (0..<duration).contains($0) }) else { error = Self.outside; return }
        checkpoint(before)
        let factor = next / bpm
        install(plan)
        colors = colors.carried(from: before.layout, to: plan)
        loops = loops.carried(from: before.layout, to: plan)
        loopBeats = min(128, max(0.125, loopBeats * factor))
        lastLoop?.mark.beats *= factor
        finish("Change BPM", timing: true, looped: true)
    }
    func setHot(_ letter: String) {
        guard Self.letters.contains(letter) else { return }
        adopt()
        if loopRange != nil { return saveLoop(letter) }
        revise("Set " + letter, target: letter, at: position)
    }
    func corrects(_ letter: String) -> Bool {
        guard letter != "G", !moving, loopRange == nil, gridded, !varies, !missingMap, quantize || !guarded, let at = hot[letter], let near = beside(position), abs(near.value - at) < 0.002 else { return false }
        let off = abs(position - at), loose = abs((at - first).remainder(dividingBy: beat))
        return off < beat / 2 && max(off, loose) > 0.002
    }
    func setHere(_ letter: String) { if corrects(letter) { setGrid() } else { setHot(letter) } }
    func reassign(_ source: String, to target: String) {
        guard let t = hot[source], source != target, Self.letters.contains(target) else { return }
        revise("Reassign " + source + " → " + target, target: target, at: t, source: source)
    }
    func clear(_ letter: String) {
        guard let at = hot[letter] else { return }
        adopt()
        checkpoint()
        loops = loops.edited(letter, at: at, .drop) ?? loops
        hot[letter] = nil
        colorLocks[letter]=nil
        colors.hot[letter] = nil
        pinkHot.removeAll { $0 == letter }
        locks.removeAll { $0 == letter }
        finish("Clear " + letter)
    }
    func toggleHotColor(_ letter: String) {
        setVocal(letter, !pinkHot.contains(letter))
    }
    func setVocal(_ letter: String, _ pink: Bool) {
        guard hot[letter] != nil else { return }
        checkpoint()
        mark(letter, pink)
        colorLocks[letter]=pink
        colors.hot[letter] = nil
        finish("Vocal color " + letter)
    }
    private func mark(_ letter: String, _ pink: Bool) {
        guard pinkHot.contains(letter) != pink else { return }
        if pink { pinkHot.append(letter) } else { pinkHot.removeAll { $0 == letter } }
    }
    func colored(_ letter: String) -> Bool { colors.hot[letter] != hot[letter].flatMap(shared) || colorLocks[letter] != nil }
    func setHotColor(_ letter: String, _ code: Int?) {
        guard let at = hot[letter], code == nil ? colored(letter) : colors.hot[letter] != code else { return }
        checkpoint()
        colors.hot[letter] = code ?? shared(at)
        if code == nil {
            colorLocks[letter] = nil
            if let cue = CueColors.under(memory, at) { mark(letter, pinkMemory.contains(cue)) }
        }
        finish("Cue color " + letter)
    }
    var pickedMemory: StudioGrid.Cue? {
        let at = editingMemory ?? position
        return grid.memory.min { abs($0.at - at) < abs($1.at - at) }
    }
    private func matchCues() {
        for (slot, at) in hot where colorLocks[slot] == nil {
            if let cue = CueColors.under(memory, at) { mark(slot, pinkMemory.contains(cue)) }
        }
    }
    private func shared(_ at: Double) -> Int? { CueColors.under(memory, at).flatMap { CueColors.match(colors.memory($0)) } }
    private func together(_ change: () -> Void) {
        let tied = hot.filter { colorLocks[$0.key] == nil && colors.hot[$0.key] == shared($0.value) }
        let homes = tied.compactMapValues { CueColors.under(memory, $0) }
        change()
        for (slot, at) in tied {
            colors.hot[slot] = shared(at)
            if let cue = CueColors.under(memory, at), cue != homes[slot] { mark(slot, pinkMemory.contains(cue)) }
        }
    }
    func setMemoryColor(_ at: Double, _ code: Int?) {
        guard memory.contains(at), colors.memory(at) != code else { return }
        checkpoint()
        together { colors.setMemory(at, code) }
        finish("Memory color")
    }
    func addMemory() {
        guard loaded else { return }
        adopt()
        if loopRange != nil { return saveMemoryLoop() }
        let point = snapped(position)
        if memory.contains(where: { abs($0 - point) < 0.002 }) { return }
        guard memory.count < 10 else { error = "All 10 memory cues are used. Clear one first"; return }
        checkpoint()
        insert(memory: point)
        finish("Add memory")
    }
    private func insert(memory point: Double) {
        let old = hot.first { abs($0.value - point) < 0.002 }.map { pinkHot.contains($0.key) }
        together {
            memory.append(point)
            memory.sort()
            let sung = CueColors.voiced(vocals, point, memory.first { $0 > point } ?? duration)
            if vocals.isEmpty ? old == true : sung { pinkMemory.append(point) }
        }
    }
    func removeMemory() {
        guard let point = memory.min(by: { abs($0 - position) < abs($1 - position) }),
              abs(point - position) < (quantize ? max(0.1, beat * 0.51) : 0.1) else { error = "Move the playhead to a memory cue first"; return }
        guard guarded || !hot.values.contains(where: { abs($0 - point) < 0.002 }) else {
            error = "Clear the hot cue at this position first"
            return
        }
        adopt()
        checkpoint()
        loops = loops.edited(nil, at: point, .drop) ?? loops
        together {
            memory.removeAll { $0 == point }
            pinkMemory.removeAll { $0 == point }
            colors.setMemory(point, nil)
        }
        finish("Clear memory")
    }
}

extension Deck {
    typealias LoopCall = (home: LoopHome?, mark: CueLoops.Mark)

    var runningLoop: CueLoops.Mark? { loopRange.map { CueLoops.Mark(at: $0.lowerBound, end: $0.upperBound, beats: free ? 0 : loopBeats) } }
    var loopSize: LoopSize { free ? LoopSize(beats: 0, seconds: loopRange.map { $0.upperBound - $0.lowerBound } ?? 0) : LoopSize(beats: loopBeats, seconds: 0) }

    func start(of home: LoopHome) -> Double? {
        switch home {
        case .pad(let letter): return hot[letter]
        case .memory(let at): return memory.first { abs($0 - at) < 0.002 }
        case .active: return loops.active?.at
        }
    }
    func loop(of home: LoopHome) -> CueLoops.Mark? {
        switch home {
        case .pad(let letter): return hot[letter].flatMap { at in loops.hot[letter].map { CueLoops.Mark(at: at, end: $0.end, beats: $0.beats) } }
        case .memory(let at): return loops.memory(at)
        case .active: return loops.active
        }
    }
    func isActive(_ home: LoopHome) -> Bool {
        guard let active = loops.active, let at = start(of: home) else { return false }
        return loop(of: home).map { $0.matches(active) } ?? (abs(active.at - at) < 0.002)
    }
    func called(_ home: LoopHome) -> LoopCall? {
        if let mark = loop(of: home) { return (home, mark) }
        guard let active = loops.active, let at = start(of: home), abs(active.at - at) < 0.002 else { return nil }
        return (.active, active)
    }
    func stored(_ letter: String) -> LoopCall? { called(.pad(letter)) }

    func enter(_ call: LoopCall) {
        let end = min(call.mark.end, duration)
        guard end > call.mark.at else { return }
        if usualBeats == nil { usualBeats = loopBeats }
        (loopHome, free) = (call.home, call.mark.beats <= 0)
        loopBeats = free ? length(call.mark.at, end) : call.mark.beats
        setLoop(call.mark.at..<end)
    }
    func adopt() {
        guard playing, !gripped, loopRange == nil, let player, let range = player.looping else { return }
        let found = CueLoops.Mark(at: range.lowerBound, end: range.upperBound, beats: 0)
        enter((.active, loops.active.flatMap { $0.matches(found) ? $0 : nil } ?? found))
    }
    private func lingers(_ mark: CueLoops.Mark) -> Bool {
        (mark.at..<mark.end + max(mark.end - mark.at, 16 * beat)).contains(current())
    }
    private func enter(again last: LoopCall) {
        finished = false
        if (last.mark.at..<last.mark.end).contains(current()) { return enter(last) }
        StudioRack.shared.batch {
            keepSong()
            if playing && quantize && !missingMap { leap(to: last.mark.at, into: last) } else { place(last.mark.at); enter(last) }
        }
    }
    private func exitLoop() {
        if silent.on, playing { return slipOut() }
        if !playing { player?.seek(position) }
        change(nil, from: loopBeats, to: 1)
    }
    func reloop() {
        adopt()
        if dropMark() { return }
        if loopRange == nil, queued == nil, let lastLoop { enter(again: lastLoop) } else { toggleBeats() }
    }
    func call(memory t: Double) {
        guard loaded else { return }
        endSlipPause()
        adopt()
        finished = false
        let call = called(.memory(t))
        if playing && quantize && !missingMap { leap(to: t, into: call) }
        else {
            place(bounded(t))
            if let call { enter(call) }
        }
        cueTimes.send(t)
    }

    func saveLoop(_ letter: String) {
        adopt()
        guard let mark = runningLoop, Self.letters.contains(letter), let next = loops.edited(letter, at: hot[letter] ?? mark.at, .save(mark)) else { return }
        let moves = hot[letter].map { abs($0 - mark.at) < 0.002 } != true
        guard moves || next != loops else { return }
        checkpoint()
        if moves { put(letter, mark.at) }
        loops = next
        lock(letter)
        loopHome = .pad(letter)
        finish("Loop " + letter)
    }
    private func saveMemoryLoop() {
        guard var mark = runningLoop else { return }
        let there = memory.first { abs($0 - mark.at) < 0.002 }
        guard there != nil || memory.count < 10 else { error = "All 10 memory cues are used. Clear one first"; return }
        mark.at = there ?? mark.at
        guard loops.memory(mark.at)?.matches(mark) != true, let next = loops.edited(nil, at: mark.at, .save(mark)) else { return }
        checkpoint()
        if there == nil { insert(memory: mark.at) }
        loops = next
        loopHome = .memory(mark.at)
        finish("Memory loop")
    }
    private func editLoop(_ home: LoopHome, _ change: LoopChange, _ action: String) {
        adopt()
        var slot: String?, name = ""
        if case .pad(let letter) = home { (slot, name) = (letter, " " + letter) }
        if home == .active { slot = "active" }
        guard let at = start(of: home), let next = loops.edited(slot, at: at, change), next != loops else { return }
        checkpoint()
        loops = next
        finish(action + name)
    }
    private func title(_ home: LoopHome) -> String {
        switch home {
        case .pad: return "Loop"
        case .memory: return "Memory loop"
        case .active: return "Active loop"
        }
    }
    func dropLoop(_ home: LoopHome) { editLoop(home, .drop, title(home) + " off") }
    func setActive(_ home: LoopHome, _ on: Bool) { editLoop(home, .active(on), on ? "Active loop" : "Active loop off") }
    func scaleLoop(_ home: LoopHome, _ factor: Double) {
        adopt()
        guard !missingMap else { error = "Beatgrid unavailable"; return }
        guard let old = loop(of: home), scales(home, factor) else { return }
        let length = varies && old.beats > 0 ? after(old.at, old.beats * factor) - old.at : (old.end - old.at) * factor, runs = runningLoop?.matches(old) == true
        guard old.at + length <= duration else { error = "Loop exceeds track"; return }
        guard old.beats <= 0 || tempo?.covers(old.at, old.at + length) != false else { error = "Beatgrid unavailable here"; return }
        let change = old.beats > 0 && !varies ? LoopChange.size(beats: old.beats * factor, beat: beat) : .save(.init(at: old.at, end: old.at + length, beats: varies ? old.beats * factor : 0))
        editLoop(home, change, title(home))
        if runs, let mark = loop(of: home) { follow(mark) }
    }
    func scales(_ home: LoopHome, _ factor: Double) -> Bool {
        loop(of: home).map { (0.249...128.001).contains(($0.beats > 0 ? $0.beats : self.length($0.at, $0.end)) * factor) } ?? false
    }
    private func follow(_ mark: CueLoops.Mark) {
        let beats = mark.beats > 0 ? mark.beats : length(mark.at, mark.end)
        change(mark.range, from: loopBeats, to: beats)
        if !playing, position >= mark.end { place(mark.at) }
        loopBeats = beats
        for deck in [self] + followers { deck.tie() }
    }

    private func length(_ from: Double, _ to: Double) -> Double { tempo.map { $0.beat(to) - $0.beat(from) } ?? (to - from) / beat }
    private func lock(_ letter: String) {
        locks.removeAll { $0 == letter }
        locks.append(letter)
    }
    private func put(_ letter: String, _ at: Double, from source: String? = nil) {
        let before = state.layout, sung = source.map { pinkHot.contains($0) }
        if let source {
            hot[source] = nil
            pinkHot.removeAll { $0 == source }
            locks.removeAll { $0 == source }
            if let manual = colorLocks.removeValue(forKey: source) { colorLocks[letter] = manual }
        }
        hot[letter] = at
        colors = colors.carried(from: before, to: state.layout, source: source, target: letter)
        loops = loops.carried(from: before, to: state.layout, source: source, target: letter)
        mark(letter, colorLocks[letter] ?? sung ?? voiced(at, but: letter))
        if colors.hot[letter] == nil, colorLocks[letter] == nil { colors.hot[letter] = shared(at) }
        lock(letter)
    }
    private func bring(_ old: Double, to at: Double) {
        func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 0.002 }
        guard let i = memory.firstIndex(where: { near($0, old) }), loops.memory(old) == nil, !hot.values.contains(where: { near($0, old) }),
              !memory.contains(where: { near($0, at) }) else { return }
        let was = memory[i], color = colors.memory(was)
        memory[i] = at
        memory.sort()
        if let i = pinkMemory.firstIndex(of: was) { pinkMemory[i] = at; pinkMemory.sort() }
        colors.setMemory(was, nil)
        colors.setMemory(at, color)
    }
    private func voiced(_ at: Double, but letter: String) -> Bool {
        if let cue = CueColors.under(memory, at) { return pinkMemory.contains(cue) }
        let others = hot.filter { $0.key != letter }
        if vocals.isEmpty { return others.filter { $0.value <= at + 0.002 }.max { $0.value < $1.value }.map { pinkHot.contains($0.key) } == true }
        return CueColors.voiced(vocals, at, (memory + others.values).filter { $0 > at }.min() ?? duration)
    }
    private func amend(_ action: String, target: String?, at: Double?, source: String?, grid: Double?, bpm next: Double?, carry: Double = 0) {
        adopt()
        let before = state
        if let target, let at {
            checkpoint(before)
            let place = source == nil ? snapped(at) : at, old = source == nil ? hot[target] : nil
            put(target, place, from: source)
            if let old { bring(old, to: place) }
            return finish(action)
        }
        guard let next, let plan = carry == 0 ? before.layout.moved(to: next, from: gridded ? bpm : nil, grid: grid, duration: duration)
            : before.layout.shifted(by: carry, grid: grid ?? first, duration: duration) else { error = Self.outside; return }
        if gridded, plan.matches(before.layout) { return }
        checkpoint(before)
        install(plan)
        colors = colors.carried(from: before.layout, to: plan)
        loops = loops.carried(from: before.layout, to: plan)
        gridded = true
        finish(action, timing: true)
    }
}

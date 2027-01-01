import AppKit
import Foundation

struct WheelPull {
    var by = 0.0, lean = 0.0, speed = 0.0, slow = 0.0
    var hold = false, start = false, busy = false, thrown = false
}

@_silgen_name("nu_wheel_touch")
private func wheelTouch(_ deck: UInt8, _ down: Bool, _ time: UInt64, _ pull: UnsafeMutablePointer<WheelPull>)
@_silgen_name("nu_wheel_turn")
private func wheelTurn(_ deck: UInt8, _ turns: Double, _ time: UInt64, _ playing: Bool, _ rate: Double, _ pull: UnsafeMutablePointer<WheelPull>)
@_silgen_name("nu_wheel_tick")
private func wheelTick(_ deck: UInt8, _ playing: Bool, _ rate: Double, _ pull: UnsafeMutablePointer<WheelPull>)
@_silgen_name("nu_wheel_free")
private func wheelFree(_ deck: UInt8)

@MainActor final class MidiCommands {
    struct Hand {
        var value: ((Library, Deck) -> Double)?
        let run: (Library, Deck, MidiAct) -> Void

        static func press(_ value: ((Library, Deck) -> Bool)? = nil, _ run: @escaping (Library, Deck) -> Void) -> Hand {
            Hand(value: value.map { read in { read($0, $1) ? 1 : 0 } }) { lib, deck, act in if act.gesture == MidiAct.press { run(lib, deck) } }
        }
        static func hold(_ value: ((Library, Deck) -> Bool)? = nil, _ run: @escaping (Library, Deck, Bool) -> Void) -> Hand {
            Hand(value: value.map { read in { read($0, $1) ? 1 : 0 } }) { lib, deck, act in
                if act.gesture <= MidiAct.release { run(lib, deck, act.gesture == MidiAct.press) }
            }
        }
        static func slide(_ value: @escaping (Library, Deck) -> Double, _ run: @escaping (Library, Deck, Double) -> Void) -> Hand {
            Hand(value: value) { lib, deck, act in if act.gesture == MidiAct.value { run(lib, deck, act.value) } }
        }
        static func step(_ run: @escaping (Library, Deck, Int) -> Void) -> Hand {
            Hand(value: nil) { lib, deck, act in
                if act.gesture == MidiAct.step { run(lib, deck, Int(max(-512, min(512, act.value)))) }
            }
        }
    }

    private weak var lib: Library?
    private let names: [String]
    private var hands: [Hand?] = []
    private var asked = [Int: (value: Double, rate: Double)]()
    private var bends = [Int: (by: Double, timer: Timer)]()
    private var rolling: (timer: Timer, decks: [Int: Deck])?
    private static let browsing: Set<String> = ["browse", "browse.up", "browse.down", "browse.open", "playlist", "playlist.previous", "playlist.next",
                                                "preview", "tag", "taglist", "undo", "load", "load.previous", "load.next", "double", "eject", "inspector", "decks"]

    init(_ lib: Library, _ names: [String], _ more: [String: Hand] = [:]) {
        self.lib = lib
        self.names = names
        let table = table()
        hands = names.map { more[$0] ?? table[$0] }
        lib.inputs.add(self)
    }

    func key(_ command: Int, _ number: Int, down: Bool) {
        guard let lib, let hand = hand(command), let deck = deck(lib, number, release: !down) else { return }
        hand.run(lib, deck, MidiAct(time: mach_absolute_time(), value: 0, command: UInt16(command), deck: UInt8(number), gesture: down ? MidiAct.press : MidiAct.release))
    }

    func connected(_ name: String) -> Bool { names.firstIndex(of: name).map { hands[$0] != nil } ?? false }

    private func hand(_ command: Int) -> Hand? {
        guard hands.indices.contains(command) else { return nil }
        return hands[command]
    }
    private func deck(_ lib: Library, _ number: Int, release: Bool = false) -> Deck? {
        if number == 0 { return lib.current }
        guard (1...(release ? lib.units.count : lib.count)).contains(number) else { return nil }
        return lib.units[number - 1]
    }

    func value(_ command: Int, _ number: Int) -> Double {
        guard let lib, let read = hand(command)?.value, let deck = deck(lib, number) else { return .nan }
        return read(lib, deck)
    }

    func run(_ acts: UnsafeBufferPointer<MidiAct>) {
        guard let lib else { return }
        for act in acts {
            guard let hand = hand(Int(act.command)), let deck = deck(lib, Int(act.deck), release: act.gesture == MidiAct.release) else { continue }
            if act.gesture != MidiAct.release {
                if lib.panel != nil, Self.browsing.contains(names[Int(act.command)]) { continue }
            }
            hand.run(lib, deck, act)
        }
    }

    func quiet(_ number: Int) {
        stopBend(number)
        rolling?.decks[number] = nil
        wheelFree(UInt8(number))
    }

    func quiet() {
        for number in bends.keys { stopBend(number) }
        rolling?.timer.invalidate()
        rolling = nil
        for deck in lib?.units ?? [] {
            wheelFree(UInt8(deck.number))
            deck.ungrip()
        }
        asked = [:]
    }

    private static let pace = 0.02, lean = 0.04

    private func startBend(_ deck: Deck, _ way: Double) {
        stopBend(deck.number)
        let by = way * Self.lean * Self.pace
        deck.hasten(by: by)
        let timer = Timer(timeInterval: Self.pace, repeats: true) { [weak deck] _ in MainActor.assumeIsolated { deck?.hasten(by: by) } }
        bends[deck.number] = (by, timer)
        RunLoop.main.add(timer, forMode: .common)
    }
    private func stopBend(_ number: Int) { bends.removeValue(forKey: number)?.timer.invalidate() }

    private static var range: Double { Double(Deck.tempoRange(UserDefaults.standard.integer(forKey: Deck.tempoRangeKey))) / 100 }

    private func tempo(_ deck: Deck) -> Double {
        if let last = asked[deck.number], last.rate == deck.rate { return last.value }
        return min(1, max(0, ((deck.rate - 1) / Self.range + 1) / 2))
    }
    private func setTempo(_ deck: Deck, _ value: Double) {
        guard deck.loaded else { return }
        let range = Self.range, wanted = 1 + (value * 2 - 1) * range
        let whole = Deck.tempoSnaps && deck.gridded && !deck.varies && deck.bpm > 0 && value != 0.5
        deck.setTempo(whole ? MixKernel.wholeTempo(deck.bpm, from: deck.rate, to: wanted, within: 1 - range...1 + range) : wanted)
        asked[deck.number] = (value, deck.rate)
    }

    private func jog(_ lib: Library, _ deck: Deck, _ act: MidiAct) {
        if LoopCommands.turns(deck, act) {
            if deck.gripped {
                wheelFree(UInt8(deck.number))
                deck.ungrip(at: act.time)
            }
            return
        }
        switch act.gesture {
        case MidiAct.scratch, MidiAct.bend:
            follow(deck, act.time) { wheelTurn(UInt8(deck.number), act.value, act.time, deck.sounds, deck.rate * deck.way, $0) }
        case MidiAct.press, MidiAct.release:
            guard deck.loaded || act.gesture == MidiAct.release else { return }
            follow(deck, act.time) { wheelTouch(UInt8(deck.number), act.gesture == MidiAct.press, act.time, $0) }
        case MidiAct.search: deck.drag(by: act.value * 16 * 60 / max(1, deck.bpm), lasting: 0.4)
        default: break
        }
    }

    private func follow(_ deck: Deck, _ time: UInt64, _ ask: (UnsafeMutablePointer<WheelPull>) -> Void) {
        var pull = WheelPull()
        ask(&pull)
        if pull.hold { deck.grip(at: time) }
        deck.roll(by: pull.by, at: time)
        if pull.start { deck.ungrip(throwing: pull.speed, within: pull.slow, thrown: pull.thrown, at: time) } else if pull.lean != 0 { deck.bend(by: pull.lean) }
        if pull.busy { roll(deck) } else { rolling?.decks[deck.number] = nil }
    }
    private func roll(_ deck: Deck) {
        guard rolling == nil else { rolling?.decks[deck.number] = deck; return }
        let timer = Timer(timeInterval: 0.004, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.rollOn() } }
        rolling = (timer, [deck.number: deck])
        RunLoop.main.add(timer, forMode: .common)
    }
    private func rollOn() {
        guard let now = rolling else { return }
        for (number, deck) in now.decks { follow(deck, mach_absolute_time()) { wheelTick(UInt8(number), deck.sounds, deck.rate * deck.way, $0) } }
        if rolling?.decks.isEmpty == true {
            rolling?.timer.invalidate()
            rolling = nil
        }
    }

    private static func pick(_ lib: Library, _ by: Int) {
        guard !lib.rows.isEmpty else { return }
        let now = lib.selectedIndex ?? (by > 0 ? -1 : lib.rows.count)
        let to = min(lib.rows.count - 1, max(0, now + by))
        if to != now { lib.move(to - now) }
    }
    static func playlists(_ lib: Library) -> [String] {
        var found = ["all", TagStore.folder]
        func walk(_ parent: String, _ depth: Int) {
            for shelf in lib.lists where shelf.parent == parent && shelf.id != "200001" {
                if shelf.kind == 1 { if depth < 10 { walk(shelf.id, depth + 1) } }
                else if !shelf.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { found.append(shelf.id) }
            }
        }
        walk("root", 0)
        return found
    }
    private static func turnPage(_ lib: Library, _ by: Int) {
        let all = playlists(lib), now = all.firstIndex(of: lib.folder) ?? 0, to = min(all.count - 1, max(0, now + by))
        if all[to] != lib.folder { lib.choose(all[to]) }
    }
    private static func double(_ lib: Library, _ to: Deck) {
        let others = lib.visible.filter { $0 !== to && $0.loaded }
        guard let from = others.first(where: \.isMaster) ?? others.first, lib.song(on: from) != nil, lib.load(from.id, to: to.number) else { return }
        to.double(from: from)
    }

    private static func preview(_ lib: Library) {
        if let song = lib.selected.flatMap({ lib.tracks[$0] }) { song.preview() } else { SongPreview.shared.stop() }
    }
    private static func skip(_ lib: Library, _ way: Double) {
        guard let song = SongPreview.shared.song.flatMap({ lib.tracks[$0] }) else { return }
        SongPreview.shared.skip(way * (song.bpm > 0 ? 32 * 60 / song.bpm : 15))
    }
    private static func turnEffect(_ number: Int, _ by: Int) {
        guard let unit = Effects.shared.unit(number) else { return }
        let count = EffectKind.allCases.count
        SoundControls.chooseEffect(number, ((unit.kind.rawValue + by) % count + count) % count)
    }
    private static func stretchEffect(_ number: Int, _ by: Int) {
        guard let unit = Effects.shared.unit(number), let now = EffectUnit.lengths.firstIndex(of: unit.beats) else { return }
        SoundControls.effectBeats(number, EffectUnit.lengths[min(EffectUnit.lengths.count - 1, max(0, now + by))])
    }

    private func table() -> [String: Hand] {
        var all: [String: Hand] = [
            "play": .press({ $1.sounds }) { $1.playPause() },
            "cue": .hold({ $1.loaded && !$1.sounds }) { _, deck, down in if down { deck.cueDown() } else { deck.cueUp() } },
            "start": .press { $1.seek(0) },
            "sync": .press({ $1.syncOn }) { $1.toggleSync() },
            "master": .press({ $1.isMaster }) { $1.setMaster() },
            "keylock": .press({ $1.keyLock }) { $1.toggleKeyLock() },
            "quantize": .press({ $1.quantize }) { $1.toggleQuantize() },
            "slip": .press({ $1.silent.on }) { $1.toggleSlip() },
            "reverse": .press({ $1.reversal == .on }) { $1.toggleReverse() },
            "slip.reverse": .hold({ $1.reversal == .held }) { _, deck, down in deck.slipReverse(down) },
            "key.sync": .press({ $1.keySynced }) { $1.toggleKeySync() },
            "load": .press { $0.load($0.selected, to: $1.number) },
            "double": .press { Self.double($0, $1) },
            "eject": .press { $0.eject($1.number) },
            "load.previous": .press { $0.move(-1, deck: $1.number) },
            "load.next": .press { $0.move(1, deck: $1.number) },
            "seek.back": .press { if !$1.adjustLoop(by: -0.01) { $1.seek($1.position - 5) } },
            "seek.forward": .press { if !$1.adjustLoop(by: 0.01) { $1.seek($1.position + 5) } },
            "active": .press({ $0.active == $1.number }) { $0.active = $1.number },
            "active.next": .press { lib, _ in lib.active = lib.active % lib.count + 1 },
            "tempo": .slide({ [unowned self] in tempo($1) }) { [unowned self] in setTempo($1, $2) },
            "tempo.reset": .press { $1.resetPitch() },
            "tempo.up": .press { $1.stepTempo(up: true) },
            "tempo.down": .press { $1.stepTempo(up: false) },
            "bend.slower": .hold { [unowned self] _, deck, down in if down { startBend(deck, -1) } else { stopBend(deck.number) } },
            "bend.faster": .hold { [unowned self] _, deck, down in if down { startBend(deck, 1) } else { stopBend(deck.number) } },
            "key.up": .press { $1.setKey(semitones: $1.keyShift + 1) },
            "key.down": .press { $1.setKey(semitones: $1.keyShift - 1) },
            "key.reset": .press { $1.setKey(semitones: 0) },
            "jog": Hand { [unowned self] in jog($0, $1, $2) },
            "jog.bend": Hand { [unowned self] in jog($0, $1, $2) },
            "jog.search": Hand { [unowned self] in jog($0, $1, $2) },
            "jog.touch": Hand { [unowned self] in jog($0, $1, $2) },
            "memory.previous": .press { $1.memoryJump(-1) },
            "memory.next": .press { $1.memoryJump(1) },
            "memory.set": .press { $1.addMemory() },
            "memory.clear": .press { $1.removeMemory() },
            "loop": .press({ $1.loopRange != nil }) { $1.toggleLoop() },
            "reloop": .press({ $1.loopRange != nil }) { $1.reloop() },
            "loop.half": .press { $1.resizeLoop(0.5) },
            "loop.double": .press { $1.resizeLoop(2) },
            "loop.size": .step { _, deck, by in for _ in 0..<min(8, abs(by)) { deck.resizeLoop(by > 0 ? 2 : 0.5) } },
            "jump": .step { $1.jump(BeatJump.near * Double($2)) },
            "jump.back": .press { $1.jump(-BeatJump.far) },
            "jump.forward": .press { $1.jump(BeatJump.far) },
            "jump.small.back": .press { $1.jump(-BeatJump.near) },
            "jump.small.forward": .press { $1.jump(BeatJump.near) },
            "trim": .slide({ ($1.trim - Deck.trimRange.lowerBound) / 24 }) { $1.trim = Deck.trimRange.lowerBound + $2 * 24 },
            "high": Self.eq(\.high), "mid": Self.eq(\.mid), "low": Self.eq(\.low),
            "filter": .slide({ ($1.filter + 1) / 2 }) { $1.filter = $2 * 2 - 1 },
            "fader": .slide({ $1.volume }) { $1.volume = $2 },
            "channel.reset": .press { $1.resetMixer() },
            "crossfader": .slide({ ($1.crossfader + 1) / 2 }) { $1.setCrossfader($2 * 2 - 1) },
            "crossfader.curve": .slide({ _, _ in CrossCurve.saved }) { UserDefaults.standard.set($2, forKey: CrossCurve.key) },
            "filter.resonance": .slide({ _, _ in FilterPeak.saved }) { FilterPeak.save($2) },
            "browse": .step { lib, _, by in Self.pick(lib, by) },
            "browse.up": .press { lib, _ in Self.pick(lib, -1) },
            "browse.down": .press { lib, _ in Self.pick(lib, 1) },
            "browse.open": .press { lib, _ in lib.load(lib.selected, to: lib.active) },
            "playlist": .step { lib, _, by in Self.turnPage(lib, by) },
            "playlist.previous": .press { lib, _ in Self.turnPage(lib, -1) },
            "playlist.next": .press { lib, _ in Self.turnPage(lib, 1) },
            "tag": .press({ lib, _ in lib.selected.map(lib.tagged.contains) ?? false }) { lib, _ in lib.toggleTags(lib.selectedTracks) },
            "taglist": .press { lib, _ in lib.choose(TagStore.folder) },
            "undo": .press { lib, _ in lib.undo() },
            "grid.set": .press { $1.setGrid() },
            "grid.back": .press { $1.nudgeGrid(-0.001) },
            "grid.forward": .press { $1.nudgeGrid(0.001) },
            "bpm.down": .press { $1.changeBPM(-0.01) },
            "bpm.up": .press { $1.changeBPM(0.01) },
            "grid.show": .press({ $1.showGrid }) { $1.showGrid.toggle() },
            "pads": .press({ $1.showPads }) { lib, _ in for deck in lib.visible { deck.showPads.toggle() } },
            "decks": .press({ lib, _ in lib.showDecks }) { lib, _ in lib.showDecks.toggle() },
            "inspector": .press({ lib, _ in lib.inspector }) { lib, _ in lib.inspector.toggle() },
            "zoom": .step { $1.zoom($2 > 0 ? 1 : -1) },
            "zoom.in": .press { $1.zoom(1) },
            "zoom.out": .press { $1.zoom(-1) },
            "headphone.toggle": .press({ SoundControls.headphoneOn($1.number) }) { SoundControls.toggleHeadphone($1.number) },
            "headphone.mix": .slide({ _, _ in Headphones.shared.mix }) { SoundControls.headphoneMix($2) },
            "headphone.level": .slide({ _, _ in Headphones.shared.level }) { SoundControls.headphoneLevel($2) },
            "headphone.split": .press({ _, _ in Headphones.shared.apart }) { _, _ in Headphones.shared.set(apart: !Headphones.shared.apart) },
            "preview": .press({ lib, _ in SongPreview.shared.song != nil && SongPreview.shared.song == lib.selected }) { lib, _ in Self.preview(lib) },
            "preview.back": .press { lib, _ in Self.skip(lib, -1) },
            "preview.forward": .press { lib, _ in Self.skip(lib, 1) },
            "preview.level": .slide({ _, _ in SongPreview.shared.level }) { SoundControls.previewLevel($2) },
            "booth.level": .slide({ _, _ in Booth.shared.level }) { SoundControls.boothLevel($2) },
            "mic.toggle": .press({ _, _ in Microphone.shared.on }) { _, _ in Microphone.shared.toggle() },
            "mic.level": .slide({ _, _ in Microphone.shared.level }) { SoundControls.micLevel($2) },
            "mic.talkover": .press({ _, _ in Microphone.shared.over }) { _, _ in Microphone.shared.set(over: !Microphone.shared.over) },
            "effect.toggle": .press({ SoundControls.effectOn($1.number) }) { SoundControls.toggleEffect($1.number) },
            "effect.kind": .step { Self.turnEffect($1.number, $2) },
            "effect.amount": .slide({ Effects.shared.unit($1.number)?.amount ?? 0 }) { SoundControls.effectAmount($1.number, $2) },
            "effect.beats": .step { Self.stretchEffect($1.number, $2) },
            "record.toggle": .press({ _, _ in SoundControls.recording }) { _, _ in SoundControls.toggleRecording() },
        ]
        all.merge(StemCommands.hands) { $1 }
        for letter in Deck.letters {
            let key = letter.lowercased()
            all["hotcue.\(key)"] = .hold({ $1.hot[letter] != nil }) { _, deck, down in if down { deck.trigger(letter) } else { deck.release(letter) } }
            all["hotcue.set.\(key)"] = .press { $1.setHot(letter) }
            all["hotcue.clear.\(key)"] = .press { $1.clear(letter) }
        }
        let sizes = [("eighth", 0.125), ("quarter", 0.25), ("half", 0.5), ("1", 1), ("2", 2), ("4", 4), ("8", 8), ("16", 16), ("32", 32), ("64", 64)]
        for (name, beats) in sizes.dropFirst(2).dropLast() {
            all["jump.back.beats.\(name)"] = .press { $1.jump(-beats) }
            all["jump.forward.beats.\(name)"] = .press { $1.jump(beats) }
        }
        for (name, beats) in sizes {
            all["loop.beats.\(name)"] = .press({ $1.loopRange != nil && $1.loopBeats == beats }) { $1.loop(beats) }
        }
        all.merge(LoopCommands.hands) { $1 }
        return all
    }

    private static func eq(_ band: WritableKeyPath<StudioEQ, Double>) -> Hand {
        .slide({
            let level = $1.eq[keyPath: band]
            return level < 0 ? 0.5 + level / 48 : 0.5 + level / 12
        }) { $1.eq[keyPath: band] = $2 < 0.5 ? ($2 - 0.5) * 48 : ($2 - 0.5) * 12 }
    }
}

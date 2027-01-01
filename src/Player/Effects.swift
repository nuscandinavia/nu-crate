import Combine
import Foundation

enum EffectKind: Int, CaseIterable {
    case echo, reverb, echoOut, roll, flanger, delay, gate
    var name: String { ["Echo", "Reverb", "Echo Out", "Roll", "Flanger", "Delay", "Gate"][rawValue] }
}

@MainActor final class EffectUnit: ObservableObject {
    static let lengths = [0.125, 0.25, 0.5, 1, 2, 4]
    static func stamp(_ beats: Double) -> String { beats < 1 ? "1/\(Int(1 / beats))" : "\(Int(beats))" }
    static func spoken(_ beats: Double) -> String { stamp(beats) + (beats > 1 ? " beats" : " beat") }

    let number: Int
    @Published private(set) var on = false
    @Published private(set) var kind = EffectKind.echo
    @Published private(set) var beats = 1.0
    @Published private(set) var amount = 0.0
    private(set) weak var deck: Deck?
    private var watches = Set<AnyCancellable>()
    private var key: String { "studio.effect.\(number)" }
    var master: Bool { number == 0 }
    var name: String { master ? "Master" : "Deck \(number)" }

    init(_ number: Int) {
        self.number = number
        if let saved = UserDefaults.standard.array(forKey:key) as? [Double], saved.count == 3 {
            kind = EffectKind(rawValue:Int(saved[0])) ?? .echo
            beats = Self.lengths.contains(saved[1]) ? saved[1] : 1
            amount = min(1, max(0, saved[2]))
        }
        if master { push() }
    }

    func follow(_ deck: Deck) {
        let known = self.deck === deck
        self.deck = deck
        push()
        if on { engage() }
        guard !known else { return }
        watches.removeAll()
        deck.$playing.dropFirst().sink { [weak self] playing in
            if !playing, self?.kind == .echoOut { self?.set(false) }
        }.store(in:&watches)
    }
    private func push() {
        if master { StudioRack.shared.send(0, .effect, Double(kind.rawValue), beats, amount, other:4) }
        else { deck?.player?.setEffect(kind.rawValue, beats, amount) }
    }
    private func engage() {
        if master { StudioRack.shared.send(0, .engage, on ? 1 : 0, other:4) } else { deck?.player?.engage(on) }
    }
    private func change() {
        push()
        UserDefaults.standard.set([Double(kind.rawValue), beats, amount], forKey:key)
    }

    func toggle() { set(!on) }
    func set(_ on: Bool) {
        guard on != self.on, !on || master || kind != .echoOut || deck?.playing == true else { return }
        self.on = on
        engage()
    }
    func choose(_ kind: EffectKind) {
        guard kind != self.kind else { return }
        if kind == .echoOut { set(false) }
        self.kind = kind
        change()
    }
    func set(beats: Double) {
        guard let near = Self.lengths.min(by:{ abs(log2($0 / beats)) < abs(log2($1 / beats)) }), near != self.beats else { return }
        self.beats = near
        change()
    }
    func set(amount: Double) {
        guard amount.isFinite else { return }
        let next = min(1, max(0, amount))
        guard next != self.amount else { return }
        self.amount = next
        change()
    }
}

@MainActor final class Effects {
    static let shared = Effects()
    nonisolated static let shownKey = "studio.showEffects"
    let units = (0...4).map(EffectUnit.init)

    func unit(_ deck: Int) -> EffectUnit? { units.indices.contains(deck) ? units[deck] : nil }
}

@MainActor final class SoundLinks {
    static let shared = SoundLinks()
    private var tags: UInt32 = 0
    private var watches = [Int: AnyCancellable]()
    private var decks = [Int: ObjectIdentifier]()
    private var bends = [Int: (first: Double, beat: Double)]()

    func loaded(_ deck: Deck) {
        guard let player = deck.player else { return }
        tags += 1
        tapeName(tags, deck.id, deck.artist, deck.title)
        StudioRack.shared.batch {
            player.setTag(tags)
            grid(deck, deck.isMaster)
            player.setCue(Headphones.shared.cued.contains(deck.number))
            Effects.shared.unit(deck.number)?.follow(deck)
        }
        guard decks[deck.number] != ObjectIdentifier(deck) else { return }
        decks[deck.number] = ObjectIdentifier(deck)
        watches[deck.number] = deck.$revision.combineLatest(deck.$isMaster).dropFirst().sink { [weak self, weak deck] _, lead in
            if let deck { self?.grid(deck, lead) }
        }
    }
    private func grid(_ deck: Deck, _ lead: Bool) {
        let line = deck.tempo?.tangent(deck.position) ?? (first:deck.first, beat:deck.beat)
        bends[deck.number] = line
        deck.player?.setGrid(first:line.first, beat:deck.gridded ? line.beat : 0, lead:lead)
    }
    func bend(_ deck: Deck, fresh: Bool = false) {
        guard let tempo = deck.tempo, let last = bends[deck.number] else { return }
        let line = tempo.tangent(deck.position)
        if fresh || abs(line.beat - last.beat) > 1e-7 || abs((line.first - last.first).remainder(dividingBy:line.beat)) > 0.001 { grid(deck, deck.isMaster) }
    }
}

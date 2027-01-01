import Combine
import Foundation
import QuartzCore

@MainActor final class StemDeck: ObservableObject {
    enum Stage: Equatable { case none, making(Double), ready, missing }
    static let glide = 0.14

    private weak var deck: Deck?
    @Published private(set) var on = [true, true, true, true]
    @Published private(set) var solo = Set<StemPart>()
    @Published private(set) var levels = [1.0, 1, 1, 1]
    @Published private(set) var effects = Set<StemPart>()
    @Published private(set) var stage = Stage.none
    @Published private(set) var live = false
    @Published private(set) var kick: Int?
    private var muted = [StemPart: Int](), only = [StemPart: Int]()
    private var sent = [1.0, 1, 1, 1]
    private var book: StemBook?
    private var from = StemLevels.full, goal = StemLevels.full, since = 0.0
    private var asked = -10.0
    nonisolated private static let reading = DispatchQueue(label:"nu.studio.stems.book", qos:.userInitiated)
    let looks = PassthroughSubject<Void, Never>(), grown = PassthroughSubject<Void, Never>()

    init(_ deck: Deck) {
        self.deck = deck
        Stems.shared.join(self)
    }

    var path: String { deck?.path ?? "" }
    var position: Double { deck?.position ?? 0 }
    var cues: [Double] { deck?.hot.keys.sorted().compactMap { deck?.hot[$0] } ?? [] }
    var playing: Bool { deck?.playing ?? false }
    var clock: StudioClock? { deck?.clock }
    var beat: Double { deck?.beat ?? 0.5 }
    var wave: ObjectIdentifier? { book.map(ObjectIdentifier.init) }
    private var peaks: (book: ObjectIdentifier, stage: Stage, values: [Float])?

    private func gain(_ part: StemPart, _ book: StemBook, _ bands: WaveBands) -> Float {
        let own = ObjectIdentifier(book)
        if let peaks, peaks.book == own, peaks.stage == stage { return peaks.values[part.rawValue] }
        let columns = 1200, step = Double(book.frames) / book.rate / Double(columns)
        let tops = StemPart.allCases.map { part -> Float in
            let all = (book.outline(part, bands, from:0, step:step, columns:columns) ?? []).filter { $0 > 0 }.sorted()
            return all.isEmpty ? 0 : all[min(all.count - 1, all.count * 97 / 100)]
        }
        let least = max(0.02, (tops.max() ?? 0) * 0.3), values = tops.map { 0.94 / max(least, $0) }
        peaks = (own, stage, values)
        return values[part.rawValue]
    }
    func outline(_ part: StemPart, from: Double, step: Double, columns: Int) -> (values: [Float], whole: Bool)? {
        guard let book, let bands = deck?.bands, let raw = book.outline(part, bands, from:from - step, step:step, columns:columns + 2) else { return nil }
        let gain = gain(part, book, bands)
        let values = (1...columns).map { n -> Float in
            let sum: Float = raw[n - 1] + 2 * raw[n] + raw[n + 1]
            return min(1, sum * gain / 4)
        }
        return (values, stage == .ready || book.has(max(0, from), Double(columns) * step))
    }
    var usable: Bool { live && Stems.shared.on }
    var slot: Int? { deck?.player?.slot }
    var number: Int { deck?.number ?? 0 }

    func feel(_ slot: Int?) {
        let next = slot.flatMap(Stems.shared.number)
        if next != kick { kick = next }
    }
    var changed: Bool { on.contains(false) || !solo.isEmpty || levels.contains { $0 != 1 } }

    func heard(_ part: StemPart) -> Bool {
        let alone = solo.union(only.keys)
        return (alone.isEmpty ? on[part.rawValue] : alone.contains(part)) && muted[part] == nil
    }
    private func off(_ part: StemPart) -> Bool { solo.isEmpty ? !on[part.rawValue] : !solo.contains(part) }
    func level(_ part: StemPart) -> Double { off(part) ? 0 : levels[part.rawValue] }
    private func knob(_ part: StemPart) -> Double {
        guard EQMode.saved == .stems, let eq = deck?.eq else { return 1 }
        return MixKernel.gain(isoDecibels(part == .vocals ? eq.high : part == .drums ? eq.low : eq.mid))
    }
    static func gain(_ level: Double) -> Double { level <= 0 ? 0 : level >= 1 ? 1 : MixKernel.gain(MixKernel.faderDB(level)) }
    func gain(_ part: StemPart) -> Double {
        guard Stems.shared.on, heard(part) else { return Stems.shared.on ? 0 : 1 }
        return Self.gain(levels[part.rawValue]) * knob(part)
    }

    func push(quick: Bool = true) {
        let next = StemPart.allCases.map(gain)
        if next != sent {
            sent = next
            if let player = deck?.player {
                StudioRack.shared.batch { for part in StemPart.allCases { player.setPart(part.rawValue, next[part.rawValue], quick:quick) } }
            }
        }
        aim()
    }
    private func aim() {
        let next = book == nil ? .full : StemLevels(sent.map(Float.init))
        guard next != goal else { return }
        from = seen()
        (goal, since) = (next, CACurrentMediaTime())
        looks.send()
    }
    private func seen() -> StemLevels {
        let t = Float(min(1, max(0, (CACurrentMediaTime() - since) / Self.glide)))
        return t >= 1 ? goal : from + (goal - from) * (t * (2 - t))
    }
    var gliding: Bool { CACurrentMediaTime() - since < Self.glide }
    var look: StemLook? {
        guard let book, goal != .full || gliding else { return nil }
        return StemLook(book:book, levels:seen())
    }

    func toggle(_ part: StemPart) { toggle([part]) }
    func toggle(_ parts: [StemPart]) {
        guard Stems.shared.on else { return }
        let alone = !solo.isEmpty
        var next = alone ? StemPart.allCases.map(solo.contains) : on
        let off = parts.allSatisfy { next[$0.rawValue] }
        for part in parts { next[part.rawValue] = !off }
        solo = []
        on = alone && !next.contains(true) ? [true, true, true, true] : next
        push()
    }
    func set(_ part: StemPart, on: Bool) {
        guard Stems.shared.on, self.on[part.rawValue] != on || !solo.isEmpty else { return }
        solo = []
        self.on[part.rawValue] = on
        push()
    }
    func toggleSolo(_ part: StemPart, adding: Bool = false) { toggleSolo([part], adding:adding) }
    func toggleSolo(_ parts: Set<StemPart>, adding: Bool = false) {
        guard Stems.shared.on else { return }
        if solo.isSuperset(of:parts) { solo.subtract(parts) } else { solo = adding ? solo.union(parts) : parts }
        push()
    }
    func set(_ part: StemPart, level: Double) {
        guard Stems.shared.on, level.isFinite else { return }
        let next = min(1, max(0, level))
        guard self.level(part) != next else { return }
        if off(part) || next == 0 {
            if !solo.isEmpty { (on, solo) = (StemPart.allCases.map(solo.contains), []) }
            on[part.rawValue] = next > 0
        }
        levels[part.rawValue] = next > 0 ? next : 1
        push(quick:false)
    }
    func hold(_ part: StemPart, mute: Bool, down: Bool) {
        guard Stems.shared.on || !down else { return }
        func count(_ held: inout [StemPart: Int]) {
            let next = (held[part] ?? 0) + (down ? 1 : -1)
            held[part] = next > 0 ? next : nil
        }
        if mute { count(&muted) } else { count(&only) }
        objectWillChange.send()
        push()
    }
    func releaseHolds() {
        guard !muted.isEmpty || !only.isEmpty else { return }
        objectWillChange.send()
        (muted, only) = ([:], [:])
        push()
    }
    func toggleEffect(_ part: StemPart) { toggleEffect([part]) }
    func toggleEffect(_ parts: Set<StemPart>) {
        guard Stems.shared.on else { return }
        if effects.isSuperset(of:parts) { effects.subtract(parts) } else { effects.formUnion(parts) }
        pushEffects()
    }
    private var mask: UInt8 { Stems.shared.on ? effects.reduce(0) { $0 | 1 << UInt8($1.rawValue) } : 0 }
    private func pushEffects() { deck?.player?.setPartEffect(mask) }

    var instrumental: Bool { solo.isEmpty && on == [false, true, true, true] }
    var acapella: Bool { solo == [.vocals] || solo.isEmpty && on == [true, false, false, false] }
    func toggleInstrumental() { choose(instrumental ? [true, true, true, true] : [false, true, true, true]) }
    func toggleAcapella() { choose(acapella ? [true, true, true, true] : [true, false, false, false]) }
    func choose(_ next: [Bool]) {
        guard Stems.shared.on, next.count == 4 else { return }
        solo = []
        on = next
        push()
    }
    func reset(_ part: StemPart) {
        guard Stems.shared.on else { return }
        solo.remove(part)
        on[part.rawValue] = true
        levels[part.rawValue] = 1
        push()
    }
    func reset() {
        plain()
        effects = []
        push()
        pushEffects()
    }
    private func plain() {
        if on.contains(false) { on = [true, true, true, true] }
        if !solo.isEmpty { solo = [] }
        if levels.contains(where:{ $0 != 1 }) { levels = [1, 1, 1, 1] }
        (muted, only) = ([:], [:])
    }

    func clear() {
        plain()
        deck?.player?.reel?.stems = nil
        book = nil
        (from, goal, since) = (.full, .full, 0)
        asked = -10
        if stage != .none { stage = .none }
        if live { live = false }
        feel(nil)
        sent = [1, 1, 1, 1]
    }
    func loaded() {
        guard Stems.shared.on, !path.isEmpty else { return }
        push(quick:false)
        if mask != 0 { pushEffects() }
        stage = .making(0)
        Stems.shared.want(self)
    }
    func mirror(_ other: StemDeck) {
        guard Stems.shared.on else { return }
        (on, solo, levels) = (other.on, other.solo, other.levels)
        if book == nil, let known = other.book { attach(known) }
        if let from = other.deck?.player?.reel?.stems { deck?.player?.reel?.stems?.copy(from:from) }
        (stage, live) = (other.stage, other.live)
        sent = [-1, -1, -1, -1]
        push(quick:false)
        since = 0
        pushEffects()
    }

    func switched(_ now: Bool) {
        if now {
            if deck?.loaded == true { loaded() }
            return
        }
        plain()
        sent = [-1, -1, -1, -1]
        push(quick:false)
        pushEffects()
        let reel = deck?.player?.reel?.stems
        DispatchQueue.main.asyncAfter(deadline:.now() + 0.4) { [weak self] in
            guard let self, !Stems.shared.on else { return }
            guard let owner = deck?.player?.reel, owner.stems === reel else { return }
            withExtendedLifetime(owner) { reel?.empty() }
            owner.stems = nil
            book = nil
        }
        stage = .none
        live = false
    }

    private func attach(_ book: StemBook) {
        self.book = book
        guard let reel = deck?.player?.reel, reel.stems == nil, let stems = StemReel(reel, book) else { return }
        stems.damaged = { [weak self] in
            guard let self, Stems.shared.on else { return }
            Stems.shared.mend(path)
        }
        reel.stems = stems
        aim()
    }
    func progress(_ file: String, whole: Bool) {
        guard Stems.shared.on, deck?.loaded == true else { return }
        let known = book, path = path
        Self.reading.async {
            let next = known ?? StemBook(file)
            let count = next?.refresh() ?? 0
            DispatchQueue.main.async { [weak self] in
                guard let self, let next, self.path == path, Stems.shared.on else { return }
                if book == nil { attach(next) }
                guard book === next else { return known == nil ? progress(file, whole:whole) : () }
                if whole, count < next.chunks { Stems.shared.mend(path) }
                deck?.player?.reel?.stems?.again()
                if goal != .full { looks.send() }
                grown.send()
                arrived(count, next.chunks)
            }
        }
    }
    private func arrived(_ done: Int, _ all: Int) {
        let next = done >= all && all > 0 ? Stage.ready : .making(all > 0 ? Double(done) / Double(all) : 0)
        if stage != next { stage = next }
        check()
    }
    func failed() {
        guard stage != .ready else { return }
        stage = .missing
        check()
    }
    func gone() {
        guard deck?.loaded == true, Stems.shared.on else { return }
        deck?.player?.reel?.stems = nil
        book = nil
        aim()
        stage = .making(0)
        asked = -10
        Stems.shared.want(self)
    }
    func check() {
        let next = stage == .ready || book?.has(position, 2) == true
        if live != next { live = next }
        guard case .making = stage, !live, abs(position - asked) > 4 else { return }
        Stems.shared.want(self)
    }
    func wanted(at time: Double) { asked = time }

    func bent(_ detail: SampleDetail.Window) -> [[Float]]? {
        guard let look, let stems = deck?.player?.reel?.stems, let data = detail.buffer.floatChannelData else { return nil }
        let from = Int(detail.lo - detail.first), count = Int(detail.hi - detail.lo), last = Int(detail.buffer.format.channelCount) - 1
        var left = Array(UnsafeBufferPointer(start:data[0] + from, count:count))
        var right = Array(UnsafeBufferPointer(start:data[last] + from, count:count))
        stems.bend(Int(detail.lo), look.levels, &left, &right)
        return [left, right]
    }
}

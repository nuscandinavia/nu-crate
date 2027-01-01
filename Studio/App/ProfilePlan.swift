import Foundation

struct ProfileTrack {
    let bpm: Double
    let bars: Int
    let anchors, extensions: [String: Int]
    let vocals: [Range<Int>]

    var bar: Double { 240 / bpm }
    static let example = ProfileTrack(bpm: 174, bars: 180, anchors: ["drop1": 48, "drop2": 116, "outro": 148],
                                      extensions: ["drop2": 4], vocals: [32..<48, 80..<96])
}

struct ProfilePlan: Equatable {
    var hot = [String: Int]()
    var memory = [Int]()
    var leads = [String: Range<Int>]()

    init(_ profile: CueProfile, on track: ProfileTrack) {
        let inside = 0..<track.bars
        var close = Set<String>()
        for rule in profile.hot {
            guard let anchor = rule.anchor, let at = track.anchors[anchor] ?? Self.tail(rule, track), inside.contains(at) else { continue }
            hot[rule.slot] = at
            if let gap = rule.apart, let other = rule.after.flatMap({ hot[$0] }), at - other <= gap { close.insert(rule.slot) }
            if let extra = track.extensions[anchor], profile.extensions.contains(extra) { leads[rule.slot] = at - extra..<at }
        }
        for _ in profile.hot {
            for rule in profile.hot where hot[rule.slot] == nil {
                guard let from = rule.from, let base = hot[from], let bars = rule.bars else { continue }
                let start = rule.extended == true ? leads[from]?.lowerBound ?? base : base
                let near = start + bars < 0, at = start + (near ? rule.short ?? bars : bars), other = rule.after.flatMap { hot[$0] }
                guard inside.contains(at), at > other ?? -1 else { continue }
                hot[rule.slot] = at
                if near && rule.marker == true || at - (other ?? -.max / 2) <= rule.apart ?? 0 { close.insert(rule.slot) }
            }
        }
        memory = Self.fill(profile, hot, leads, track.bars)
        hot = hot.filter { !close.contains($0.key) }
    }

    private static func tail(_ rule: CueProfile.Hot, _ track: ProfileTrack) -> Int? {
        guard rule.anchor == "outro", let tail = rule.tail, let last = track.anchors["drop2"] ?? track.anchors["drop1"] else { return nil }
        let at = last + max(0, track.bars - tail - last) / 8 * 8
        return at - last > rule.apart ?? 0 ? at : nil
    }

    private static func fill(_ profile: CueProfile, _ hot: [String: Int], _ leads: [String: Range<Int>], _ bars: Int) -> [Int] {
        let rule = profile.memory, phrase = profile.phrase
        let extensions = leads.values.map(\.lowerBound)
        var marks = Set((rule.onHotCues ? Array(hot.values) : []) + (rule.onExtensions ? extensions : []))
        let parts = Set(hot.values).union(extensions).sorted()
        var offers = [(rank: Int, at: Int)]()
        if rule.fill.contains(phrase), let first = parts.first {
            offers = stride(from: first - phrase, through: 0, by: -phrase).map { (80, $0) }
            for (a, b) in zip(parts, parts.dropFirst() + [bars]) {
                for at in stride(from: a + phrase, to: b, by: phrase) where b - at >= phrase / 2 {
                    offers.append((60 + (at == a + phrase ? 10 : 0) + (at == b - phrase ? 6 : 0), at))
                }
            }
        }
        for offer in offers.sorted(by: { ($1.rank, $0.at) < ($0.rank, $1.at) }) where marks.count < rule.limit { marks.insert(offer.at) }
        for step in rule.fill {
            while marks.count < rule.limit {
                let now = marks.sorted()
                let near = Set(now.flatMap { [$0 - step, $0 + step] }).sorted()
                let free = near.filter { at in
                    guard at >= 0, at <= bars - min(step, 4), !now.contains(where: { abs($0 - at) < step }) else { return false }
                    return !leads.values.contains { $0.contains(at) }
                }
                let gaps = free.map { at -> Int in (now.first { $0 > at } ?? bars) - (now.last { $0 < at } ?? 0) }
                guard let widest = gaps.max(), let next = gaps.firstIndex(of: widest) else { break }
                marks.insert(free[next])
            }
        }
        return Array(marks.sorted().prefix(rule.limit))
    }

    func voiced(_ at: Int, among cues: [Int], on track: ProfileTrack) -> Bool {
        let end = cues.filter { $0 > at }.min() ?? track.bars
        return track.vocals.contains { $0.overlaps(at..<max(at + 1, end)) }
    }
}

struct ProfilePlace: Identifiable {
    let cue: CueProfile.Hot
    let at: Int
    let set: Bool
    var id: String { cue.slot }
}

extension ProfilePlan {
    func places(_ profile: CueProfile, on track: ProfileTrack) -> [ProfilePlace] {
        let drop = profile.lastDrop.flatMap { hot[$0] }
        return profile.hot.compactMap { cue in
            if let at = hot[cue.slot] { return ProfilePlace(cue: cue, at: at, set: true) }
            guard cue.anchor == "personal", let drop, drop + profile.phrase < track.bars else { return nil }
            return ProfilePlace(cue: cue, at: drop + profile.phrase, set: false)
        }.sorted { $0.at < $1.at }
    }
}

struct ProfileStep: Equatable {
    let title, detail: String
    let slots: [String]
}

extension CueProfile {
    var steps: [ProfileStep] {
        let drops = hot.filter { $0.anchor?.hasPrefix("drop") == true }.map(\.slot)
        let outro = hot.filter { $0.anchor == "outro" }.map(\.slot)
        let chains = drops.map { ($0, chain(from: $0)) }.filter { !$0.1.isEmpty }
        let tail = hot.first { $0.anchor == "outro" }?.tail
        let several = memory.fill.isEmpty ? "" : ", then gaps"
        return [
            ProfileStep(title: "Drop detection", detail: "\(list(drops)) · first beat of \(drops.count == 1 ? "the drop" : "each drop")", slots: drops),
            ProfileStep(title: "\(phrase)-bar count-back",
                        detail: chains.map { "\(list($0.1)) from \($0.0)" }.joined(separator: " · "),
                        slots: chains.flatMap(\.1)),
            ProfileStep(title: "Outro",
                        detail: "\(list(outro)) · first beat of the outro" + (tail.map { " or \($0) bars before the end" } ?? ""), slots: outro),
            ProfileStep(title: "Memory cues", detail: "Max \(memory.limit) · hot cues first\(several)", slots: [])
        ].filter { !$0.slots.isEmpty || $0.title == "Memory cues" && memory.limit > 0 }
    }

    var lastDrop: String? { (hot.first { $0.anchor == "drop2" } ?? hot.first { $0.anchor == "drop1" })?.slot }
    func step(of slot: String) -> Int {
        (steps.firstIndex { $0.slots.contains(slot) } ?? steps.firstIndex { $0.slots.contains { cue in hot.contains { $0.slot == cue && $0.anchor == "outro" } } } ?? steps.count - 1) + 1
    }

    func rule(_ cue: Hot) -> String {
        if let from = cue.from, let bars = cue.bars {
            let near = cue.marker == true ? "" : cue.short.map { ", \(abs($0)) with a short intro" } ?? ""
            let distance = "\(abs(bars)) bars \(bars < 0 ? "before" : "after") \(from)" + near
            let marker = cue.marker == true ? cue.short.map { " · short intro: memory cue \(abs($0)) bars before \(from)" } ?? "" : ""
            let longer = extensions.map(String.init).formatted(.list(type: .or).locale(Locale(identifier: "en_US")))
            if cue.extended == true, !extensions.isEmpty { return distance + ", +\(longer) in a long build" + marker + left(cue) }
            return distance + marker + left(cue)
        }
        switch cue.anchor {
        case "drop1": return "First beat of the first drop"
        case "drop2": return "First beat of the last drop"
        case "outro": return "First beat of the outro" + (cue.tail.map { " or \($0) bars before the end" } ?? "") + left(cue)
        default: return lastDrop.map { "After \($0)" } ?? ""
        }
    }

    private func left(_ cue: Hot) -> String {
        let near = cue.after.map { other in cue.apart.map { "within \($0) bars of \(other)" } ?? "before \(other)" }
        let all = [near, cue.needs == "break" ? "without a break" : nil].compactMap { $0 }
        return all.isEmpty ? "" : " · omitted \(all.joined(separator: " or "))"
    }

    private func chain(from slot: String) -> [String] {
        hot.filter { $0.from == slot }.flatMap { [$0.slot] + chain(from: $0.slot) }
    }
    private func list(_ slots: [String]) -> String { slots.formatted(.list(type: .and).locale(Locale(identifier: "en_US"))) }
}

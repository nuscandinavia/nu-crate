import Foundation

@MainActor enum StemCommands {
    typealias Hand = MidiCommands.Hand
    private static let groups: [(String, [StemPart])] = StemPart.allCases.map { ($0.word, [$0]) } + [("music", [.melody, .bass])]

    private static func lamp(_ value: @escaping (Library, Deck) -> Bool, _ run: @escaping (Library, Deck) -> Void) -> Hand {
        Hand(value: { lib, deck in !Stems.shared.on ? .nan : deck.stems.usable && value(lib, deck) ? 1 : 0 }) { lib, deck, act in
            if act.gesture == MidiAct.press, deck.stems.usable { run(lib, deck) }
        }
    }
    private static func press(_ run: @escaping (Library, Deck) -> Void) -> Hand {
        .press { lib, deck in if deck.stems.usable { run(lib, deck) } }
    }
    private static func held(_ parts: [StemPart], mute: Bool) -> Hand {
        .hold { _, deck, down in
            guard deck.stems.usable || !down else { return }
            for part in parts { deck.stems.hold(part, mute: mute, down: down) }
        }
    }
    private static func knob(_ band: WritableKeyPath<StudioEQ, Double>) -> Hand {
        Hand(value: { _, deck in
            guard EQMode.saved == .stems else { return .nan }
            let level = deck.eq[keyPath: band]
            return level < 0 ? 0.5 + level / 48 : 0.5 + level / 12
        }) { _, deck, act in
            guard act.gesture == MidiAct.value, EQMode.saved == .stems else { return }
            deck.eq[keyPath: band] = act.value < 0.5 ? (act.value - 0.5) * 48 : (act.value - 0.5) * 12
        }
    }

    static func split(_ lib: Library, _ deck: Deck, _ parts: [StemPart]) {
        let number = Stems.partner(deck.number)
        guard deck.stems.usable, number <= lib.count, lib.song(on: deck) != nil, lib.load(deck.id, to: number) else { return }
        let to = lib.units[number - 1]
        to.double(from: deck)
        to.stems.choose(StemPart.allCases.map(parts.contains))
        deck.stems.choose(StemPart.allCases.map { deck.stems.heard($0) && !parts.contains($0) })
        lib.active = deck.number
    }

    static let hands: [String: Hand] = {
        var all: [String: Hand] = [
            "stem.instrumental": lamp({ $1.stems.instrumental }) { $1.stems.toggleInstrumental() },
            "stem.acapella": lamp({ $1.stems.acapella }) { $1.stems.toggleAcapella() },
            "stem.reset": .press { $1.stems.reset() },
            "stem.knobs": Hand(value: { _, _ in !Stems.shared.on ? .nan : EQMode.saved == .stems ? 1 : 0 }) { _, _, act in
                guard act.gesture == MidiAct.press, Stems.shared.on else { return }
                UserDefaults.standard.set((EQMode.saved == .stems ? EQMode.standard : .stems).rawValue, forKey: EQMode.key)
            },
            "stem.knob.vocals": knob(\.high), "stem.knob.music": knob(\.mid), "stem.knob.drums": knob(\.low),
        ]
        for (name, parts) in groups {
            all["stem.\(name)"] = lamp({ _, deck in parts.allSatisfy(deck.stems.heard) }) { $1.stems.toggle(parts) }
            all["stem.solo.\(name)"] = lamp({ $1.stems.solo.isSuperset(of: parts) }) { $1.stems.toggleSolo(Set(parts)) }
            all["stem.mute.\(name)"] = held(parts, mute: true)
            all["stem.only.\(name)"] = held(parts, mute: false)
            all["stem.fx.\(name)"] = lamp({ $1.stems.effects.isSuperset(of: parts) }) { $1.stems.toggleEffect(Set(parts)) }
            all["stem.double.\(name)"] = press { split($0, $1, parts) }
        }
        for part in StemPart.allCases {
            all["stem.level.\(part.word)"] = Hand(value: { _, deck in Stems.shared.on ? deck.stems.level(part) : .nan }) { _, deck, act in
                if act.gesture == MidiAct.value, deck.stems.usable { deck.stems.set(part, level: act.value) }
            }
        }
        return all
    }()
}

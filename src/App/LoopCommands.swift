import Foundation

@MainActor enum LoopCommands {
    static var hands: [String: MidiCommands.Hand] {
        [
            "loop.in": press({ $1.startLit }) { $0.loopStart($1, at: $2) },
            "loop.out": press({ $1.endLit }) { $0.loopEnd($1, at: $2) },
            "loop.out.exit": press({ $1.loopRange != nil }) { $0.loopEndExit($1, at: $2) },
            "loop.in.out": press({ $1.startLit }) { $0.loopStartEnd($1, at: $2) },
        ]
    }

    static func turns(_ deck: Deck, _ act: MidiAct) -> Bool {
        guard deck.adjustsLoop else { return false }
        switch act.gesture {
        case MidiAct.scratch, MidiAct.bend, MidiAct.search: _ = deck.adjustLoop(by: act.value * 1.8)
        case MidiAct.press: break
        default: return false
        }
        return true
    }

    private static func press(_ lit: @escaping (Library, Deck) -> Bool, _ run: @escaping (Deck, Bool, UInt64) -> Void) -> MidiCommands.Hand {
        MidiCommands.Hand(value: { lit($0, $1) ? 1 : 0 }) { _, deck, act in
            if act.gesture <= MidiAct.release { run(deck, act.gesture == MidiAct.press, act.time) }
        }
    }
}

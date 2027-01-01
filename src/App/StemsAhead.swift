import SwiftUI
import StudioKit

extension Library {
    static let stemsAhead = 24

    func followStems() {
        Stems.shared.next = { [weak self] in self?.nextStems() ?? [] }
        Stems.shared.told = { [weak self] in self?.hint($0) }
        Stems.shared.turned = { KeyboardPlans.shared.rest("stem", !$0) }
        Stems.shared.split = { [weak self] number, part in
            if let self { StemCommands.split(self, units[number - 1], [part]) }
        }
        Stems.shared.map = { [weak self] number, name in
            MidiPick.wanted = MidiPick(name: name, deck: number)
            SettingsPage.wanted = .controllers
            self?.settings()
        }
    }

    func nextStems() -> [String] {
        let decked = visible.map(\.id).filter { !$0.isEmpty }
        var next = [String]()
        for id in decked {
            guard let at = rows.firstIndex(of: id) else { continue }
            next += (at + 1..<min(rows.count, at + 6)).map { rows[$0] }
            if at > 0 { next.append(rows[at - 1]) }
        }
        next += tagList.filter { !playedSet.contains($0) }
        var seen = Set(decked)
        return Array(next.filter { seen.insert($0).inserted }.compactMap { tracks[$0]?.path }.filter { !$0.isEmpty }.prefix(Self.stemsAhead))
    }

    func prepareStems(_ ids: [String]) {
        Stems.shared.prepare(ids.compactMap { tracks[$0]?.path }.filter { !$0.isEmpty })
    }
}

struct PrepareStems: View {
    let lib: Library
    let ids: [String]
    @ObservedObject private var stems = Stems.shared

    var body: some View {
        if stems.on { Button("Prepare stems") { lib.prepareStems(ids) }.disabled(ids.isEmpty) }
    }
}

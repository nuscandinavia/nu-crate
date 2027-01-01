import Foundation

struct KeySteps {
    private var loose = Set<String>()

    mutating func forget(_ ids: [String]) { loose.subtract(ids) }

    mutating func place(_ keys: [Revision], since: Date, in steps: inout [[Revision]]) -> [Revision] {
        keys.filter { key in
            let id = key.original.id
            let fits = { (row: Revision) in row.original.id == id && row.analysis && row.date >= since && row.proposed.uuid == key.original.uuid && row.proposed.key == key.original.key }
            guard let step = steps.lastIndex(where: { $0.contains(where: fits) }), let at = steps[step].firstIndex(where: fits) else {
                loose.insert(id)
                return true
            }
            let row = steps[step][at]
            var after = row.proposed
            after.key = key.proposed.key
            steps[step][at] = Revision(date: row.date, action: row.action, original: row.original, proposed: after)
            return false
        }
    }

    mutating func gather(in steps: inout [[Revision]]) -> [Int] {
        guard !loose.isEmpty, let top = steps.indices.last else { return [] }
        var spent = Set<Int>()
        for at in steps[top].indices where loose.remove(steps[top][at].original.id) != nil {
            let row = steps[top][at]
            let fits = { (key: Revision) in key.original.id == row.original.id && key.action.hasPrefix(FoundKey.action) && key.original.uuid == row.original.uuid && key.proposed.key == row.original.key }
            guard let step = steps[..<top].lastIndex(where: { $0.contains(where: fits) }), let from = steps[step].firstIndex(where: fits) else { continue }
            var before = row.original
            before.key = steps[step].remove(at: from).original.key
            steps[top][at] = Revision(date: row.date, action: row.action, original: before, proposed: row.proposed)
            if steps[step].isEmpty { spent.insert(step) }
        }
        return spent.sorted(by: >)
    }
}

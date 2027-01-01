import Foundation

@main struct CueKernelTests {
    static func main() {
        precondition(CueKernel.camelot("F♯m") == "11A")
        precondition(CueKernel.camelot("1m") == "8A")
        precondition(CueKernel.camelot("E♭ major", shift: -3) == "8B")
        precondition(CueKernel.camelot("A minor", shift: 1) == "3A")
        precondition(CueKernel.camelot("11b", shift: Int.min) == CueKernel.camelot("11B", shift: Int.min % 12))
        precondition(CueKernel.camelot("13A") == nil)
        precondition(CueKernel.relation("C#", master: "Db") == 1)
        precondition(CueKernel.relation("Am", master: "8B") == 2)
        precondition(CueKernel.relation("1A", master: "12A") == 3)
        precondition(CueKernel.relation("", master: "") == 0)
        precondition(CueKernel.relation("12A", master: "1B") == 0)
        let p = CueKernel.plan(bpm: 120, first: 0, duration: 400, hot: ["A": 32,"B": 64,"C": 96,"E": 256,"H": 352], memory: [], slot: "C", at: 64, vocals: [[48,64]])!
        precondition(p.hot["A"] == 0 && p.hot["C"] == 64 && p.hot["B"] == 32)
        precondition(p.memory.count == 10 && p.pinkHot == ["B"] && p.pinkMemory == [48])
        let q = CueKernel.sync(master: 16.5, masterFirst: 0, masterBPM: 120, follower: 40, followerFirst: 0, followerBPM: 150)!
        precondition(abs(q.position - 40.4) < 1e-8 && q.rate == 0.8)
        print("Swift → Rust checks passed")
    }
}

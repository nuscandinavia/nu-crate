import Foundation

@_silgen_name("nu_tempo_rekordbox")
private func tempoRekordbox(_ home: UnsafePointer<UInt8>?, _ length: Int, _ limits: UnsafeMutablePointer<Int>?) -> Bool
@_silgen_name("nu_tempo_repair")
private func tempoRepair(_ limits: UnsafeMutablePointer<Int>?)
@_silgen_name("nu_tempo_counted")
private func tempoCounted(_ bpm: Double, _ low: Int, _ high: Int) -> Double

enum TempoRange {
    static let low = "studio.analysis.bpm.low", high = "studio.analysis.bpm.high"
    static let limits = 48...255
    static let least = 10
    nonisolated(unsafe) static var home: URL? = CommandLine.arguments.contains("--preview") ? nil : FileManager.default.homeDirectoryForCurrentUser
    static var rekordbox: ClosedRange<Int>? {
        guard let home else { return nil }
        let path = Array(home.path.utf8)
        var found = [0, 0]
        return tempoRekordbox(path, path.count, &found) ? found[0]...found[1] : nil
    }
    static var usual: ClosedRange<Int> { rekordbox ?? 70...180 }
    static var own: Bool { UserDefaults.standard.integer(forKey: low) > 0 && UserDefaults.standard.integer(forKey: high) > 0 }
    static var current: ClosedRange<Int> {
        guard own else { return usual }
        var found = [UserDefaults.standard.integer(forKey: low), UserDefaults.standard.integer(forKey: high)]
        tempoRepair(&found)
        return found[0]...found[1]
    }
    static var pair: [Int] { let range = current; return [range.lowerBound, range.upperBound] }
    static func counted(_ bpm: Double, in range: ClosedRange<Int>) -> Double { tempoCounted(bpm, range.lowerBound, range.upperBound) }
}

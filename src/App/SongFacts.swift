import Foundation

extension Song {
    var unnamed: Bool {
        guard untitled == true else { return false }
        let name = fileName
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return title == name }
        return title == String(name[..<dot])
    }
    var reach: Double { duration > 0 ? duration + 1 : 86_401 }
    var clock: String { duration > 0 ? StudioInk.clock(Int(duration)) : "" }
}

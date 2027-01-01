import SwiftUI
import StudioKit

enum BrowserRating {
    static func target(old: Int, star: Int) -> Int { old == star ? 0 : star }
}

extension Library {
    func rate(_ ids: [String], _ stars: Int) {
        patchInfo(ids: ids) { $0.rating = stars }
    }
}

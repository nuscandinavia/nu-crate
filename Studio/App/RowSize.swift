import Foundation

enum RowSize: Int, CaseIterable {
    case compact = 35, regular = 41, larger = 49

    static let key = "studio.rowHeight"
    static let initial = RowSize.compact.rawValue

    var name: String {
        switch self {
        case .compact: "Compact"
        case .regular: "Regular"
        case .larger: "Larger"
        }
    }

    static func next(from height: Int, larger: Bool) -> RowSize? {
        larger ? allCases.first { $0.rawValue > height } : allCases.last { $0.rawValue < height }
    }
    static var height: Int { UserDefaults.standard.object(forKey: key) as? Int ?? initial }

    @discardableResult static func step(larger: Bool) -> Bool {
        guard let next = next(from: height, larger: larger) else { return false }
        UserDefaults.standard.set(next.rawValue, forKey: key)
        return true
    }
}

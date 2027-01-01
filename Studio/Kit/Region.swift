import Foundation

public enum Region {
    public static func settle() {
        let mac = UserDefaults.standard, own = Locale(identifier: mac.string(forKey: "AppleLocale") ?? "en_US")
        var parts = Locale.Components(identifier: monthFirst(own) ? "en_US" : "en_001")
        parts.hourCycle = mac.bool(forKey: "AppleICUForce24HourTime") ? .zeroToTwentyThree : mac.bool(forKey: "AppleICUForce12HourTime") ? .oneToTwelve : own.hourCycle
        parts.firstDayOfWeek = own.firstDayOfWeek
        var words = mac.volatileDomain(forName: UserDefaults.argumentDomain)
        words["AppleLocale"] = Locale(components: parts).identifier
        words["AppleICUNumberSymbols"] = ["0": ".", "1": "\u{a0}"]
        mac.setVolatileDomain(words, forName: UserDefaults.argumentDomain)
    }

    public static func monthFirst(_ own: Locale = .current) -> Bool {
        let region = own.region?.identifier ?? "US"
        return DateFormatter.dateFormat(fromTemplate: "yMMMd", options: 0, locale: Locale(identifier: "en_" + region))?.hasPrefix("M") ?? true
    }

    public static func spaced(_ digits: String) -> String {
        let whole = digits.prefix { $0 != "." }, first = whole.first == "-" ? 1 : 0, count = whole.count - first
        guard count > 3 else { return digits }
        var out = ""
        for (n, digit) in whole.enumerated() {
            if n > first, (count - n + first) % 3 == 0 { out.append("\u{a0}") }
            out.append(digit)
        }
        return out + digits.dropFirst(whole.count)
    }
}

extension BinaryInteger {
    func formatted() -> String { Region.spaced(String(self)) }
}

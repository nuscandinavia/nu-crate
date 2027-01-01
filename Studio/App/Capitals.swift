import SwiftUI

extension String {
    var capitals: String {
        uppercased().replacing(#/(\d[ \u{00A0}])(DBFS|DB|MS|S)\b/#) { $0.1 + ($0.2 == "DBFS" ? "dBFS" : $0.2 == "DB" ? "dB" : $0.2.lowercased()) }
    }
}

struct Worded: View {
    let text: String
    @Environment(\.textCase) private var form
    init(_ text: String) { self.text = text }
    var body: some View { Text(form == .uppercase ? text.capitals : text).textCase(nil) }
}

import StudioKit
import SwiftUI

struct LicenseBook: Decodable {
    struct Part: Decodable, Identifiable {
        let name, version, license: String, texts: [Int]
        var id: String { name + " " + version }
    }
    let about, source: String, parts: [Part], texts: [String]
    static let shared = (try? Data(contentsOf: studioURL("Licenses/Licenses.json"))).flatMap { try? JSONDecoder().decode(Self.self, from: $0) }
}

struct SettingsLicenses: View, SettingsPane {
    @State private var open: String?
    @State private var expanded = false

    var body: some View {
        if let book = LicenseBook.shared {
            note(book.about)
            Button { expanded.toggle() } label: { Text(expanded ? "Hide licenses" : "Show licenses").outline() }.padding(.top, 4)
            if let url = URL(string: book.source), url.scheme != nil {
                row("Source code") { Button { NSWorkspace.shared.open(url) } label: { Text("Open page").outline() } }
            }
            if expanded {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(book.parts) { part in LicenseRow(part: part, texts: book.texts, open: open == part.id) { open = open == part.id ? nil : part.id } }
                }.padding(.top, 6)
            }
        } else { note("License list missing · reinstall NU CRATE") }
    }
}

private struct LicenseRow: View {
    let part: LicenseBook.Part, texts: [String], open: Bool
    let press: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: press) {
                HStack(spacing: 8) {
                    Text(part.name).foregroundStyle(Theme.ink)
                    Text(part.version).foregroundStyle(Theme.tertiary).monospacedDigit()
                    Spacer(minLength: 12)
                    Text(part.license).foregroundStyle(Theme.secondary).lineLimit(1)
                    Image(systemName: "chevron.down").font(Theme.text(10, .semibold)).foregroundStyle(Theme.tertiary).rotationEffect(.degrees(open ? 180 : 0))
                }.font(Theme.text(13)).frame(height: 30).contentShape(Rectangle())
            }.accessibilityLabel(part.name + ", " + part.license).accessibilityAddTraits(open ? .isSelected : [])
            if open {
                VStack(alignment: .leading, spacing: 18) {
                    ForEach(part.texts, id: \.self) { n in if texts.indices.contains(n) { Text(texts[n]).textCase(nil).textSelection(.enabled).fixedSize(horizontal: false, vertical: true) } }
                }.font(Theme.text(12)).foregroundStyle(Theme.secondary).padding(.top, 4).padding(.bottom, 16)
            }
            Rule()
        }
    }
}

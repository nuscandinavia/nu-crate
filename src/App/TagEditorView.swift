import AppKit
import StudioKit
import SwiftUI

struct TagEditor: View {
    @ObservedObject var lib: Library
    @ObservedObject private var sheet = TagSheet.shared

    private static let gap: CGFloat = 8, column: CGFloat = 26, tag: CGFloat = 94, cover: CGFloat = 76
    private var songs: [Song] { sheet.ids.prefix(4).compactMap { lib.tracks[$0] } }

    var body: some View {
        VStack(alignment: .leading, spacing: Self.gap) {
            HStack(alignment: .top, spacing: 16) {
                VStack(spacing: Self.gap) {
                    if sheet.several {
                        HStack(spacing: 0) {
                            Text(trackCount(sheet.ids.count)).font(Theme.text(14, .semibold).monospacedDigit()).frame(width: Self.tag, alignment: .leading)
                            Text("Only the fields you change are saved.").foregroundStyle(Theme.secondary)
                            Spacer(minLength: 0)
                        }.frame(height: 34)
                    } else { line("title") }
                    line("artist")
                }
                if let first = songs.first {
                    CoverButton(lib: lib, song: first, ids: sheet.ids, edge: .trailing) {
                        if sheet.several { CoverGrid(songs: songs, side: Self.cover / 2 - 1) } else { InspectorCover(track: first, side: Self.cover) }
                    }
                }
            }
            pair("album", "albumArtist")
            pair("remixer", "label")
            pair("genre", "key")
            HStack(spacing: Self.column) {
                split("released", "year", second: 74)
                split("track", "disc", second: 74)
            }
            line("comment")
            Button { withAnimation(nil) { sheet.more.toggle() } } label: {
                HStack(spacing: 8) {
                    Text("More").foregroundStyle(Theme.secondary)
                    Image(systemName: "chevron.down").font(Theme.text(10, .semibold)).foregroundStyle(Theme.secondary).rotationEffect(.degrees(sheet.more ? 180 : 0))
                    if !sheet.more { Text(filled).foregroundStyle(Theme.tertiary).lineLimit(1).padding(.leading, 8) }
                }.frame(height: 30).contentShape(Rectangle())
            }.accessibilityLabel(sheet.more ? "Fewer fields" : "More fields")
            if sheet.more {
                pair("originalArtist", "composer")
                pair("lyricist", "subtitle")
                HStack(spacing: Self.column) {
                    line("isrc")
                    Color.clear.frame(maxWidth: .infinity, maxHeight: 0)
                }
            }
            Rule().padding(.top, 6)
            HStack(spacing: 12) {
                if let problem = sheet.problem {
                    Text(problem).foregroundStyle(Theme.warning)
                } else if let note = sheet.note {
                    Text(note).foregroundStyle(Theme.tertiary)
                } else if sheet.several, sheet.changed > 0 {
                    Text(trackCount(sheet.changed) + " will change.").monospacedDigit().foregroundStyle(Theme.tertiary)
                }
                Spacer(minLength: 0)
                if sheet.dirty { Button(action: sheet.revert) { Text("Revert").outline() } }
                Button { sheet.save() } label: { Text("Save").outline(true) }.disabled(!sheet.dirty)
            }.padding(.top, 6)
        }
        .padding(.horizontal, 22).padding(.vertical, 18).frame(width: 780)
        .overlayPreferenceValue(TagPlaces.self) { places in
            GeometryReader { page in
                if let focus = sheet.focus, !sheet.rows.isEmpty, let place = places[focus] {
                    let field = page[place], tall = CGFloat(sheet.rows.count) * TagSheet.row + TagSheet.edge * 2
                    let low = field.maxY + 4, fits = low + tall <= page.size.height - 4
                    TagList(sheet: sheet).frame(width: max(field.width, 236), height: tall)
                        .offset(x: field.minX, y: fits ? low : field.minY - 4 - tall)
                }
            }
        }
        .background(TagKeys(sheet: sheet))
        .onDisappear(perform: sheet.shut)
    }

    private var filled: String {
        TagField.rare.filter { sheet.fields[$0.id]?.mixed == true || !sheet.text($0.id).isEmpty }.map(\.label).joined(separator: ", ")
    }
    private func pair(_ first: String, _ second: String) -> some View {
        HStack(spacing: Self.column) { line(first); line(second) }
    }
    private func split(_ first: String, _ second: String, second width: CGFloat) -> some View {
        HStack(spacing: 12) {
            line(first)
            box(second, name: false).frame(width: width + 42)
        }
    }
    private func line(_ field: String) -> some View { box(field, name: true).frame(maxWidth: .infinity) }
    private func box(_ field: String, name wide: Bool) -> some View {
        HStack(alignment: field == "comment" ? .top : .center, spacing: 0) {
            Text(TagField.all[field]!.label).foregroundStyle(Theme.secondary)
                .frame(width: wide ? Self.tag : 42, height: 34, alignment: .leading).accessibilityHidden(true)
            TagBox(sheet: sheet, field: field)
        }
    }
}

struct TagPlaces: PreferenceKey {
    static let defaultValue = [String: Anchor<CGRect>]()
    static func reduce(value: inout [String: Anchor<CGRect>], nextValue: () -> [String: Anchor<CGRect>]) { value.merge(nextValue()) { $1 } }
}

private struct TagBox: View {
    @ObservedObject var sheet: TagSheet
    let field: String

    var body: some View {
        let text = sheet.text(field), prompt = sheet.prompt(field), suffix = sheet.suffix(field), tall = field == "comment", focused = sheet.focus == field
        let shape = RoundedRectangle(cornerRadius: tall ? 10 : 17, style: tall ? .continuous : .circular)
        TagEntry(sheet: sheet, field: field, text: text, prompt: prompt, room: suffix.isEmpty ? 13 : 58)
            .frame(height: tall ? 52 : 34)
            .background(alignment: tall ? .topLeading : .leading) {
                if text.isEmpty, !focused { Text(prompt).foregroundStyle(Theme.tertiary).padding(.horizontal, 12).padding(.vertical, tall ? 8 : 0).accessibilityHidden(true) }
            }
            .overlay(alignment: .trailing) {
                Text(suffix).monospacedDigit().foregroundStyle(Theme.tertiary).padding(.trailing, 14).allowsHitTesting(false).accessibilityHidden(true)
            }
            .overlay(shape.strokeBorder(focused ? StudioInk.second : StudioInk.edge).allowsHitTesting(false))
            .anchorPreference(key: TagPlaces.self, value: .bounds) { [field: $0] }
    }
}

struct TagSteps: View {
    @ObservedObject private var sheet = TagSheet.shared

    var body: some View {
        if !sheet.several, sheet.beside(1) != nil || sheet.beside(-1) != nil {
            HStack(spacing: 0) {
                SmallButton("chevron.up", "Previous track") { sheet.turn(-1) }.keyboardShortcut(.upArrow, modifiers: .command).disabled(sheet.beside(-1) == nil)
                SmallButton("chevron.down", "Next track") { sheet.turn(1) }.keyboardShortcut(.downArrow, modifiers: .command).disabled(sheet.beside(1) == nil)
            }
        }
    }
}

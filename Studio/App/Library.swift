import SwiftUI
import StudioKit
import Combine

let studioRoot = Edition.parts
func studioURL(_ name:String) -> URL { Edition.place(name) }
func studioHelper(_ relativePath:String) -> URL {
    let path=studioURL(relativePath)
    #if STUDIO_RELEASE
    return Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers").appendingPathComponent(path.lastPathComponent)
    #else
    return path
    #endif
}
struct LibrarySource:Decodable {
    let tracks:[Song]
    let lists:[Shelf]
    let facts:TrackTable<TrackFacts>
    let places:[String:Int]
    private enum CodingKeys:CodingKey {case tracks,lists,facts}
    init(tracks:[Song],lists:[Shelf],facts:TrackTable<TrackFacts>) {
        self.tracks=tracks;self.lists=lists;self.facts=facts
        places=Dictionary(zip(tracks.lazy.map(\.id),0...),uniquingKeysWith:{a,_ in a})
    }
    init(from decoder:Decoder) throws {
        let values=try decoder.container(keyedBy:CodingKeys.self)
        let further=(try? values.decode([String:FurtherTags].self,forKey:.facts)) ?? [:]
        self.init(tracks:try values.decode([Song].self,forKey:.tracks).map {further[$0.id]?.on($0) ?? $0},lists:try values.decode([Shelf].self,forKey:.lists),
            facts:TrackTable((try? values.decode([String:TrackFacts].self,forKey:.facts)) ?? [:]))
    }
}
struct TrackFacts:Decodable,Equatable {
    let added,created:String?
    var tags:String?
    let composer:String?
    var plays,track,disc,bitrate,rate,depth,size:Int?
    var last:String?
    private enum CodingKeys:String,CodingKey {
        case added="a",created="c",tags="g",composer="w",plays="p",track="n",disc="d",bitrate="b",rate="r",depth="t",size="s"
    }
}
struct Shelf:Codable,Identifiable,Equatable {
    let id,name,parent:String
    let order,kind:Int
    var ids:[String]
    let unavailable:Bool
    var blank:Bool {name.allSatisfy(\.isWhitespace)}
    var shown:String {blank ? "Untitled":name}
}
struct RawPoint:Codable,Equatable {
    let kind,time_ms,color_id,color_code,loop_numerator,loop_denominator:Int
    let loop_time_ms:Int?
    let active_loop:Bool
    let comment:String
}
struct Song:Codable,Identifiable,Equatable {
    let id,uuid:String
    var title,artist:String
    var album:String
    var genre,key:String
    let path,stamp,anlz:String
    var released:String
    var rating,color:Int
    var comment,label,analysisNote,style:String?
    var duration,bpm,first:Double
    var hot:[String:Double],memory:[Double],pinkHot:[String],pinkMemory:[Double]
    let protected:Bool
    var rawCues:[RawPoint]?
    var manualColors:[String:Bool]?
    var cueColors:CueColors?
    var cueLoops:CueLoops?
    var cueNames:[CueName]?
    var artwork:String?
    var artOverride:String?
    var albumArtist,remixer,originalArtist,composer,lyricist,subtitle,isrc:String?
    var year,track,disc:Int?
    var untitled:Bool?
    var gridless,gridLocked:Bool?
    var varies:Double?
    var beats:[[Double]]?
    var cover:URL { URL(fileURLWithPath:path).deletingLastPathComponent().appendingPathComponent("cover.jpg") }
    var fileName:String {String(path[(path.lastIndex(of:"/").map(path.index(after:)) ?? path.startIndex)...])}
    var fileType:String {
        let name=fileName
        guard let dot=name.lastIndex(of:"."),dot != name.startIndex else{return ""}
        return name[name.index(after:dot)...].uppercased()
    }
    var layout:CuePlan {CuePlan(bpm:bpm,first:first,hot:hot,memory:memory,pinkHot:pinkHot,pinkMemory:pinkMemory)}
    var letters:CueLetters {CueLetters(hot,bpm:bpm)}
    func lettered(_ letters:CueLetters)->Song {
        let own=self.letters
        guard own != letters else{return self}
        func turned<Value>(_ slots:[String:Value])->[String:Value] {Dictionary(slots.map {(own.turn($0.key,to:letters),$0.value)},uniquingKeysWith:{a,_ in a})}
        var song=self,loops=self.loops
        song.hot=turned(hot);song.pinkHot=pinkHot.map {own.turn($0,to:letters)}
        song.manualColors=manualColors.map(turned)
        if let colors=cueColors {song.cueColors=CueColors(hot:turned(colors.hot),memory:colors.memory)}
        if !loops.hot.isEmpty {loops.hot=turned(loops.hot);song.cueLoops=loops}
        return song
    }
    var changing:Bool {varies != nil || beats != nil}
    var tempo:Double {varies ?? bpm}
    var tempoMap:TempoMap? {beats.map {TempoMap(knots:$0)} ?? (varies == nil ? nil:TempoMap(file:anlz))}
    var following:Song {var song=self;song.follow();return song}
    mutating func follow() {
        guard !protected else {return}
        let pink=hot.filter {slot,at in
            manualColors?[slot] ?? CueColors.under(memory,at).map {pinkMemory.contains($0)} ?? pinkHot.contains(slot)
        }.keys
        if Set(pink) != Set(pinkHot) {pinkHot=pink.sorted()}
    }
    var intervals:[[Double]] {
        memory.enumerated().compactMap { i,t in pinkMemory.contains(t) ? [t,i+1<memory.count ? memory[i+1] : duration] : nil }
    }
}
struct Revision:Codable {
    let date:Date
    let action:String
    let original:Song
    let proposed:Song
    var analysis:Bool {action.hasPrefix("Analyze") || action.hasPrefix("Analyse")}
    var placed:String? {["Set ","Reassign ","Align beat at ","Align bar at "].contains(where:action.hasPrefix) ? String(action.suffix(1)):nil}
    func standing(in now:Song)->String? {placed.map {proposed.letters.turn($0,to:now.letters)}}
    var name:String {
        if action==FoundKey.doubtful {return FoundKey.action}
        guard action.hasPrefix("Analyse") else{return action}
        let parts=action.dropFirst(7).split(separator:",",maxSplits:1,omittingEmptySubsequences:false)
        return "Analyze"+(parts[0].hasPrefix(" with ") ? "":String(parts[0]))+(parts.count>1 ? ","+parts[1]:"")
    }
}
enum Panel:String,Identifiable {
    case manager="Playlist manager",settings="Settings",keyboard="Shortcuts",export="USB Export",edits="Changes",create="New playlist",smart="New intelligent playlist",info="Track information",tags="Edit metadata",remove="Remove from collection",added="Add tracks"
    var id:String{rawValue}
}

// The snapshot preserves repeated entries, including separator tracks. Original
// position identifies one membership for this snapshot only, never for RB writes.
struct BrowserEntry: Hashable {
    let track: String
    let position: Int
}

@_silgen_name("nu_filter_rows")
private func filterRows(_ data:UnsafePointer<UInt8>, _ length:Int,
                        _ ends:UnsafePointer<Int>, _ count:Int,
                        _ query:UnsafePointer<UInt8>, _ size:Int, _ out:UnsafeMutablePointer<UInt8>) -> Bool

// Retain one playlist order only. Selection, repeated members and restored
// scroll positions always refer to the original membership.
private struct BrowserOrder {
    let ids:[String], column:String, reversed:Bool, camelot:Bool, ordered:[BrowserEntry]
    var bytes=[UInt8](), ends=[Int]()
    mutating func filtered(_ terms:[String], text:(String)->String) -> [BrowserEntry] {
        guard !terms.isEmpty,!ordered.isEmpty else {return ordered}
        let phrase=Array(terms.joined(separator:"\0").utf8)
        // Keep system Unicode equivalence for non-ASCII input.
        if ordered.count >= 256,phrase.count <= 4096,phrase.allSatisfy({$0<128}),!terms.contains(where:{$0.utf8.contains(0)}) {
            if ends.isEmpty {
                ends.reserveCapacity(ordered.count)
                bytes.reserveCapacity(ordered.count*96)
                for entry in ordered {
                    bytes.append(contentsOf:text(entry.track).utf8)
                    ends.append(bytes.count)
                }
            }
            var hits=[UInt8](repeating:0,count:ordered.count)
            if !bytes.isEmpty && filterRows(bytes,bytes.count,ends,ends.count,phrase,phrase.count,&hits) {
                return ordered.indices.compactMap {hits[$0]==0 ? nil:ordered[$0]}
            }
        }
        return ordered.filter {entry in
            let s=text(entry.track)
            return terms.allSatisfy {s.contains($0)}
        }
    }
}

private struct BrowserState {
    var query = ""
    var sort = "Order"
    var reversed = false
    var playFilter = "All"
    var tagFilter = TagFilter()
    var quick = QuickFilter()
    var selection: BrowserEntry?
    var top: BrowserEntry?
}

@MainActor final class BrowserSelection:ObservableObject {
    struct State:Equatable {
        var index:Int?
        var rows=IndexSet()
    }
    @Published fileprivate(set) var state=State()
    var index:Int? {state.index}
    var rows:IndexSet {state.rows}
}

struct BrowserJournal {
    private var file:SharedFile?
    private var torn=false
    var url:URL? {get {file?.url} set {file=newValue.map(SharedFile.init);torn=false}}
    init(url:URL?) {file=url.map(SharedFile.init)}
    mutating func open()->(rows:[Revision],bytes:Data?,note:String?) {
        guard let found=file?.read(Revision.self,unfinished:true) else{return ([],nil,nil)}
        torn=found.note != nil
        return found
    }
    mutating func append(_ changes:[Revision],after history:[Revision]) throws {
        guard file != nil else{return}
        let encoder=JSONEncoder()
        if !torn,try file!.append(encoder.encode(changes)) {return}
        var others=false
        _=try file!.write {newer in
            others=newer != nil
            return try newer ?? encoder.encode(history+changes)
        }
        torn=false
        if others {_=try file!.append(encoder.encode(changes))}
    }
}

@MainActor final class Library:ObservableObject {
    let selection=BrowserSelection()
    private let ordering=BrowserOrdering()
    private(set) lazy var past=PlayHistory(self)
    private(set) lazy var upkeep=Upkeep(self)
    private(set) lazy var compare=CompareLists(self)
    func replay() {lastOrder=nil;rebuild()}
    private(set) lazy var quick=QuickBar(self)
    private var passed=[BrowserEntry]()
    private var covered:(was:BrowserEntry,now:BrowserEntry?)?
    private var wanted:BrowserEntry? {covered.flatMap {$0.now==selectedEntry ? $0.was:nil} ?? selectedEntry}
    var journal:BrowserJournal
    private var shelves:SharedFile
    private(set) var evidence:StudioEvidence
    let units = (1...4).map{Deck(number:$0)}
    let inputs = NSHashTable<MidiCommands>.weakObjects()
    @Published var count=2
    @Published var active=1
    private(set) var selectedIndex:Int? {
        get {selection.index}
        set {mark(newValue)}
    }
    private(set) var entries = [BrowserEntry]() { didSet {chosen=nil} }
    private var anchor:Int?
    private var base=IndexSet()
    private var chosen:[String]?
    private func mark(_ index:Int?,_ rows:IndexSet?=nil) {
        let next=BrowserSelection.State(index:index,rows:rows ?? index.map {IndexSet(integer:$0)} ?? [])
        if rows==nil {anchor=index;base=[]}
        guard selection.state != next else{return}
        chosen=nil
        selection.state=next
    }
    var selectedTracks:[String] {
        if let chosen {return chosen}
        var seen=Set<String>()
        let ids=selection.rows.compactMap {i in
            entries.indices.contains(i) && !entries[i].track.hasPrefix(PlayedSet.line) && seen.insert(entries[i].track).inserted ? entries[i].track:nil
        }
        chosen=ids
        return ids
    }
    func selectTracks(_ ids:[String]) {
        var wanted=Set(ids),found=IndexSet()
        for i in entries.indices where wanted.remove(entries[i].track) != nil {found.insert(i)}
        guard let first=ids.lazy.compactMap({id in found.first {self.entries[$0].track==id}}).first else{return}
        anchor=first;base=found
        mark(first,found)
    }
    func selectAllTracks() {
        guard !entries.isEmpty else{return}
        let all=IndexSet(entries.indices),primary=selectedIndex ?? 0
        anchor=primary;base=[]
        mark(primary,all)
    }
    func extendSelection(_ step:Int) {
        guard let primary=selectedIndex else{move(step);return}
        extendSelection(to:min(max(primary+step,0),entries.count-1))
    }
    func extendSelection(to row:Int) {
        guard entries.indices.contains(row) else{return}
        let from=anchor ?? selectedIndex ?? row
        anchor=from
        mark(row,base.union(IndexSet(integersIn:min(from,row)...max(from,row))))
    }
    func toggleSelection(_ row:Int) {
        guard entries.indices.contains(row) else{return}
        var rows=selection.rows
        if rows.remove(row)==nil {
            anchor=row;base=rows
            rows.insert(row)
            mark(row,rows)
        } else if let next=selectedIndex==row ? rows.integerGreaterThan(row) ?? rows.last:selectedIndex {
            anchor=next;base=rows
            mark(next,rows)
        }
    }
    func lead(_ row:Int) {
        if selection.rows.contains(row) {mark(row,selection.rows)} else {mark(row)}
    }
    private var savedViews = [String:BrowserState]()
    // Scroll events should never invalidate the full browser.
    var topIndex:Int?
    private(set) var restoredTopIndex:Int?
    private var loadedEntries = [Int:(folder:String, entry:BrowserEntry)]()
    private var searchText = [String:String]()
    private var priming:Task<Void,Never>?
    private(set) var primed=0
    private var lastOrder:BrowserOrder?
    let coverOrder = CoverOrder()
    private var appliedQuery:String?
    private(set) var allIDs:[String]
    private var restoringView = false
    var selectedEntry:BrowserEntry? {
        guard let i=selectedIndex, entries.indices.contains(i) else{return nil}
        return entries[i]
    }
    // Track-level consumers (inspector, export, load shortcuts) still see a content ID.
    var selected:String? {
        get {selectedEntry?.track}
        set {
            guard let id=newValue else{selectedIndex=nil;return}
            guard id != selected else{return}
            // Reveal-on-deck may return to a previously filtered All Tracks view.
            if tracks[id] != nil,!rows.contains(id),folder=="all" || shelf?.ids.contains(id)==true {
                query=""
                quick.reset()
                playFilter="All"
                tagFilter=TagFilter()
            }
            selectedIndex=rows.firstIndex(of:id)
        }
    }
    private var clearing:DispatchWorkItem?
    func hint(_ text:String) {
        clearing?.cancel()
        message=text
        let job=DispatchWorkItem { [weak self] in if self?.message==text {self?.message=""} }
        clearing=job
        DispatchQueue.main.asyncAfter(deadline:.now()+4,execute:job)
    }
    @Published var folder="all"
    @Published var opened:Set<String>=[]
    @Published var query=""
    @Published var filterFocus=false
    @Published var panel:Panel?
    @Published var message=""
    @Published var rows=[String]()
    private(set) var trackTimes = TrackTimes()
    @Published var history=[Revision]()
    @Published var custom=[Shelf]() {didSet {twins=twinned()}}
    private var twins=Set<String>()
    @Published var showDecks=true
    @Published var inspector = !CommandLine.arguments.contains("--preview") && (UserDefaults.standard.object(forKey:"studio.inspector") as? Bool ?? true) {
        didSet { if !previews {UserDefaults.standard.set(inspector,forKey:"studio.inspector")} }
    }
    private var browserUndo:[[Revision]]=[]
    let editOrder=EditOrder()
    private var browserOrder=[Int](),loadOrder=[Int:Int]()
    private var previousLoadOrder=[Int:Int]()
    var undoDepth:Int {browserUndo.count}
    var keySteps=KeySteps()
    private let since=Date()
    private struct DeletedPlaylist {
        var shelf:Shelf
        let index:Int, previous:String?, next:String?, wasOpen:Bool

        func insert(in lists:inout [Shelf]) {
            let right=next.flatMap {id in lists.firstIndex {$0.id==id}}
            let left=previous.flatMap {id in lists.firstIndex {$0.id==id}}.map {$0+1}
            lists.insert(shelf,at:right ?? left ?? min(index,lists.count))
        }
    }
    private enum EmptyStep {case list(smart:Bool),deleted(DeletedPlaylist),removal(UInt64),mytags(UInt64),files(String,[String]),added(UInt64,[Revision]),order(UInt64),arrival(UInt64)}
    private var emptySteps=[EmptyStep]()
    func pushStep(smart:Bool) {
        remember([])
        emptySteps.append(.list(smart:smart))
    }
    func pushRemoval(_ step:UInt64) {
        remember([])
        emptySteps.append(.removal(step))
    }
    func pushMyTags(_ step:UInt64) {
        remember([])
        emptySteps.append(.mytags(step))
    }
    let playingOrder=PlayingOrder()
    func pushOrder(_ step:UInt64) {
        remember([])
        emptySteps.append(.order(step))
    }
    let mytags:MyTags
    func tagsMoved(_ ids:Set<String>) {
        for id in ids {searchText[id]=nil}
        if !ids.isEmpty,sort=="My Tag" || !query.isEmpty {lastOrder=nil}
        if pruneFilters() || lastOrder==nil || !tagFilter.isEmpty {rebuild()}
        objectWillChange.send()
    }
    private func pruneFilters()->Bool {
        func gone(_ id:UInt32)->Bool {mytags.tag(id)==nil}
        for key in savedViews.keys {savedViews[key]?.tagFilter.ids.removeAll(where:gone)}
        guard tagFilter.ids.contains(where:gone) else{return false}
        restoringView=true
        tagFilter.ids.removeAll(where:gone)
        restoringView=false
        return true
    }
    func pushFiles(_ step:String,_ ids:[String]) {
        remember([])
        emptySteps.append(.files(step,ids))
    }
    func dropFiles(_ step:String) {
        guard let at=emptySteps.lastIndex(where:{if case .files(step,_)=$0 {true} else {false}}) else{return}
        let later=emptySteps.count-1-at,places=browserUndo.indices.filter {browserUndo[$0].isEmpty}
        guard places.count>later else{return}
        removeUndo(at:places[places.count-1-later])
        emptySteps.remove(at:at)
    }
    func pushAdded(_ step:UInt64,_ fills:[Revision]=[]) {
        remember([])
        emptySteps.append(.added(step,fills))
    }
    func finishAdded(_ step:UInt64?,_ fills:[String:[Song]])->Bool {
        let now=Date()
        let changes=fills.compactMap {id,songs in revision(id,now) {track in for song in songs {track.fill(song)}}}
        let saved=changes.isEmpty || commitMetadata(changes,remember:step==nil)
        if let step {pushAdded(step,saved ? changes:[])}
        return saved
    }
    func undoFills(_ fills:[Revision])->Bool {
        let current=fills.filter {tracks[$0.original.id]?.uuid==$0.original.uuid}
        guard let saved=takeBack(current) else{return false}
        if !saved {remember(current)}
        return true
    }
    func pushArrival(_ key:UInt64) {
        remember([])
        emptySteps.append(.arrival(key))
    }
    let removals:Removals
    let added:AddedStore
    private(set) var plain:LibrarySource
    private(set) var turn:UInt64
    private(set) var whole:LibrarySource
    private(set) var cut:RemovalCut
    private(set) var aside:[String:Song]
    private(set) var smart:SmartStore
    @Published private(set) var shelved=[Shelf]()
    func showSmart() {
        let next=smart.lists(catalog.lists)
        if let note=smart.note,note != smartNote {smartNote=note;message=note}
        objectWillChange.send()
        guard next != shelved else{return}
        let old=content(folder),kept=selection.rows.filter {entries.indices.contains($0)}.map {entries[$0]},primary=selectedEntry
        let open=shelf?.kind==4
        shelved=next
        if folder==CompareLists.folder {rebuild()}
        guard open else{return}
        guard shelf != nil else{choose("all");return}
        let now=content(folder)
        guard now != old else{return}
        let map=Self.follow(kept+[primary].compactMap {$0},old,now)
        rebuild(keeping:primary.flatMap {map[$0]},also:kept.count>1 ? kept.compactMap {map[$0]}:[])
    }
    private var smartNote:String?
    private func followSmart(_ ids:[String]) {if smart.follow(ids,tracks,original) {showSmart()}}
    func undo() {
        undoBrowserEdit(beforeLoad:true)
    }
    func redo() {
        guard !removals.busy else {hint("Files are still moving to the Trash.");return}
        editOrder.redo()
    }
    private func latest(_ deck:Deck)->Int {
        let n=deck.number
        let previous = n==active && browserUndo.isEmpty && !visible.contains(where: { $0.canUndo }) ? previousLoadOrder[n] : nil
        let load=prior[n].flatMap {tracks[$0]} == nil || prior[n]==deck.id ? 0:loadOrder[n] ?? previous ?? 0
        return max(load,deck.undoOrder)
    }
    @discardableResult func undoBrowserEdit(beforeLoad:Bool=false)->Bool {
        if playingOrder.cancel(self) {return true}
        if removals.busy {hint("Files are still moving to the Trash.");return true}
        while true {
            let deck=beforeLoad ? visible.max {latest($0)<latest($1)}:nil
            let order=deck.map(latest) ?? 0,newest=max(order,browserOrder.last ?? 0)
            let set=past.owns(folder) || past.wide ? past.undoOrder:0
            if folder==Upkeep.folder,upkeep.undoOrder>max(newest,set),editOrder.undoOther(upkeep.undo()) {return true}
            if set>newest,editOrder.undoOther(past.undo(browserUndo.count)) {return true}
            if let deck,order>0,order==newest {
                if deck.undoOrder==order {deck.undo()} else {undoLoad(deck.number)}
                return true
            }
            guard let last=browserUndo.popLast(),let stamp=browserOrder.popLast() else{break}
            if last.isEmpty {
                let done:Bool
                switch emptySteps.popLast() {
                case .deleted(let deletion)?:
                    if !restorePlaylist(deletion) {
                        browserUndo.append(last)
                        browserOrder.append(stamp)
                        emptySteps.append(.deleted(deletion))
                    }
                    return true
                case .list(let smart)?:
                    guard smart ? smartUndo():editTags(.undo)>0 else {continue}
                    editOrder.undone { [weak self] in
                        guard let self else {return true}
                        return smart ? self.smartUndo(redo:true):self.editTags(.redo)>0
                    }
                    return true
                case .removal(let step)?:done=undoRemoval(step)
                case .mytags(let step)?:done=undoMyTags(step)
                case .order(let step)?:done=undoOrder(step)
                case .files(let step,let ids)?:files?.undo(step,ids,in:self);done=files != nil
                case .added(let step,let fills)?:done=undoAdded(step,fills)
                case .arrival(let key)?:done=Arrivals.shared.unswap(key)
                case nil:continue
                }
                if done {editOrder.discardRedo();return true}
                continue
            }
            guard let done=takeBack(last) else {continue}
            if !done {browserUndo.append(last);browserOrder.append(stamp)}
            return true
        }
        return !current.canUndo && editOrder.undoOther(undoSaved())
    }
    @discardableResult func takeBack(_ step:[Revision],redo:Bool=false,said:Bool=false)->Bool? {
        let now=Date(),said=NoteTalk.shared.undone(step) || said
        let back=step.compactMap {change->Revision? in
            guard let current=tracks[change.original.id],current.uuid==change.original.uuid else{return nil}
            var next=current
            for group in EditGroup.allCases where !group.same(change.original,change.proposed) && group.same(current,change.proposed) {
                group.copy(change.original,to:&next)
            }
            return next==current ? nil:Revision(date:now,action:redo ? "Redo":"Undo",original:current,proposed:next)
        }
        guard !back.isEmpty else{return nil}
        guard commitMetadata(back,remember:redo,keep:said) else{return false}
        if !redo {editOrder.undone { [weak self] in self?.takeBack(back,redo:true,said:said) ?? true }}
        return true
    }
    func bringHome(_ edits:[StickEdit])->[Revision]? {
        let now=Date()
        let list=edits.compactMap {edit->Revision? in
            guard let before=tracks[edit.id] else{return nil}
            var after=before
            edit.put(on:&after)
            return after==before ? nil:Revision(date:now,action:edit.action,original:before,proposed:after)
        }
        return list.isEmpty || commitMetadata(list,remember:false) ? list:nil
    }
    func voices(_ song:Song)->[[Double]] {
        let saved=song.locked || UserDefaults.standard.object(forKey:"studio.useEvidence") as? Bool == false ? nil:evidence.intervals(id:song.id,uuid:song.uuid,path:song.path)
        return saved ?? song.intervals
    }
    func patchInfo(id:String, update:(inout Song)->Void){patchInfo(ids:[id],update:update)}
    @discardableResult func patchInfo(ids:[String], remember:Bool=true, update:(inout Song)->Void)->Bool {
        let now=Date()
        var seen=Set<String>()
        let changes=ids.compactMap {seen.insert($0).inserted ? revision($0,now,update):nil}
        return changes.isEmpty || commitMetadata(changes,remember:remember)
    }
    @discardableResult func applyCues(_ changes:[(id:String,plan:CuePlan)],action:String,quiet:Bool=false,own:Bool=false,over:Bool=false)->[String] {
        let now=Date()
        var refused=[String](),list=[Revision](),seen=Set<String>()
        for change in changes where seen.insert(change.id).inserted {
            let plan=change.plan
            guard let before=tracks[change.id],over ? !before.changing:!before.guarded,(20...400).contains(plan.bpm),plan.first.isFinite,
                  plan.memory.count<=10,(plan.memory+plan.hot.values).allSatisfy({$0>=0 && $0<before.reach}),
                  !units.contains(where:{$0.id==change.id && $0.playing}) else {refused.append(change.id);continue}
            if let beats=plan.beats,TempoMap(knots:beats)?.varies != true {refused.append(change.id);continue}
            let after=laid(before,plan,action:action,own:own)
            if !after.sameLayout(before) || after.gridless != before.gridless {list.append(Revision(date:now,action:action,original:before,proposed:after))}
        }
        let steps=quiet ? list.flatMap(lessonSteps):[]
        if !list.isEmpty {
            if !commitMetadata(list,remember:!quiet && !Arrivals.shared.quiet(list)) {refused+=list.map(\.original.id)}
            else {steps.forEach {remember([$0])}}
            if !quiet {for at in keySteps.gather(in:&browserUndo) {removeUndo(at:at)}}
        }
        return refused
    }
    func laid(_ before:Song,_ plan:CuePlan,action:String,own:Bool)->Song {
        var after=before
        after.bpm=plan.bpm;after.first=plan.first;after.hot=plan.hot;after.memory=plan.memory;after.beats=plan.beats
        if before.gridless==true {after.gridless=false}
        after.pinkHot=plan.pinkHot;after.pinkMemory=plan.pinkMemory
        if !own {
            after.hot["G"]=before.hot["G"]
            after.pinkHot.removeAll {$0=="G"}
            if before.pinkHot.contains("G") {after.pinkHot.append("G")}
        }
        let prior=action.hasPrefix("Analyze") ? before.lettered(after.letters):before
        let kept=prior.manualColors?.filter {prior.hot[$0.key] != nil && prior.hot[$0.key]==after.hot[$0.key]}
        after.manualColors=kept?.isEmpty==false ? kept:nil
        after.follow()
        after.cueColors=prior.cueColors?.carried(from:prior.layout,to:after.layout,placed:true).saved
        after.carryLoops(from:prior)
        return after
    }
    @discardableResult func correct(_ list:[Revision])->Bool {
        guard let first=list.first,let last=list.last,commitMetadata(list,remember:false,calm:true) else{return false}
        remember([Revision(date:first.date,action:first.action,original:first.original,proposed:last.proposed)])
        return true
    }
    func setGrid(_ id:String,_ plan:CuePlan)->Bool {
        if let beats=plan.beats,TempoMap(knots:beats)?.varies != true {return false}
        guard let before=tracks[id],before.gridless==true,before.gridLocked != true,(20...400).contains(plan.bpm),plan.first.isFinite,
              !units.contains(where:{$0.id==id && $0.playing}) else{return false}
        var after=before
        (after.bpm,after.first,after.beats,after.gridless)=(plan.bpm,plan.first,plan.beats,false)
        return commitMetadata([Revision(date:Date(),action:"Analyze beatgrid",original:before,proposed:after)],remember:true)
    }
    @discardableResult func setKeys(_ keys:[(id:String,key:String,action:String)],date:Date=Date(),filled:Bool=false,beside:Set<String>=[])->Bool {
        let list=keys.compactMap {row in
            tracks[row.id].map {song in
                var next=song
                next.key=row.key
                return Revision(date:date,action:row.action,original:song,proposed:next)
            }
        }
        guard !list.isEmpty else{return true}
        guard commitMetadata(list,remember:false) else{return false}
        var changes=list.filter {$0.original != $0.proposed}
        if filled {changes=keySteps.place(changes,since:date,in:&browserUndo).filter {!beside.contains($0.original.id)}}
        if let last=browserUndo.last?.last,last.date==date,last.action.hasPrefix(FoundKey.action) {browserUndo[browserUndo.count-1]+=changes}
        else if !changes.isEmpty {self.remember(changes)}
        return true
    }
    @discardableResult func improve(_ songs:[[Revision]])->Bool {
        guard !songs.isEmpty else{return true}
        guard commitMetadata(songs.flatMap {$0},remember:false) else{return false}
        remember(songs.compactMap {list in list.first.map {Revision(date:$0.date,action:$0.action,original:$0.original,proposed:list[list.count-1].proposed)}})
        return true
    }
    private func lessonSteps(_ change:Revision)->[Revision] {
        var own=[Revision](),at=change.original
        for row in history.reversed() where row.original.id==at.id {
            guard row.date>since,own.count<16,row.action != "Undo",!row.analysis,row.proposed.sameCues(at) else{break}
            if !row.original.sameCues(row.proposed) {own.append(row)}
            at=row.original
        }
        guard let last=own.first else{return [change]}
        return own.dropFirst().reversed()+[Revision(date:change.date,action:change.action,original:last.original,proposed:change.proposed)]
    }
    private func removeUndo(at index:Int) {
        browserUndo.remove(at:index)
        browserOrder.remove(at:index)
    }
    private func remember(_ step:[Revision]) {
        if browserUndo.count>=64 {
            if browserUndo[0].isEmpty,!emptySteps.isEmpty {emptySteps.removeFirst()}
            removeUndo(at:0)
        }
        browserOrder.append(editOrder.record())
        browserUndo.append(step)
    }
    private func revision(_ id:String,_ date:Date,_ update:(inout Song)->Void)->Revision? {
        tracks[id].flatMap {revision(of:$0,date,update)}
    }
    func revision(of before:Song,_ date:Date,_ update:(inout Song)->Void)->Revision? {
        var after=before
        update(&after)
        guard (0...8).contains(after.color),(0...5).contains(after.rating),
              after.id==before.id,after.uuid==before.uuid,after.stamp==before.stamp else{return nil}
        if before.changing,before.bpm != after.bpm {
            hint(Deck.severalTempos+". Its BPM stays as it is.")
            return nil
        }
        if before.gridless==true,before.bpm != after.bpm {
            hint("This track has no beatgrid. Analyze it first.")
            return nil
        }
        if before.bpm > 0,let scale=MixKernel.doubled(before.bpm,after.bpm) {
            let plan=before.layout.turned(to:after.bpm,scale)
            after.hot=plan.hot;after.memory=plan.memory;after.pinkMemory=plan.pinkMemory
        } else if before.bpm != after.bpm,keeps(before) {
            guard let plan=before.layout.moved(to:after.bpm,from:before.bpm > 0 ? before.bpm:nil,grid:nil,duration:before.reach) else {
                hint("Tempo conflicts with the current grid or cues. Check the deck.")
                return nil
            }
            after.hot=plan.hot;after.memory=plan.memory;after.pinkMemory=plan.pinkMemory
        } else if before.bpm != after.bpm {
            let vocals=voices(before)
            guard let plan=CueKernel.plan(bpm:after.bpm,first:before.first,duration:before.duration,
                hot:before.hot,memory:before.memory,vocals:vocals,genre:before.genre,previousBPM:before.bpm) else {
                hint("Tempo conflicts with the current grid or cues. Check the deck.")
                return nil
            }
            after.first=plan.first;after.hot=plan.hot;after.memory=plan.memory
            after.pinkHot=vocals.isEmpty ? before.pinkHot.filter{plan.hot[$0] != nil}:plan.pinkHot
            after.pinkMemory=plan.pinkMemory
            for (slot,pink) in before.manualColors ?? [:] where plan.hot[slot] != nil {
                after.pinkHot.removeAll{$0==slot}
                if pink {after.pinkHot.append(slot)}
            }
            after.follow()
        }
        if before.bpm != after.bpm {
            after.cueColors=before.cueColors?.carried(from:before.layout,to:after.layout).saved
            after.carryLoops(from:before)
        }
        after.followRelease(before)
        let edits=[("Title",before.title != after.title),("Artist",before.artist != after.artist),
            ("Release date",before.released != after.released),("Cover",before.artOverride != after.artOverride),
            ("Change BPM",before.bpm != after.bpm),("Genre",before.genre != after.genre),("Style",before.style != after.style),("Rating",before.rating != after.rating),
            ("Color",before.color != after.color),("Key",before.key != after.key),("Comments",before.comment != after.comment),
            ("Analysis note",before.analysisNote != after.analysisNote)].compactMap { $0.1 ? $0.0 : nil } + before.furtherEdits(after)
        guard !edits.isEmpty else{return nil}
        return Revision(date:date,action:edits.joined(separator:" · "),original:before,proposed:after)
    }
    @discardableResult private func commitMetadata(_ changes:[Revision],remember:Bool,calm:Bool=false,keep:Bool=false)->Bool {
        do{
            try journal.append(changes,after:history)
            var reordered=false
            let tinted=sort=="Color"
            for change in changes {
                let before=change.original,after=change.proposed,id=after.id
                tracks[id]=after
                let changedText=before.title != after.title || before.artist != after.artist ||
                    before.genre != after.genre || before.key != after.key || before.style != after.style ||
                    before.comment != after.comment || before.released != after.released || !before.sameFurther(after)
                if changedText {searchText[id]=nil}
                reordered=reordered || changedText || (before.rating != after.rating && sort=="Rating") ||
                    (sort=="Cover" && before.artOverride != after.artOverride) ||
                    (before.bpm != after.bpm && sort=="BPM") || (before.color != after.color && tinted)
                let moved = !before.sameCues(after)
                if moved {versions[id,default:0]+=1}
                for d in units where d.recording==after.recording {
                    d.updateInfo(key:after.key,genre:after.genre,title:after.title,artist:after.artist)
                    d.updateArtwork(after.artwork,override:after.artOverride)
                }
                if moved {place(after,on:units.filter {$0.recording==after.recording},calm:calm,keep:calm || keep)}
            }
            if reordered {lastOrder=nil}
            history.append(contentsOf:changes)
            if remember {self.remember(changes)}
            files?.follow(changes,in:self)
            covers?.follow(changes.filter {$0.original.artOverride != $0.proposed.artOverride}.map(\.proposed.id),in:self)
            refreshMaster()
            let moved=quick.renew(changes.map(\.proposed))
            if reordered && (!query.isEmpty || sort != "Order") {rebuild()} else if moved {refilter()}
            followSmart(changes.map(\.original.id))
            let said=changes.filter {$0.original.comment != $0.proposed.comment}.map {($0.proposed.id,$0.proposed.comment ?? "")}
            let heard = !said.isEmpty && hearTags(said,edited:!mytags.writing) && !mytags.writing
            if heard {showMyTags()}
            return true
        }catch{
            message="Could not save track information. "+error.localizedDescription
            return false
        }
    }
    @Published var sort="Order"
    @Published var reversed=false
    @Published private(set) var tagList=[String]()
    private(set) var tagged=Set<String>()
    let tagStore:TagStore
    private func showTags() {
        let next=tagStore.ids.filter {tracks[$0] != nil}
        guard next != tagList else{return}
        tagged=Set(next);tagList=next
        Stems.shared.plan()
    }
    @discardableResult func editTags(_ edit:TagStore.Edit,_ ids:[String]=[],before target:String="")->Int {
        let picked=selectedTracks,row=selection.rows.first
        let count=tagStore.edit(edit,ids,before:target)
        if let note=tagStore.note {message=note}
        if count>0,edit == .add {editOrder.discardRedo()}
        if count>0,![.add,.undo].contains(edit) {
            pushStep(smart:false)
        }
        showTags()
        if folder==TagStore.folder {
            rebuild()
            if let row,!entries.isEmpty,!picked.contains(where:tagged.contains) {selectedIndex=min(row,entries.count-1)}
        }
        return count
    }
    @Published var masterKey = ""
    @Published var played=[String]()
    private(set) var playedSet=Set<String>()
    @Published var playFilter="All" { didSet {if !restoringView {rebuild()}} }
    @Published var tagFilter=TagFilter() { didSet {if !restoringView,tagFilter != oldValue {rebuild()}} }
    private lazy var playTiming=PlayTiming(self,sets:.shared)
    func markPlayed(_ id:String){
        guard tracks[id] != nil,playedSet.insert(id).inserted else{return}
        played.append(id)
        if folder=="session" || playFilter != "All" {rebuild()}
    }
    func mark(played ids:[String]) {
        played=ids;playedSet=Set(ids)
        if folder=="session" || playFilter != "All" {rebuild()}
    }
    func resetPlayed(){
        playedSet.removeAll();played=[]
        for key in savedViews.keys {savedViews[key]?.playFilter="All"}
        savedViews["session"]=nil
        playFilter="All"
        playTiming.reset()
    }
    @Published var exportBusy = false
    lazy var stick = StickSettings(library: data.appendingPathComponent("device.json"), folder: previews ? nil : StickSettings.rekordbox, saves: !previews)
    var deviceMenus: DeviceMenus { get { stick.menus } set { stick.menus = newValue } }
    private var watches=Set<AnyCancellable>()
    func refreshMaster() {
        defer {quick.follow()}
        guard let d=visible.first(where:{$0.isMaster}),d.loaded else {
            if !masterKey.isEmpty {masterKey=""}
            return
        }
        let key=CueKernel.camelot(d.key,shift:d.semitones) ?? ""
        if masterKey != key {masterKey=key}
    }
    func settings(){
        guard panel == nil else{return}
        units.forEach{$0.releaseHeld()}
        filterFocus=false
        NSApp.keyWindow?.makeFirstResponder(nil)
        panel = .settings
    }
    private(set) var catalog:LibrarySource
    private(set) var original:TrackTable<Song>
    private(set) var held:[String:[String]]
    private(set) var tracks:TrackTable<Song>
    let previews=CommandLine.arguments.contains("--preview")
    lazy var covers:Covers? = previews ? nil:Covers()
    lazy var files:FileTags? = previews ? nil:FileTags()
    func renew(_ next:StudioEvidence) {evidence=next}
    let data:URL
    let saves:Bool
    var visible:[Deck] { Array(units.prefix(count)) }
    var current:Deck {units[active-1]}
    var lists:[Shelf] {(cut.songs.isEmpty ? custom:custom.map(cut.trimmed))+(twins.isEmpty ? shelved:shelved.filter {!twins.contains($0.id)})}
    var shelf:Shelf? { lists.first{$0.id==folder} }
    var headline:String { folder=="session" ? "Session" : folder==TagStore.folder ? TagStore.name : folder==PlayHistory.folder ? PlayHistory.name : folder==Upkeep.folder ? Upkeep.name : folder==CompareLists.folder ? CompareLists.name : past.set(folder)?.title ?? shelf?.shown ?? "All tracks" }
    var remaining:Int { catalog.tracks.count }
    func song(on deck:Deck)->Song? {
        guard let song=tracks[deck.id],song.recording==deck.recording else{return nil}
        return song
    }
    var loaded:[String:Int] { Dictionary(units.prefix(count).filter{song(on:$0) != nil}.map{($0.id,$0.number)},uniquingKeysWith:{a,_ in a}) }
    private var prior=[Int:String]()
    private var loadVersions=[Int:Int]()
    private var versions=[String:Int]()
    nonisolated static func readCatalog(_ url:URL=studioURL("Data/catalog.json")) throws -> LibrarySource {
        let bytes=try Data(contentsOf:url,options:.mappedIfSafe)
        let lib=try LibrarySource.read(bytes) ?? JSONDecoder().decode(LibrarySource.self,from:bytes)
        guard lib.places.count == lib.tracks.count,
              lib.tracks.allSatisfy({ abs($0.duration) < Double(Int.max) && abs($0.bpm) < Double(Int.max) }) else { throw CocoaError(.fileReadCorruptFile) }
        return lib
    }
    init(data:URL=studioURL("Data"),saves:Bool = !CommandLine.arguments.contains("--preview")) throws {
        self.data=data
        self.saves=saves
        CueKernel.letters={CueProfile.current?.letters}
        var evidence:StudioEvidence?,found:Result<LibrarySource,Error>?,rules:(smart:SmartStore,tags:MyTagStore)?
        withUnsafeMutablePointer(to:&evidence) {evidence in
            withUnsafeMutablePointer(to:&found) {found in
              withUnsafeMutablePointer(to:&rules) {rules in
                nonisolated(unsafe) let evidence=evidence,found=found,rules=rules
                DispatchQueue.concurrentPerform(iterations:4) {n in
                    if n==0 {found.pointee=Result {try Self.readCatalog(data.appendingPathComponent("catalog.json"))}}
                    else if n==2 {rackWarm()}
                    else if n==3 {rules.pointee=(SmartStore(data,saves:saves),MyTagStore(data,saves:saves))}
                    else {evidence.pointee=StudioEvidence(url:data.appendingPathComponent("intervals.json"))}
                }
              }
            }
        }
        self.evidence=evidence!
        smart=rules!.smart
        TrackPalette.name(smart.colors)
        mytags=MyTags(rules!.tags)
        Loudness.open(saves ? data.appendingPathComponent("loudness.bin"):nil)
        EarlierSets.shared.open(data,saves:saves)
        var journal=BrowserJournal(url:data.appendingPathComponent("changes.json"))
        var saved=journal.open()
        removals=Removals(data,saves:saves)
        added=AddedStore(data,saves:saves)
        let fresh=saves && (try? found!.get()) != nil
        var start=try LibraryUpdate(try FirstCatalog.take(found!,data,saves:saves),added,removals,saved.rows,journal:saved.bytes,fresh:fresh)
        let moves=start.moves
        if fresh,!moves.isEmpty,added.settle(moves,start.plain,&journal,saved.rows) != nil {
            saved=journal.open()
            start=try LibraryUpdate(start.plain,added,removals,saved.rows,journal:saved.bytes,fresh:true)
        }
        plain=start.plain;turn=start.turn
        whole=start.whole;cut=start.cut;aside=start.aside
        self.journal=saves ? journal:BrowserJournal(url:nil)
        catalog=start.source
        original=start.original
        tracks=start.tracks
        held=start.held
        allIDs=start.source.tracks.map(\.id)
        shelves=SharedFile(data.appendingPathComponent("playlists.json"))
        tagStore=TagStore(saves ? data.appendingPathComponent(TagStore.file):nil)
        let lists=shelves.read(Shelf.self)
        history=saved.rows
        showTags()
        custom=AddedMove.single(lists.rows,moves)
        smart.host(added.rows)
        _=smart.follow(Set(history.map(\.original.id)),tracks,original)
        smart.without(cut.songs)
        renewMyTags(nil)
        _=smart.tags(mytags)
        shelved=smart.lists(catalog.lists)
        StudioCovers.changed.sink { [weak self] paths in
            guard let self else { return }
            coverOrder.invalidate(paths)
            if sort == "Cover" { replay() }
        }.store(in:&watches)
        NotificationCenter.default.publisher(for:.NSCalendarDayChanged).receive(on:RunLoop.main)
            .sink {[weak self] _ in self?.smart.day();self?.showSmart()}.store(in:&watches)
        twins=twinned()
        followStems()
        _=playTiming
        for d in units {
            d.editOrder=editOrder
            d.onEdit={ [weak self] deck, action in self?.save(deck,action) }
            d.settled={ [weak self] deck in self?.settled(deck.id) ?? [] }
            Publishers.CombineLatest4(d.$isMaster,d.$rate,d.$keyLock,d.$keyShift)
                .receive(on:RunLoop.main).sink{ [weak self] _ in self?.refreshMaster() }.store(in:&watches)
            if !previews {
                if UserDefaults.standard.object(forKey:"studio.keyLock") as? Bool == false {d.toggleKeyLock()}
                d.showPads = UserDefaults.standard.object(forKey:"studio.showPads") as? Bool ?? true
                let zoom=UserDefaults.standard.object(forKey:"studio.zoom") as? Int ?? 1
                d.adjustZoom(Double(zoom)-d.zoomLevel)
            }
        }
        if !previews && UserDefaults.standard.integer(forKey:"studio.decks")==4 {count=4;KeyboardPlans.shared.decks(4)}
        folder=startFolder(UserDefaults.standard.string(forKey:"studio.folder"),Date())
        reveal(folder)
        rebuild()
        let back=saves ? Resume.open(data,UserDefaults.standard.stringArray(forKey:"studio.loaded")):nil
        restoreDecks(1...count,back?.ids)
        if let back {Resume.bring(back,to:visible)}
        if saves,saved.note != nil {try? self.journal.append([],after:history)}
        if saves,lists.note != nil {persist(custom)}
        if let note=saved.note ?? lists.note ?? tagStore.note ?? smart.note ?? removals.note ?? mytags.note ?? added.note {message=note} else {announceHeld()}
        past.refresh()
        ordering.warm(catalog.tracks,saved:saves && catalog.tracks.count>1000 ? data.appendingPathComponent("order.bin"):nil)
        if saves {resume=Resume(self)}
        prime(after:.seconds(2))
    }
    private(set) var resume:Resume?
    func startFolder(_ last:String?,_ today:Date)->String {
        guard let last,lists.contains(where:{$0.id==last && $0.kind != 1}) else{return "all"}
        return last
    }
    private func reveal(_ id:String) {
        var parent=lists.first{$0.id==id}?.parent
        for _ in 0..<10 {
            guard let next=parent,next != "root" else{return}
            opened.insert(next)
            parent=lists.first{$0.id==next}?.parent
        }
    }
    private func restoreDecks(_ numbers:ClosedRange<Int>,_ ids:[String]?=nil) {
        let last=ids ?? UserDefaults.standard.stringArray(forKey:"studio.loaded") ?? [],was=active
        for n in numbers where units[n-1].id.isEmpty && last.indices.contains(n-1) {
            guard let song=tracks[last[n-1]],FileManager.default.fileExists(atPath:song.path) else{continue}
            load(song.id,to:n)
        }
        active=was
    }
    private lazy var announced=Set(UserDefaults.standard.stringArray(forKey:"studio.heldEdits") ?? [])
    private func announceHeld() {
        let current=Set(held.flatMap {id,groups in groups.map {id+" "+$0}}),new=current.subtracting(announced)
        guard current != announced else{return}
        announced=current
        if !previews {UserDefaults.standard.set(current.sorted(),forKey:"studio.heldEdits")}
        if !new.isEmpty {
            message="Rekordbox changed the same field as \(new.count==1 ? "one":"\(new.count)") of your edits. The Rekordbox value is shown. Your edit stays in Changes."
        }
    }
    private func corrections(_ id:String)->[(slot:String,change:Revision)] {
        guard let now=tracks[id] else{return []}
        return history.compactMap { change in
            guard change.original.id==id,let slot=change.placed,let own=change.standing(in:now) else{return nil}
            guard let time=change.proposed.hot[slot],let kept=now.hot[own],abs(time-kept)<0.002 else{return nil}
            return (own,change)
        }
    }
    private var templated:(songs:Int,on:Bool)?
    private func follows(_ song:Song,_ vocals:[[Double]]=[])->Bool {
        CueKernel.follows(bpm:song.tempo,first:song.first,duration:song.duration,hot:song.hot,memory:song.memory,vocals:vocals,genre:song.genre)
    }
    private var template:Bool {
        let count=tracks.count
        if let known=templated,known.songs==count {return known.on}
        var cued=0,kept=0
        tracks.values.withUnsafeBufferPointer { songs in
            for n in stride(from:0,to:songs.count,by:max(1,songs.count/400)) where !songs[n].hot.isEmpty {
                cued+=1
                if follows(songs[n]) {kept+=1}
            }
        }
        templated=(count,cued>=20 && kept*10>=cued*9)
        return templated!.on
    }
    func keeps(_ song:Song)->Bool {
        if song.guarded {return true}
        if template || follows(song,voices(song)) {return false}
        return original[song.id]?.sameLayout(song) != false || !history.contains {$0.original.id==song.id && $0.analysis && !$0.original.sameLayout($0.proposed)}
    }
    func fixed(_ song:Song)->Bool {keeps(song)}
    func settled(_ id:String)->[String] {
        tracks[id]?.locked==true ? Deck.letters:Array(Set(corrections(id).map(\.slot))).sorted()
    }
    private func place(_ song:Song,on decks:[Deck],calm:Bool=false,keep:Bool=false) {
        let plan=CuePlan(bpm:song.tempo,first:song.first,hot:song.hot,memory:song.memory,pinkHot:song.pinkHot,pinkMemory:song.pinkMemory,beats:song.beats)
        Deck.apply(plan,colorLocks:song.manualColors ?? [:],colors:song.cueColors,loops:song.loops,protected:fixed(song),
                   tempo:decks.isEmpty ? nil:song.tempoMap,changing:song.changing,calm:calm,keep:keep,to:decks)
        for deck in decks {
            loadVersions[deck.number]=versions[song.id]
        }
    }
    func save(_ deck:Deck,_ action:String) {
        guard var s=tracks[deck.id] else{message="This track left the library. The edit is not saved.";return}
        if s.recording != deck.recording || versions[s.id,default:0] != loadVersions[deck.number] {
            message="This track has newer changes. Reload it to edit."
            return
        }
        let before=s
        s.hot=deck.hot;s.memory=deck.memory
        if !s.changing {
            s.first=deck.first
            s.bpm=deck.gridded ? deck.bpm:original[s.id]?.bpm ?? s.bpm
        }
        s.gridded(from:before,original[s.id])
        s.pinkHot=deck.pinkHot;s.pinkMemory=deck.pinkMemory
        if action.hasPrefix("Vocal color ") || action=="Undo" || action=="Redo" || action.hasPrefix("Reassign ") || action.hasPrefix("Clear "){s.manualColors=deck.manualColors}
        if action.hasPrefix("Cue color "),s.manualColors ?? [:] != deck.manualColors {s.manualColors=deck.manualColors.isEmpty ? nil:deck.manualColors}
        s.cueColors=deck.colors.saved
        s.setLoops(deck.loops)
        guard s != before else{return}
        let change=Revision(date:Date(),action:action,original:before,proposed:s)
        if !deck.followed.isEmpty {hint("\(deck.followed.formatted(.list(type:.and))) moved along with \(action.suffix(1)). ⌘Z undoes it.")}
        do {
            guard saves else{return}
            try journal.append([change],after:history)
            tracks[s.id]=s; history.append(change)
            if s.bpm != before.bpm {followSmart([s.id])}
            let moved=quick.renew([s])
            if sort=="BPM",s.bpm != before.bpm {lastOrder=nil;rebuild()} else if moved {refilter()}
            versions[s.id,default:0]+=1;loadVersions[deck.number]=versions[s.id]
            place(s,on:units.filter {$0 !== deck && $0.recording==deck.recording})
        } catch { message="Could not save this edit. "+error.localizedDescription }
    }
    func choose(_ id:String){
        filterFocus=false
        NSApp?.keyWindow?.makeFirstResponder(nil)
        guard id != folder else{return}
        if playingOrder.close(self) {lastOrder=nil}
        past.leave(folder,to:id)
        let top=topIndex.flatMap {entries.indices.contains($0) ? entries[$0]:nil}
        savedViews[folder]=BrowserState(query:query,sort:sort,reversed:reversed,playFilter:playFilter,tagFilter:tagFilter,quick:quick.own,selection:wanted,top:top)
        savedViews[CompareLists.folder]=nil
        let view=savedViews[id] ?? BrowserState()
        restoringView=true
        folder=id
        query=view.query
        sort=view.sort
        reversed=view.reversed
        playFilter=view.playFilter
        tagFilter=view.tagFilter
        quick.show(view.quick)
        restoringView=false
        if !previews && folder != "session" && folder != "tags" && folder != CompareLists.folder && !paged && !past.owns(folder) {UserDefaults.standard.set(folder,forKey:"studio.folder")}
        rebuild(keeping:view.selection)
        restoredTopIndex=view.top.flatMap {entries.firstIndex(of:$0)}
        topIndex=restoredTopIndex
    }
    private func folded(_ text:String)->String {
        text.folding(options:[.caseInsensitive,.diacriticInsensitive,.widthInsensitive], locale:nil)
    }
    private func searchable(_ id:String)->String {
        if let cached=searchText[id] {return cached}
        guard let t=tracks[id] ?? past.song(id) else{return ""}
        let fields=[t.title,t.artist,t.album,t.genre,t.style ?? "",t.key,CueKernel.camelot(t.key) ?? "",
                    t.label ?? "",t.comment ?? "",t.released,tagText(id) ?? ""]
        let value=folded(fields.joined(separator:"\n"))
        searchText[id]=value
        return value
    }
    private func prime(after pause:Duration) {
        priming?.cancel()
        primed=0
        priming=Task(priority:.background) {[weak self] in
            try? await Task.sleep(for:pause)
            while !Task.isCancelled,self?.primeSome()==true {try? await Task.sleep(for:.milliseconds(12))}
        }
    }
    private func primeSome()->Bool {
        if primed==0 {searchText.reserveCapacity(allIDs.count)}
        let end=DispatchTime.now().uptimeNanoseconds+400_000
        while primed<allIDs.count {
            let next=min(primed+8,allIDs.count)
            for id in allIDs[primed..<next] {_=searchable(id)}
            primed=next
            if DispatchTime.now().uptimeNanoseconds>=end {break}
        }
        return primed<allIDs.count
    }
    func applyQuery() { if query != appliedQuery {rebuild()} }
    func rebuild() {
        rebuild(keeping:wanted,also:selection.rows.count>1 ? selection.rows.filter {entries.indices.contains($0)}.map {entries[$0]}:[])
    }
    func content(_ folder:String)->[String] {
        folder=="session" ? Array(played.reversed()) : folder=="tags" ? tagList : folder==CompareLists.folder ? compare.fresh() : past.set(folder)?.tracks ?? custom.first{$0.id==folder}?.ids ?? lists.first{$0.id==folder}?.ids ?? (folder==Upkeep.folder || past.owns(folder) ? [] : allIDs)
    }
    private func rebuild(keeping primary:BrowserEntry?,also members:[BrowserEntry]=[]) {
        appliedQuery=query
        let loose=folder=="session" || folder=="tags" || folder==CompareLists.folder
        let ids=content(folder)
        let camelot=sort=="Key" && UserDefaults.standard.object(forKey:"studio.camelot") as? Bool != false
        if lastOrder?.column != sort || lastOrder?.reversed != reversed || lastOrder?.camelot != camelot || lastOrder?.ids != ids {
            lastOrder=BrowserOrder(ids:ids,column:sort,reversed:reversed,camelot:camelot,ordered:orderedEntries(ids,camelot:camelot))
            quick.list(lastOrder!.ordered)
        }
        let terms=folded(quick.words(typed:query)).split(whereSeparator:{$0.isWhitespace}).map(String.init)
        var next=lastOrder!.filtered(terms,text:searchable)
        if playFilter != "All" {
            next.removeAll {!past.fits($0.track,playFilter)}
        }
        if !tagFilter.isEmpty {
            let fits=mytags.fits(tagFilter)
            next.removeAll {!fits.contains($0.track)}
        }
        if custom.contains(where:{$0.id==folder}) || loose || past.owns(folder) {next.removeAll {tracks[$0.track]==nil && past.song($0.track)==nil}}
        passed=next
        place(quick.sift(next),primary,members)
    }
    func refilter() {
        let members=selection.rows.count>1 ? selection.rows.filter {entries.indices.contains($0)}.map {entries[$0]}:[]
        place(quick.sift(passed,fresh:false),wanted,members)
    }
    func unfilter() {
        let bare=playFilter=="All" && tagFilter.isEmpty
        restoringView=true
        playFilter="All"
        tagFilter=TagFilter()
        restoringView=false
        if bare {refilter()} else {rebuild()}
    }
    private func place(_ next:[BrowserEntry],_ primary:BrowserEntry?,_ members:[BrowserEntry]) {
        let loose=folder=="session" || folder=="tags"
        defer {covered=primary.flatMap {$0==selectedEntry || !passed.contains($0) ? nil:($0,selectedEntry)}}
        entries=next
        trackTimes = TrackTimes(next) { tracks[$0.track]?.duration }
        rows=next.map(\.track)
        var kept=IndexSet()
        if loose {
            let old=Set(members.map(\.track))
            if !old.isEmpty {kept=IndexSet(next.indices.filter {old.contains(next[$0].track)})}
        } else {
            let old=Set(members)
            if !old.isEmpty {kept=IndexSet(next.indices.filter {old.contains(next[$0])})}
        }
        let same=primary.flatMap {rows.firstIndex(of:$0.track)}
        guard let index=primary.flatMap({next.firstIndex(of:$0)}) ?? (loose ? same:nil) ?? kept.first ?? same ?? primary.flatMap({passed.firstIndex(of:$0)}).flatMap(quick.near) ?? rows.indices.first else{
            selectedIndex=nil
            return
        }
        kept.insert(index)
        anchor=index;base=[]
        mark(index,kept)
    }
    private func orderedEntries(_ ids:[String], camelot:Bool)->[BrowserEntry] {
        coverOrder.cancel()
        let next=ids.enumerated().map {BrowserEntry(track:$0.element,position:$0.offset)}
        if let order=playingOrder.shown(folder,ids,removals.orders) {return order.map {next[$0]}}
        guard sort != "Order" else {return reversed ? next.reversed():next}
        let column=sort
        func number(_ value:(Song)->Double)->[Double] {ids.map {id in tracks[id].map(value) ?? 0}}
        func text(_ value:(Song)->String)->[Double] {ordering.text(ids.map {id in tracks[id].map(value) ?? ""},column)}
        let last:Double=reversed ? -.infinity:.infinity
        func own(_ value:KeyPath<Song,Int?>)->[Double] {ids.map {id in tracks[id]?[keyPath:value].map(Double.init) ?? last}}
        func amount(_ value:KeyPath<TrackFacts,Int?>)->[Double] {
            ids.map {id in catalog.facts[id]?[keyPath:value].map(Double.init) ?? last}
        }
        func word(_ value:KeyPath<TrackFacts,String?>)->[Double] {
            sorted(ids.map {id in value == \.tags ? tagText(id) ?? "":catalog.facts[id]?[keyPath:value] ?? ""})
        }
        func sorted(_ words:[String])->[Double] {
            zip(words,ordering.text(words,column)).map {$0.isEmpty ? last:$1}
        }
        let keys:[Double]
        switch column {
        case "Cover":keys=coverOrder.keys(ids, in:self, missing:last)
        case "BPM":keys=number {$0.tempo}
        case "Time":keys=ids.map {id in tracks[id].flatMap {$0.duration>0 ? $0.duration:nil} ?? last}
        case "Rating":keys=number {-Double($0.rating)}
        case "Color":keys=number {Double($0.color<2 ? 10-$0.color:$0.color)}
        case "Year":keys=number {Double($0.shownYear ?? 0)}
        case "Artist":keys=text {$0.artist}
        case "Album":keys=text {$0.album}
        case "Label":keys=text {$0.label ?? ""}
        case "Comments":keys=text {$0.comment ?? ""}
        case "Genre":keys=text {$0.genre}
        case "Key":
            var names=[String:String]()
            keys=text { song in
                if let name=names[song.key] {return name}
                let name=CueKernel.label(song.key,camelot:camelot)
                names[song.key]=name
                return name
            }
        case "Release":keys=text {$0.released}
        case "Location":keys=text {$0.path}
        case "File type":keys=text {$0.fileType}
        case "File name":keys=text {$0.fileName}
        case "Date added":keys=word(\.added)
        case "Date created":keys=word(\.created)
        case "My Tag":keys=word(\.tags)
        case "Composer":keys=sorted(ids.map {id in tracks[id]?.composer ?? ""})
        case "Play count":keys=ids.map {id in (past.plays(id) ?? catalog.facts[id]?.plays).map(Double.init) ?? last}
        case "Last played":keys=ids.enumerated().map {past.moment(folder,$0.offset,$0.element) ?? last}
        case "Track number":keys=own(\.track)
        case "Disc":keys=own(\.disc)
        case "Bitrate":keys=amount(\.bitrate)
        case "Sample rate":keys=amount(\.rate)
        case "Bit depth":keys=amount(\.depth)
        case "Size":keys=amount(\.size)
        default:keys=text {$0.title}
        }
        return BrowserOrdering.arrange(next,keys,descending:reversed)
    }
    @Published private(set) var refresh=(count:0,rows:0,own:false)
    var settled:Bool {
        let waits=panel == .edits && Publishing.shared.settling
        guard panel==nil || waits,!exportBusy,dragged.isEmpty,NSEvent.pressedMouseButtons==0 else{return false}
        guard let window=NSApp?.mainWindow else{return true}
        return waits || window.attachedSheet==nil && (filterFocus || !(window.firstResponder is NSTextView))
    }
    /// The same rows in the new order of one list. A row that left gives its nearest successor.
    private static func follow(_ wanted:[BrowserEntry],_ old:[String],_ new:[String])->[BrowserEntry:BrowserEntry] {
        if old==new {return Dictionary(uniqueKeysWithValues:Set(wanted).map {($0,$0)})}
        var places=[String:[Int]]()
        for (i,id) in new.enumerated() {places[id,default:[]].append(i)}
        var seen=[String:Int](),next:BrowserEntry?,ranks=[Int]()
        for id in old {ranks.append(seen[id,default:0]);seen[id,default:0]+=1}
        var moved=[Int:BrowserEntry]()
        let positions=Set(wanted.map(\.position))
        for i in old.indices.reversed() {
            if let found=places[old[i]],found.indices.contains(ranks[i]) {next=BrowserEntry(track:old[i],position:found[ranks[i]])}
            if positions.contains(i) {moved[i]=next}
        }
        return Dictionary(wanted.compactMap {entry in moved[entry.position].map {(entry,$0)}},uniquingKeysWith:{a,_ in a})
    }
    func reselect(_ found:[BrowserEntry]) {rebuild(keeping:found.first,also:found.count>1 ? found:[])}
    func move(_ moves:[AddedMove],_ plain:LibrarySource)->Bool {
        guard saves,let rows=added.settle(moves,plain,&journal,history) else{return false}
        let ids=Dictionary(moves.map {($0.from,$0.to)},uniquingKeysWith:{a,_ in a})
        func now(_ id:String)->String {ids[id] ?? id}
        func entry(_ old:BrowserEntry)->BrowserEntry {BrowserEntry(track:now(old.track),position:old.position)}
        history+=rows
        custom=AddedMove.single(shelves.read(Shelf.self).rows,moves)
        _=tagStore.edit(.add,[],before:"")
        for deck in units where ids[deck.id] != nil {
            if let move=moves.first(where:{$0.song.recording==deck.recording}) {deck.become(move.to,uuid:move.uuid)}
        }
        prior=prior.mapValues(now)
        loadedEntries=loadedEntries.mapValues {($0.folder,entry($0.entry))}
        for (id,view) in savedViews {
            savedViews[id]?.selection=view.selection.map(entry);savedViews[id]?.top=view.top.map(entry)
        }
        for (from,to) in ids {versions[to]=versions.removeValue(forKey:from)}
        for at in browserUndo.indices.reversed() where browserUndo[at].contains(where:{ids[$0.original.id] != nil}) {removeUndo(at:at)}
        for at in emptySteps.indices {
            guard case .deleted(var deletion)=emptySteps[at],deletion.shelf.ids.contains(where:{ids[$0] != nil}) else {continue}
            deletion.shelf.ids=deletion.shelf.ids.map(now)
            deletion.shelf=AddedMove.single([deletion.shelf],moves)[0]
            emptySteps[at] = .deleted(deletion)
        }
        played=played.map(now);playedSet=Set(played)
        if !previews,let last=UserDefaults.standard.stringArray(forKey:"studio.loaded") {UserDefaults.standard.set(last.map(now),forKey:"studio.loaded")}
        EarlierSets.shared.reload()
        resume?.stir()
        return true
    }
    @discardableResult func adopt(_ next:LibraryUpdate,own:RemovalShift?=nil,still:Bool=false)->Bool {
        guard next.edits==history.count,own != nil || next.turn==added.turn else{return false}
        var next=next
        if own==nil {next.place(removals.place(next.whole,fresh:false))}
        let back=cut.songs.subtracting(next.cut.songs),steady=cut.songs==next.cut.songs
        func follow(_ id:String,_ wanted:[BrowserEntry],_ old:[String])->[BrowserEntry:BrowserEntry] {
            own?.folder==id ? own!.follow(wanted):Self.follow(wanted,old,content(id))
        }
        let past=(catalog,original,tracks),top=topIndex ?? 0,shown=entries
        let words=Dictionary(uniqueKeysWithValues:searchText.keys.map {($0,tagText($0))})
        let kept=selection.rows.filter {shown.indices.contains($0)}.map {shown[$0]},primary=selectedEntry
        let folders=Set(savedViews.keys).union(loadedEntries.values.map(\.folder)).union([folder]).filter {!["session","tags",Upkeep.folder,CompareLists.folder].contains($0) && !self.past.owns($0)}
        let old=Dictionary(uniqueKeysWithValues:folders.map {($0,content($0))})
        catalog=next.source;original=next.original;tracks=next.tracks;held=next.held
        quick.drop()
        whole=next.whole;cut=next.cut;aside=next.aside;plain=next.plain
        if own != nil,turn != next.turn {
            smart.host(added.rows)
            _=smart.follow(added.songs.map(\.id),tracks,original)
            renewMyTags(nil)
        }
        turn=next.turn
        if own==nil {
            let rules=next.smart ?? smart.renewed()
            rules.take(smart)
            if next.smart==nil {rules.host(added.rows);_=rules.follow(Set(history.map(\.original.id)),tracks,original)}
            smart=rules
            TrackPalette.name(smart.colors)
            renewMyTags(next.mytags ?? mytags.store.renewed())
            _=smart.tags(mytags)
        } else if !back.isEmpty {_=smart.follow(back,tracks,original)}
        smart.without(cut.songs)
        if own != nil,!steady {renewMyTags(nil)}
        for (id,was) in words where was != tagText(id) {searchText[id]=nil}
        _=pruneFilters()
        shelved=smart.lists(catalog.lists)
        allIDs=catalog.tracks.map(\.id)
        twins=twinned()
        showTags()
        lastOrder=nil
        for id in next.changed {
            searchText[id]=nil
            guard let was=past.2[id],let now=tracks[id] else{continue}
            let moved = !was.sameCues(now) || was.varies != now.varies || now.varies != nil && (was.stamp != now.stamp || was.anlz != now.anlz)
            if moved {versions[id,default:0]+=1}
            for d in units where d.recording==now.recording {
                d.updateInfo(key:now.key,genre:now.genre,title:now.title,artist:now.artist)
                d.updateArtwork(now.artwork,override:now.artOverride)
            }
            if moved {place(now,on:units.filter {$0.recording==now.recording && (!$0.playing || next.live.contains(id))})}
        }
        for (id,view) in savedViews {
            guard let ids=old[id] else{continue}
            let map=follow(id,[view.selection,view.top].compactMap {$0},ids)
            savedViews[id]?.selection=view.selection.flatMap {map[$0]}
            savedViews[id]?.top=view.top.flatMap {map[$0]}
        }
        for (n,loaded) in loadedEntries {
            guard let ids=old[loaded.folder] else{continue}
            loadedEntries[n]=follow(loaded.folder,[loaded.entry],ids)[loaded.entry].flatMap {$0.track==loaded.entry.track ? (loaded.folder,$0):nil}
        }
        if folder != "all",let ids=old[folder],!ids.isEmpty,!lists.contains(where:{$0.id==folder}) {folder="all"}
        let ahead=top>0 ? Array(shown.dropFirst(top).prefix(64)):[BrowserEntry]()
        let map=old[folder].map {follow(folder,kept+ahead+[primary].compactMap {$0},$0)}
        func now(_ entry:BrowserEntry)->BrowserEntry {map?[entry] ?? entry}
        rebuild(keeping:primary.map(now),also:kept.count>1 ? kept.map(now):[])
        let places=Dictionary(entries.enumerated().map {($1,$0)},uniquingKeysWith:{a,_ in a})
        let shift=ahead.enumerated().lazy.compactMap {offset,entry in places[now(entry)].map {$0-top-offset}}.first
        if top>0 {topIndex=max(0,top+(shift ?? 0))}
        refresh=(refresh.count+1,shift ?? 0,own != nil && !still)
        if own==nil || !steady {self.past.refresh()}
        objectWillChange.send()
        refreshMaster()
        DispatchQueue.global(qos:.utility).async {withExtendedLifetime(past) {}}
        announceHeld()
        prime(after:.milliseconds(500))
        if message.isEmpty,next.added>0,past.2.count>0 {hint("\(next.added.formatted()) new \(next.added==1 ? "track":"tracks") from Rekordbox.")}
        return true
    }
    func select(_ entry:BrowserEntry) {
        selectedIndex=selectedEntry==entry ? selectedIndex:entries.firstIndex(of:entry)
    }
    func arrange(_ by:String){if playingOrder.cancel(self),by=="Order" {return};reversed=sort==by ? !reversed:false;sort=by;rebuild()}
    func move(_ delta:Int,deck:Int?=nil) {
        var anchor=selectedIndex
        if let d=deck {
            guard (1...count).contains(d) else{return}
            let id=units[d-1].id
            if let loaded=loadedEntries[d],loaded.folder==folder,loaded.entry.track==id,
               let i=entries.firstIndex(of:loaded.entry) {anchor=i}
            else {anchor=selected==id ? selectedIndex:rows.firstIndex(of:id)}
        }
        let i=(anchor ?? (delta>0 ? -1:rows.count))+delta
        guard rows.indices.contains(i) else{return}
        selectedIndex=i
        if let d=deck{load(rows[i],to:d)}
    }
    @discardableResult func load(_ id:String?,to n:Int,undo:Bool=false)->Bool {
        guard let id,let s=tracks[id],(1...count).contains(n) else{return false}
        let d=units[n-1]
        if undo {
            guard d.canUnload else {hint("Pause deck \(n) to undo the load.");return false}
        } else if d.playing && UserDefaults.standard.bool(forKey:LoadLock.key) {
            message="Pause deck \(n) before loading a track."
            return false
        }
        if d.id != id && !d.id.isEmpty {prior[n]=d.id}
        if undo {loadOrder[n]=nil}
        else if d.id != id {
            let order=editOrder.record()
            previousLoadOrder[n]=loadOrder[n] ?? previousLoadOrder[n] ?? order
            loadOrder[n]=prior[n] != nil && prior[n] != id ? order:nil
        }
        loadedEntries[n]=selectedEntry.flatMap { $0.track==id ? (folder,$0):nil }
        playTiming.clear(n)
        SongPreview.shared.loaded(id)
        active=n
        let cached=s.locked || UserDefaults.standard.object(forKey:"studio.useEvidence") as? Bool == false ? nil:evidence.intervals(id:id,uuid:s.uuid,path:s.path)
        d.load(id:id,uuid:s.uuid,title:s.title,artist:s.artist,key:s.key,genre:s.genre,path:s.path,duration:s.duration,bpm:s.tempo,first:s.first,hot:s.hot,memory:s.memory,pinkHot:s.pinkHot,pinkMemory:s.pinkMemory,vocals:cached ?? original[id]?.intervals ?? [],colorLocks:s.manualColors ?? [:],colors:s.cueColors,loops:s.loops,protected:fixed(s),artwork:s.artwork,artOverride:s.artOverride,tints:s.tints,analysis:s.anlz,tempo:s.tempoMap,varies:s.changing)
        d.beyond=s.beyondWords
        loadVersions[n]=versions[id,default:0]
        if !previews {
            let last=UserDefaults.standard.stringArray(forKey:"studio.loaded") ?? []
            UserDefaults.standard.set(units.indices.map {units[$0].id.isEmpty && last.indices.contains($0) ? last[$0]:units[$0].id},forKey:"studio.loaded")
        }
        refreshMaster()
        Analyses.shared.loaded(id,in:self)
        AutoOffer.shared.loaded(id,in:self)
        objectWillChange.send()
        return true
    }
    func setCount(_ n:Int){
        if n<count {
            for d in units[n..<count] {
                for input in inputs.allObjects {input.quiet(d.number)}
                d.ungrip()
                d.releaseHeld()
                d.slipReverse(false)
                d.releaseLoopHand()
                d.stems.releaseHolds()
                d.pause()
                d.editingPad=nil
                d.showMemory=false
            }
            active=min(active,n)
        }
        count=n
        KeyboardPlans.shared.decks(n)
        if !previews {UserDefaults.standard.set(n,forKey:"studio.decks")}
        if n==4 {restoreDecks(3...4)}
        refreshMaster()
    }
    private func undoLoad(_ n:Int) {
        let id=units[n-1].id
        guard load(prior[n],to:n,undo:true) else{return}
        editOrder.undone { [weak self] in
            guard let self,n<=self.count else{return false}
            guard self.units[n-1].canUnload else {self.hint("Pause deck \(n) to redo the load.");return false}
            return id.isEmpty ? self.eject(n):self.tracks[id]==nil || self.load(id,to:n)
        }
    }
    @discardableResult func eject(_ n:Int)->Bool {
        guard (1...count).contains(n),!units[n-1].id.isEmpty else{return false}
        let d=units[n-1],id=d.id
        guard d.eject() else {hint(d.pauseToEject);return false}
        active=n
        prior[n]=id
        previousLoadOrder[n]=nil
        loadOrder[n]=editOrder.record()
        loadedEntries[n]=nil
        playTiming.clear(n)
        loadVersions[n]=nil
        if !previews {
            var last=UserDefaults.standard.stringArray(forKey:"studio.loaded") ?? []
            if last.indices.contains(n-1) {last[n-1]="";UserDefaults.standard.set(last,forKey:"studio.loaded")}
        }
        refreshMaster()
        objectWillChange.send()
        return true
    }
    private static var playlistConflict:SmartFault {
        SmartFault(errorDescription:"This playlist changed in another copy. Reopen NU CRATE before editing it again.")
    }
    @discardableResult func deletePlaylist(_ shelf:Shelf)->Bool {
        let before=custom
        var step:DeletedPlaylist?
        guard savePlaylists({newer in
            var lists=newer ?? before
            guard let i=lists.firstIndex(where:{$0.id==shelf.id}),lists[i]==shelf else{throw Self.playlistConflict}
            lists.remove(at:i)
            step=DeletedPlaylist(shelf:shelf,index:i,previous:i>0 ? lists[i-1].id:nil,
                                 next:i<lists.count ? lists[i].id:nil,wasOpen:folder==shelf.id)
            return lists
        }),let step else{return false}
        remember([])
        emptySteps.append(.deleted(step))
        hint("“\(shelf.name)” deleted. ⌘Z undoes it.")
        return true
    }
    private func restorePlaylist(_ deletion:DeletedPlaylist)->Bool {
        let before=custom,shelf=deletion.shelf
        guard savePlaylists({newer in
            var lists=newer ?? before
            guard !lists.contains(where:{$0.id==shelf.id}) else{throw Self.playlistConflict}
            deletion.insert(in:&lists)
            return lists
        }) else{return false}
        if deletion.wasOpen,folder=="all" {choose(shelf.id)}
        editOrder.undone { [weak self] in self?.deletePlaylist(shelf) ?? true }
        hint("“\(shelf.name)” restored.")
        return true
    }
    @discardableResult func persist(_ list:[Shelf])->Bool {
        savePlaylists {newer in
            guard let theirs=newer else{return list}
            let old=Dictionary(custom.map {($0.id,$0)},uniquingKeysWith:{a,_ in a})
            let mine=Dictionary(list.map {($0.id,$0)},uniquingKeysWith:{a,_ in a})
            let current=Dictionary(theirs.map {($0.id,$0)},uniquingKeysWith:{a,_ in a})
            for id in Set(old.keys).union(mine.keys) where mine[id] != old[id] && current[id] != old[id] && current[id] != mine[id] {
                throw Self.playlistConflict
            }
            var next=theirs.compactMap {shelf in
                guard let was=old[shelf.id] else{return shelf}
                return mine[shelf.id]==was ? shelf:mine[shelf.id]
            }
            let known=Set(theirs.map(\.id))
            next+=list.filter {!known.contains($0.id) && old[$0.id] != $0}
            return next
        }
    }
    private func savePlaylists(_ build:([Shelf]?) throws->[Shelf])->Bool {
        do {
            var next=[Shelf]()
            if saves {
                _=try shelves.write {newer in
                    next=try build(newer.map {try JSONDecoder().decode([Shelf].self,from:$0)})
                    return try JSONEncoder().encode(next)
                }
            } else {next=try build(nil)}
            let closed=custom.contains {$0.id==folder} && !next.contains {$0.id==folder}
            custom=next
            if closed {choose("all")} else {rebuild()}
            return true
        } catch {message=error.localizedDescription;return false}
    }
    func add(_ id:String,to shelf:String) {add([id],to:shelf)}
    func add(_ ids:[String],to shelf:String,at place:Int?=nil) {
        var items=custom
        guard let i=items.firstIndex(where:{$0.id==shelf}) else{putSongs(ids,in:shelf,at:place);return}
        let present=Set(items[i].ids),new=ids.filter {!present.contains($0)}
        guard !new.isEmpty else{hint((ids.count==1 ? "This track is":"These tracks are")+" already in “\(items[i].name)”.");return}
        items[i].ids.insert(contentsOf:new,at:min(place ?? .max,items[i].ids.count))
        guard persist(items) else{return}
        if let step:UInt64=try? added.ask(["do":"drop","own":[["list":shelf,"tracks":new]]]) {pushAdded(step)}
        hint("\(trackCount(new.count)) added to “\(items[i].name)”. ⌘Z undoes it.")
    }
    private(set) var dragged=[String]()
    private(set) var dragPayload:String?
    func beginDrag(_ id:String,_ ids:[String])->String {
        let payload=DeckDropTarget.prefix+id+":"+UUID().uuidString
        dragPayload=payload
        dragged=ids
        return payload
    }
    func endDrag(_ payload:String?) {
        guard dragPayload==payload else{return}
        dragPayload=nil
        dragged=[]
    }
    func drop(_ payloads:[String],on shelf:String)->Bool {
        guard let id=DeckDropTarget.identifier(payloads),tracks[id] != nil else{return false}
        let ids=payloads.first==dragPayload ? dragged:[id]
        if shelf==TagStore.folder {addTags(ids)} else {add(ids,to:shelf)}
        return true
    }
}

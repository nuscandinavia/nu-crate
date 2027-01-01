import SwiftUI
import StudioKit

@_silgen_name("nu_studio_notes")
private func notesAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct EditReviewReport:Decodable {
    enum Verdict:String,Decodable {
        case missing="none",agrees,unsure,disagrees
        var rank:Int {switch self {case .missing:0;case .agrees:1;case .unsure:2;case .disagrees:3}}
        var verb:String {switch self {case .missing:"has no evidence";case .agrees:"agrees";case .unsure:"is unsure";case .disagrees:"disagrees"}}
        var symbol:String {
            switch self {
            case .missing:"minus.circle"
            case .agrees:"checkmark.circle"
            case .unsure:"questionmark.circle"
            case .disagrees:"exclamationmark.circle.fill"
            }
        }
        var ink:Color {self == .missing ? Theme.tertiary:self == .agrees ? Theme.secondary:Theme.ink}
    }
    struct Note:Decodable {let field:String;let verdict:Verdict;let reason:String}
    struct Step:Codable,Equatable {let action:String;var at:Double?;var text:String?;var was:Double?;var from:String?}
    struct Opinion:Decodable {let verdict:Verdict;let reason:String;let fields:[Note];let pattern,reply:String?;let steps:[Step]?}
    struct Track:Decodable,Identifiable {
        let track,uuid,stamp,mark:String
        let protected,stale,waiting,queued,fresh:Bool
        let local,astra:Opinion?
        var id:String {track}
        private enum CodingKeys:String,CodingKey {case track="id",uuid,stamp,mark,protected,stale,waiting,queued,fresh,local,astra}
    }
    struct Issue:Decodable {let kind,text:String}
    let stage:String
    let tracks:[Track]
    let send,protected,other:Int
    let issue:Issue?
    var share:Double?
}

@MainActor final class EditReviews:ObservableObject {
    static var shared=EditReviews()
    @Published var report:EditReviewReport?
    @Published var started:Date?
    @Published var issue:String?
    @Published var canceled=false
    @Published var open:String?
    private var lifeline:Pipe?
    private var due=0,tried=[Int]()
    private let pause:Duration
    private weak var library:Library?
    private let tool:URL?
    private let queue:ReviewQueue
    init(tool:URL?=CommandLine.arguments.contains("--preview") ? nil:studioHelper("Kernel/target/release/studio_review"),pause:Duration = .seconds(20),queue:ReviewQueue?=nil) {(self.tool,self.pause,self.queue)=(tool,pause,queue ?? .shared)}

    func refresh() async {
        guard started==nil else{return}
        var latest:EditReviewReport?
        do {try await read([],input:nil) {latest=$0}} catch {if report==nil {issue="The review tool could not start."}}
        if started==nil,let latest {report=latest}
    }
    var asking:Bool {started != nil && report?.stage=="astra"}
    var codex:Bool {CodexLink.on}
    var judged:Set<String> {Set((report?.tracks ?? []).filter {$0.fresh && !$0.stale && $0.astra != nil}.map(\.id))}
    var pending:Bool {report?.tracks.contains {$0.stale || $0.local==nil || codex && $0.waiting} ?? false}
    func decides(_ result:AnalysisResult)->Bool {
        guard !AnalysisSettings.on(AnalysisSettings.ask),!result.original.authored else{return false}
        if result.ready==true {return true}
        guard codex,CodexAsk.current.every || CodexAsk.current == .unsure && !result.notes.isEmpty,issue==nil,!canceled else{return false}
        return report?.tracks.first {$0.fresh && $0.id==result.id}.map {$0.stale || $0.astra==nil} ?? true
    }
    func doubts(_ queue:ReviewQueue)->[EditReviewReport.Track] {
        (report?.tracks ?? []).filter {track in
            !track.fresh && !queue.noted(track.id) && (queue.asked(track.id) || track.needsEyes && !queue.kept(track))
        }
    }
    func follow(_ stamp:[Int],in lib:Library) async {
        library=lib
        if !codex {
            NoteTalk.shared.stop()
            if queue.noted {shelve()}
        }
        NoteTalk.shared.wake(in:lib)
        guard tool != nil,started==nil,stamp != tried else{return}
        if report==nil {await refresh()}
        do {try await Task.sleep(for:pause)} catch {return}
        guard started==nil,!lib.previews || pause < .seconds(1) else{return}
        if Analyses.shared.learn(in:lib) {return}
        tried=stamp
    }
    func send(_ ids:[String],in lib:Library) {
        library=lib
        if CodexLink.on {NoteTalk.shared.send(ids,in:lib)} else if started==nil {start("local")}
    }
    @discardableResult func shelve()->Bool {queue.settle(.shelve,in:library)}
    func decide(_ send:Bool,_ ids:[String]?=nil) {
        guard !send || codex else{return}
        if let library {queue.withdraw(in:library)}
        guard queue.settle(send ? .send:.keep,ids,in:library),send,codex,let library else{return}
        NoteTalk.shared.send(ids ?? queue.waiting,in:library)
    }
    var question:NoteQuestion? {queue.question(in:library)}
    func soon(_ count:Int,in lib:Library) {
        due+=count;library=lib
        if due>=25 || !Analyses.shared.running {flush()}
    }
    func flush() {
        guard CodexLink.on,CodexAsk.current != .manual else{due=0;return}
        guard due>0,started==nil else{return}
        due=0
        start("queued")
    }
    func start(_ reach:String?=nil) {
        guard started==nil else{return}
        let input=Pipe.sealed,reach=reach ?? (CodexLink.on ? "all":"local")
        lifeline=input;started=Date();issue=nil;canceled=false
        Task {
            do {
                try await read(["run",reach],input:input) {[weak self] in
                    self?.report=$0
                    self?.issue=$0.issue?.text
                    self?.canceled=$0.stage=="canceled"
                }
            } catch {issue="The review could not finish. Your edits are saved. Retry."}
            started=nil;lifeline=nil
            if report?.issue?.kind=="signin" {await CodexLink.shared.refresh()}
            if let report,let library {
                queue.settle(report,in:library)
                if CodexAsk.current != .manual {Analyses.shared.take(report,in:library)}
            }
            await refresh()
            if due>0,!Analyses.shared.running {flush()}
        }
    }
    func cancel() {try? lifeline?.fileHandleForWriting.close()}

    private func read(_ args:[String],input:Pipe?,_ show:@escaping @MainActor (EditReviewReport)->Void) async throws {
        guard let tool else{return}
        let profile=CueProfile.current?.file.path ?? ""
        let args=args.first=="run" ? args+[profile,SecondPass.shared.allowed ? "paid":""]:["status","",profile]
        try await ReviewTool.lines(tool,args.first=="run" ? args+["level="+CodexAsk.saved.rawValue]:args,input) {show(try JSONDecoder().decode(EditReviewReport.self,from:$0))}
    }
}

struct NoteQuestion:Decodable,Equatable {let count:Int;let text,send,keep:String}

@MainActor final class ReviewQueue:ObservableObject {
    struct Item:Codable,Equatable {
        let id,uuid,stamp:String
        var auto:Bool?
        var note,reply,hold,batch:String?
        var more,past:[String]?
        var later:[EditReviewReport.Step]?
        var told:String?
        var done:Double?
    }
    enum Act:String,Encodable {case look,shelve,send,keep}
    private struct Ask:Encodable {let act:Act;let items:[Item];let locked:[String];let ids:[String]?}
    private struct Told:Decodable {let holds:[String:String];let question:NoteQuestion?}
    private struct Saved:Codable {let version:Int;let tracks:[Item];var kept:[String:String]?}
    static let shared=ReviewQueue(CommandLine.arguments.contains("--preview") ? nil:studioURL("Data/review-queue.json"))
    @Published private(set) var items=[Item]()
    @Published private var marks=[String:String]()
    private var stamps=[String:String](),letters=[String:Item]()
    private let file:URL?
    init(_ file:URL?) {
        self.file=file
        guard let file,let data=try? Data(contentsOf:file) else{return}
        guard let saved=try? JSONDecoder().decode(Saved.self,from:data),saved.version==1 else {
            try? FileManager.default.moveItem(at:file,to:file.deletingPathExtension().appendingPathExtension("damaged"))
            return
        }
        marks=saved.kept ?? [:]
        show(saved.tracks)
    }
    func asked(_ id:String)->Bool {items.contains {$0.id==id && $0.auto != true}}
    func letter(_ id:String)->Item? {letters[id]}
    func noted(_ id:String)->Bool {letters[id].map {$0.reply==nil} ?? false}
    func open(_ id:String)->Bool {letters[id].map {$0.reply==nil && $0.hold==nil} ?? false}
    var noted:Bool {letters.values.contains {$0.reply==nil && $0.hold==nil}}
    var waiting:[String] {items.filter {$0.note != nil && $0.reply==nil && $0.hold==nil}.map(\.id)}
    private var unanswered:[Item] {letters.values.filter {$0.reply==nil}}
    private func tell(_ act:Act,_ ids:[String]?,_ lib:Library?)->Told? {
        let open=unanswered,ask=Ask(act:act,items:open,locked:open.map(\.id).filter {lib?.tracks[$0]?.protected==true},ids:ids)
        guard let input=try? JSONEncoder().encode(ask),
              let found=input.withUnsafeBytes({bytes in kernelAnswer {notesAsk(bytes.bindMemory(to:UInt8.self).baseAddress,bytes.count,$0)}}) else{return nil}
        return try? JSONDecoder().decode(Told.self,from:found)
    }
    func question(in lib:Library?)->NoteQuestion? {unanswered.contains {$0.hold != nil} ? tell(.look,nil,lib)?.question:nil}
    func settle(_ act:Act,_ ids:[String]?=nil,in lib:Library?)->Bool {
        guard !unanswered.isEmpty else{return true}
        guard let holds=tell(act,ids,lib)?.holds else{return false}
        var next=items
        for n in next.indices where next[n].note != nil && next[n].reply==nil {next[n].hold=holds[next[n].id]}
        return next==items || save(next,lib)
    }
    func send(_ songs:[Song],in lib:Library)->Bool {
        let new=Set(songs.map(\.id)),old=items.filter {!new.contains($0.id)}
        let batch=songs.count>1 ? UUID().uuidString:nil
        let hold=CodexLink.on && !CodexLink.missing ? nil:"open"
        return save(old+songs.map {song in
            var item=Item(id:song.id,uuid:song.uuid,stamp:song.stamp,auto:true,note:song.notes.last,hold:hold,batch:batch)
            guard let last=letters[song.id],last.uuid==song.uuid,let note=last.note else{return item}
            (item.later,item.done)=(last.later,last.done)
            if let reply=last.reply {item.past=[note,reply]} else {(item.past,item.more)=(last.past,((last.more ?? [])+[note]).suffix(4))}
            return item
        },lib)
    }
    func close(_ id:String,_ reply:String,done:Date?=nil,later:[EditReviewReport.Step]=[],told:String?=nil,in lib:Library)->Bool {
        var next=items
        guard let n=next.firstIndex(where:{$0.id==id && $0.note != nil}) else{return false}
        next[n].reply=reply
        (next[n].later,next[n].told)=(later.isEmpty ? nil:later,told)
        if let done {next[n].done=done.timeIntervalSinceReferenceDate}
        let spare=next.filter {$0.reply != nil}.count-200
        if spare>0 {
            let old=Set(next.filter {$0.reply != nil}.prefix(spare).map(\.id))
            next.removeAll {$0.reply != nil && old.contains($0.id)}
        }
        return save(next,lib)
    }
    func settle(_ id:String,done:Date?,later:[EditReviewReport.Step],told:String?,in lib:Library)->Bool {
        var next=items
        guard let n=next.firstIndex(where:{$0.id==id && $0.note != nil}) else{return false}
        (next[n].later,next[n].told)=(later.isEmpty ? nil:later,told)
        if let done {next[n].done=done.timeIntervalSinceReferenceDate}
        return save(next,lib)
    }
    func undone(_ dates:Set<Double>)->Bool {
        var next=items,found=false
        for n in next.indices where next[n].done.map(dates.contains)==true {
            found=true
            if next[n].later != nil {(next[n].later,next[n].told)=(nil,nil)}
        }
        if next != items {_=save(next,nil)}
        return found
    }
    func withdraw(in lib:Library) {
        let gone=Set(items.filter {item in item.note != nil && lib.tracks[item.id].map {$0.uuid==item.uuid && $0.notes.last==item.note} != true}.map(\.id))
        if !gone.isEmpty {_=save(items.filter {$0.note==nil || !gone.contains($0.id)},lib)}
    }
    func kept(_ track:EditReviewReport.Track)->Bool {marks[track.id]==track.mark}
    func keep(_ track:EditReviewReport.Track,in lib:Library) {
        let old=marks
        marks[track.id]=track.mark
        if !save(items.filter {$0.id != track.id || $0.note != nil},lib) {marks=old}
    }
    func contains(_ song:Song)->Bool {stamps[song.id]==song.uuid}
    func add(_ songs:[Song],in lib:Library,auto:Bool=false) {
        let new=songs.filter {!contains($0)},replaced=Set(new.map(\.id))
        guard !new.isEmpty,save(items.filter {!replaced.contains($0.id) || $0.reply != nil}+new.map {Item(id:$0.id,uuid:$0.uuid,stamp:$0.stamp,auto:auto ? true:nil)},lib),!auto else{return}
        lib.hint("\(trackCount(new.count)) \(new.count==1 ? "is":"are") marked in Changes.")
    }
    func remove(_ ids:[String],in lib:Library) {
        let gone=Set(ids)
        _=save(items.filter {!gone.contains($0.id) || $0.note != nil},lib)
    }
    func settle(_ report:EditReviewReport,in lib:Library) {
        let fine=Set(report.tracks.filter {$0.queued && $0.astra != nil && $0.verdict == .agrees}.map(\.id))
        let done=items.filter {$0.auto==true && $0.note==nil && fine.contains($0.id)}.map(\.id)
        if !done.isEmpty {remove(done,in:lib)}
    }
    private func show(_ next:[Item]) {
        stamps=Dictionary(next.filter {$0.reply==nil}.map {($0.id,$0.uuid)},uniquingKeysWith:{_,b in b})
        letters=Dictionary(next.filter {$0.note != nil}.map {($0.id,$0)},uniquingKeysWith:{_,b in b})
        items=next
    }
    private func save(_ next:[Item],_ lib:Library?)->Bool {
        do {
            if let file {try JSONEncoder().encode(Saved(version:1,tracks:next,kept:marks.isEmpty ? nil:marks)).write(to:file,options:.atomic)}
            show(next)
            return true
        } catch {
            lib?.message="Could not save the review list. "+error.localizedDescription
            return false
        }
    }
}

func trackCount(_ n:Int)->String {n==1 ? "1 track":"\(n.formatted()) tracks"}

struct ReviewBar:View {
    @ObservedObject var lib:Library
    @ObservedObject var reviews=EditReviews.shared
    @AppStorage(CodexLink.key) private var codex=CodexLink.used
    var need=0
    private var report:EditReviewReport? {reviews.report}
    private var line:String {
        let count=trackCount(report?.send ?? 0)
        if reviews.started != nil {
            return report?.stage=="astra" ? "Codex is checking \(count).":"Checking on this Mac"+(report?.share.map {", "+$0.formatted(.percent.precision(.fractionLength(0)).rounded(rule:.down))} ?? "")+"."
        }
        if let issue=reviews.issue {return issue}
        if reviews.canceled {return "The check was canceled."}
        if need>0 {return "\(trackCount(need)) \(need==1 ? "needs":"need") you."}
        if lib.history.isEmpty,report?.tracks.isEmpty != false {return "No changes yet."}
        return "Nothing to check."
    }
    var body:some View {
        HStack(spacing:12) {
            Text(line).foregroundStyle(need>0 && reviews.started==nil ? Theme.ink:Theme.secondary).monospacedDigit().fixedSize(horizontal:false,vertical:true)
            Spacer(minLength:0)
            if let started=reviews.started {
                Button {reviews.cancel()} label: {
                    TimelineView(.periodic(from:started,by:1)) {time in
                        let seconds=max(0,Int(time.date.timeIntervalSince(started)))
                        Text("Cancel  "+String(format:"%d:%02d",seconds/60,seconds%60)).monospacedDigit()
                    }.outline()
                }.fixedSize().accessibilityLabel("Cancel the check")
            }
        }.padding(.horizontal,22).frame(minHeight:54)
    }
}

extension EditReviewReport.Track {
    var verdict:EditReviewReport.Verdict? {
        return nil
    }
    var needsEyes:Bool {verdict == .disagrees}
    var sentence:String {
        guard !stale,let local else{return "Waits for a check"}
        guard let astra,astra.verdict == verdict else {
            return local.reason
        }
        return "Codex \(astra.verdict.verb). \(astra.reason)"
    }
    var notes:[EditReviewReport.Note] {
        (local?.fields ?? []).map {note in
            guard let other=astra?.fields.first(where:{$0.field==note.field}),other.verdict.rank>=note.verdict.rank else{return note}
            return other
        }
    }
}

struct VerdictMark:View {
    let track:EditReviewReport.Track?
    let asking:Bool
    var quiet=false
    private var waiting:Bool {asking && track?.waiting==true}
    var body:some View {
        if let track,waiting || track.verdict != nil && track.verdict != .missing && !(quiet && track.verdict == .unsure) {
            Image(systemName:waiting ? "circle.dotted":track.verdict == .agrees ? "checkmark":track.verdict!.symbol)
                .font(.system(size:track.verdict == .agrees && !waiting ? 12:15,weight:.medium)).frame(width:18)
                .foregroundStyle(waiting ? Theme.tertiary:track.verdict!.ink)
                .accessibilityLabel(waiting ? "Codex is checking":track.sentence)
        }
    }
}

struct DoubtRow:View {
    @ObservedObject var lib:Library
    @ObservedObject var reviews:EditReviews
    @ObservedObject var queue:ReviewQueue
    let track:EditReviewReport.Track
    private var key:String {"look:"+track.id}
    var body:some View {
        if let song=lib.tracks[track.id] {
            let open=reviews.open==key
            VStack(alignment:.leading,spacing:0) {
                ChangesRow(song:song,line:track.sentence,open:track.local==nil ? nil:open,toggle:{reviews.open=open ? nil:key}) {
                    VerdictMark(track:track,asking:reviews.asking)
                    Button {
                        if open {reviews.open=nil}
                        queue.keep(track,in:lib)
                    } label: {Text(queue.asked(track.id) ? "Done":"Keep").outline()}.fixedSize()
                        .accessibilityHint("Removes the track from this list")
                }
                if open {ReviewDetails(lib:lib,id:track.id,track:track,tempo:nil,said:true)}
            }
        }
    }
}

struct ReviewDetails:View {
    let lib:Library
    let id:String
    let track:EditReviewReport.Track?
    let tempo:TempoReviews.Entry?
    var said=false
    private var notes:[EditReviewReport.Note] {
        guard let track else{return []}
        return said ? track.notes.filter {!track.sentence.hasSuffix($0.reason)}:track.notes
    }
    private static let labels=["bpm":"BPM","grid":"Grid","cues":"Cues","key":"Key","genre":"Genre"]
    var body:some View {
        VStack(alignment:.leading,spacing:8) {
            ForEach(notes,id:\.field) {line(Self.labels[$0.field] ?? $0.field,$0.reason)}
            if let tempo {line("Tempo",tempo.detail)}
            if let pattern=track?.astra?.pattern,!pattern.isEmpty {line("Pattern",pattern)}
            if track?.protected==true {line("","Protected tracks are not sent to Codex.")}
            HStack(spacing:8) {
                ForEach(lib.visible,id:\.number) {deck in
                    Button {if lib.load(id,to:deck.number) {lib.panel=nil}} label: {Text("Load on deck \(deck.number)").outline()}
                }
            }.padding(.top,4)
        }.font(.system(size:13)).padding(.horizontal,22).padding(.top,2).padding(.bottom,14)
    }
    private func line(_ name:String,_ text:String)->some View {
        HStack(alignment:.firstTextBaseline,spacing:8) {
            Text(name).foregroundStyle(Theme.tertiary).frame(width:48,alignment:.leading)
            Text(text).foregroundStyle(Theme.secondary).monospacedDigit().fixedSize(horizontal:false,vertical:true)
        }.accessibilityElement(children:.combine)
    }
}

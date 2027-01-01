import Foundation

struct DeviceMenus: Equatable {
    var cats=["PLAYLIST","ARTIST","TRACK","KEY","BPM","GENRE","RATING","HISTORY","SEARCH"]
    var sorts=["BPM","KEY","ARTIST","RATING","GENRE","COMMENTS","TIME","COLOR","DATE ADDED"]
    var column="KEY"
    static let categories=Self().cats+["ALBUM","LABEL","YEAR","COLOR","DATE ADDED","FOLDER","MATCHING","REMIXER","ORIGINAL ARTIST","TIME","BITRATE","FILE NAME","HOT CUE BANK"]
    static let orders=Self().sorts+["DEFAULT","ALPHABET","ALBUM","LABEL","REMIXER","ORIGINAL ARTIST","BITRATE","DJ PLAY COUNT"]
    static let columns=["","KEY","BPM","ARTIST","RATING","COMMENTS","GENRE","ALBUM","TIME","COLOR","LABEL","REMIXER","ORIGINAL ARTIST","BITRATE","DJ PLAY COUNT","DATE ADDED"]
    static let key="studio.deviceMenus"
    static func title(_ name:String)->String {
        ["":"Not specified","BPM":"BPM","DATE ADDED":"Date added","ORIGINAL ARTIST":"Original artist","FILE NAME":"File name","HOT CUE BANK":"Hot cue bank","DJ PLAY COUNT":"DJ play count"][name] ?? name.capitalized
    }
}

struct OwnMenus: Codable, Equatable {
    var cats,sorts:[String]?
    var column:String?
    var valid:Self {
        func list(_ own:[String]?,_ all:[String])->[String]? {
            own.flatMap{!$0.isEmpty && Set($0).count==$0.count && Set($0).isSubset(of:all) ? $0:nil}
        }
        return Self(cats:list(cats,DeviceMenus.categories),sorts:list(sorts,DeviceMenus.orders),column:column.flatMap{DeviceMenus.columns.contains($0) ? $0:nil})
    }
    static func stored()->Self {
        UserDefaults.standard.data(forKey:DeviceMenus.key).flatMap{try? JSONDecoder().decode(Self.self,from:$0)}?.valid ?? Self()
    }
    func save(){ UserDefaults.standard.keep(self,Self(),DeviceMenus.key) }
}

struct PlayerSetup: Codable, Equatable {
    struct Display: Codable, Equatable {
        var waveform="threeBand",playhead="center",key="alphanumeric",overview="half"
    }
    struct Saved: Codable, Equatable {
        let name:String
        let date:Date
        let files:[String:String]
    }
    var screen,sends:Bool?
    var own=[String:String]()
    var background=0
    var names:[String]?
    var saved:Saved?
    var convert=false
    static let key="studio.usb.player"
    static func stored()->Self {
        UserDefaults.standard.data(forKey:key).flatMap{try? JSONDecoder().decode(Self.self,from:$0)} ?? Self()
    }
    func save(){ UserDefaults.standard.keep(self,Self(),Self.key) }
}

extension PlayerSetup {
    private enum Earlier: String, CodingKey { case custom,display }
    init(from decoder:Decoder) throws {
        let all=try decoder.container(keyedBy:CodingKeys.self),old=try decoder.container(keyedBy:Earlier.self)
        screen=try all.decodeIfPresent(Bool.self,forKey:.screen)
        sends=try all.decodeIfPresent(Bool.self,forKey:.sends)
        own=try all.decodeIfPresent([String:String].self,forKey:.own) ?? [:]
        background=try all.decodeIfPresent(Int.self,forKey:.background).flatMap{(0...8).contains($0) ? $0:nil} ?? 0
        names=try all.decodeIfPresent([String].self,forKey:.names).flatMap{$0.count==8 ? $0:nil}
        saved=try all.decodeIfPresent(Saved.self,forKey:.saved)
        convert=try all.decodeIfPresent(Bool.self,forKey:.convert) ?? false
        if try old.decodeIfPresent(Bool.self,forKey:.custom)==true,let was=try old.decodeIfPresent(Display.self,forKey:.display) {
            screen=true
            own=["waveform":was.waveform,"playhead":was.playhead,"key":was.key,"overview":was.overview]
        }
    }
}

private extension UserDefaults {
    func keep<Value:Codable & Equatable>(_ value:Value,_ none:Value,_ key:String) {
        if value==none {removeObject(forKey:key)} else if let data=try? JSONEncoder().encode(value) {set(data,forKey:key)}
    }
}

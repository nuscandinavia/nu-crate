extension Deck {
    var tempoHeard: Bool { moving && synced || isMaster && mates.contains { $0.moving && $0.synced } }
    var keyHeard: Bool { moving && keySynced || mates.contains { $0.moving && $0.keySynced && $0.partner === self } }
}

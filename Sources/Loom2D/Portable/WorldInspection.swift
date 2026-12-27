enum ContactFlags {
    static let touching: UInt8 = 1
    static let sensor: UInt8 = 2
}

struct P2Inspected<Row> {
    let rows: [Row]
    var count: Int { rows.count }
    subscript(i: Int) -> Row { rows[i] }
    subscript(i: Int32) -> Row { rows[Int(i)] }
}

struct P2Islands {
    unowned let world: P2World

    subscript(body: Int32) -> Int32 {
        get {
            world.commands.add(.island)
            world.commands.add(body)
            world.ask(1)
            return world.answer.id(P2World.start)
        }
        nonmutating set {
            world.commands.add(.setIsland)
            world.commands.add(body)
            world.commands.add(newValue)
        }
    }
}

extension P2World {
    private func numbers(_ what: P2Listing) -> [UInt32] { (try? listed(what)?.numbers()) ?? [] }

    private func rows<Row>(_ what: P2Listing, _ width: Int, _ row: ([UInt32], Int) -> Row) -> P2Inspected<Row> {
        let words = numbers(what)
        return P2Inspected(rows: stride(from: 0, to: words.count, by: width).map { row(words, $0) })
    }

    var contacts: P2Inspected<(flags: UInt8, bodyA: Int32, bodyB: Int32)> {
        rows(.contacts, 3) { (UInt8(truncatingIfNeeded: $0[$1]), $0.id($1 + 1), $0.id($1 + 2)) }
    }

    var joints: P2Inspected<(alive: Bool, type: P2JointType?, bodyA: Int32, bodyB: Int32)> {
        rows(.joints, 3) { words, at in
            let type = UInt8(exactly: words.id(at)).flatMap(P2JointType.init)
            return (type != nil, type, words.id(at + 1), words.id(at + 2))
        }
    }

    var sims: P2Inspected<(type: P2BodyType, sleepTime: Float)> {
        rows(.sleepTimes, 1) { (self.bodyType(Int32($1)), $0.number($1)) }
    }

    var awake: P2Inspected<Int32> { rows(.awake, 1) { $0.id($1) } }
    var fast: P2Inspected<Int32> { rows(.fast, 1) { $0.id($1) } }
    var solvedContacts: P2Inspected<Int32> { rows(.solvedContacts, 1) { $0.id($1) } }
    var islandParent: P2Islands { P2Islands(world: self) }

    func updatePairs() {
        commands.add(.updatePairs)
        changedAll()
    }

    func sleepIslands(_ dt: Float) {
        commands.add(.sleepIslands)
        changedAll()
    }
}

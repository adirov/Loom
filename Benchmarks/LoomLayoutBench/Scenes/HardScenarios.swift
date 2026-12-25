import Foundation
import LoomCore

private let column = CGSize(width: 520, height: 1360)
private let middle = CGPoint(x: 230, y: 600)

extension Scenario {
    static let hard: [Scenario] = [
        Scenario("nested-cards", "Order cards nested six stacks deep with wraps, grids and photos open and close during a fling", size: CGSize(width: 760, height: 1360), seed: 71,
                 state: { ["orders": .list($0.results(800))] },
                 step: { stage, frame in
                     stage.fling(frame, every: 60, speed: 110, pattern: [-1, -1, 1], at: CGPoint(x: 380, y: 680))
                     if frame % 20 == 8 { stage.set("opened", .int(frame / 20 % 3), animation: 0.3) }
                 }),
        Scenario("chatlist-animated-rows", "Every row plays a sticker status and a story ring while counters, typing and new chats change under a fling", size: column, seed: 72,
                 state: { ["chats": .list($0.chats(600))] },
                 step: { stage, frame in
                     stage.fling(frame, every: 48, speed: 90, pattern: [-1, 1], at: middle)
                     if frame % 4 == 0 {
                         stage.apply("chats", (0..<4).map { _ in
                             let index = stage.data.random.int(0..<30)
                             return .patch(key: .int(index), fields: ["unread": .int(frame + 1), "typing": .string(stage.data.random.chance(0.5) ? "Aiko" : "")], at: index)
                         }, animation: 0.2)
                     }
                 }),
        Scenario("push-while-streaming", "A chat slides over the chat list and back while its answer streams and messages land", size: column, seed: 73,
                 state: { ["chats": .list($0.chats(500)), "messages": .list($0.messages(1500)), "answer": .list([])] },
                 step: { stage, frame in
                     let cycle = frame % 80
                     if cycle == 4 { stage.set("open", .bool(true), animation: 0.35) }
                     if cycle == 56 { stage.set("open", .bool(false), animation: 0.35) }
                     if frame % 2 == 0 {
                         var random = SeededData(seed: 730 + UInt64(frame / 80))
                         guard case let .list(spans) = random.spans(60) else { return }
                         stage.set("answer", .list(Array(spans.prefix(cycle / 2 + 4))))
                     }
                     if frame % 16 == 9 {
                         let count = stage.count("messages")
                         let message = stage.data.message(count + 1)
                         stage.apply("messages", [.insert(at: count, record: message)], animation: 0.25)
                     }
                 }),
        Scenario("player-morph-glass", "The glass mini player morphs into the full player and back over a chat list in motion", size: column, seed: 74,
                 state: { data in ["chats": .list(data.chats(500)), "peaks": .list((0..<90).map { _ in .double((data.random.unit() * 100).rounded() / 100) })] },
                 step: { stage, frame in
                     if frame % 80 == 6 { stage.set("open", .bool(true), animation: 0.4) }
                     if frame % 80 == 46 { stage.set("open", .bool(false), animation: 0.4) }
                     if frame % 3 == 0 { stage.set("progress", .double(Double(frame) / 240)) }
                     if frame % 80 > 50 { stage.fling(frame % 80 - 51, every: 80, speed: 80, pattern: [-1], at: middle) }
                 }),
        Scenario("gift-grid-live", "1,000 gradient gift cards with playing stickers and rolling prices scroll while cards are pressed", size: CGSize(width: 860, height: 1360), seed: 75,
                 state: { ["items": .list($0.emojiItems(1000, section: 0, animated: 1))] },
                 step: { stage, frame in
                     stage.fling(frame, every: 52, speed: 130, pattern: [-1, -1, 1], at: CGPoint(x: 430, y: 700))
                     if frame % 5 == 0 { stage.apply("items", (0..<10).map { .patch(key: .int(frame / 4 + $0), fields: ["bounce": .int(frame + $0)], at: frame / 4 + $0) }, animation: 0.2) }
                     if frame % 14 == 0 { stage.set("pressed", .int(frame / 14 * 3 + 1)) }
                 }),
        Scenario("chat-emoji-wall", "Long messages with dozens of playing custom emoji in each paragraph flung while reactions land", size: CGSize(width: 760, height: 1360), seed: 76,
                 state: { data in ["messages": .list((1...600).map { data.emojiMessage($0) })] },
                 step: { stage, frame in
                     stage.fling(frame, every: 50, speed: 130, pattern: [1, 1, -1], at: CGPoint(x: 380, y: 680))
                     if frame % 6 == 0 {
                         let index = stage.data.random.int(560..<600)
                         stage.apply("messages", [.patch(key: .int(index + 1), fields: ["reactions": .list((0..<stage.data.random.int(1..<6)).map { stage.data.reaction($0) })], at: index)], animation: 0.25)
                     }
                 }),
        Scenario("chat-open-cold", "A chat of 500 mixed messages takes the place of the chat list and gives it back, the first time with nothing measured or drawn before", seed: 77,
                 state: { ["chats": .list($0.chats(500)), "messages": .list($0.messages(500))] },
                 step: { stage, frame in
                     if frame % 60 == 10 { stage.set("open", .bool(true)) }
                     if frame % 60 == 40 { stage.set("open", .bool(false)) }
                 }),
    ]
}

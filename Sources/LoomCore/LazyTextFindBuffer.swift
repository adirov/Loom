import CLoomBridge
import Foundation

public enum LoomLazyTextFindStatus: Equatable, Sendable { case searching, complete, incomplete, invalidated, cancelled }
public struct LoomLazyTextFindRecord: Equatable {
    public let key: Value, row: Int, path: [Int], location: Int, length: Int, text: String
}
public struct LoomLazyTextFindBuffer: Equatable {
    public static let initialGlyphBudget = 1_048_576, maximumResults = 16_384, maximumBatchRows = 64
    public let totalRows: Int
    public private(set) var status: LoomLazyTextFindStatus, processedRows = 0
    public var remainingGlyphs: Int
    public private(set) var omitted = false, records: [LoomLazyTextFindRecord] = []
    public init(totalRows: Int, emptyQuery: Bool, glyphBudget: Int = LoomLazyTextFindBuffer.initialGlyphBudget) {
        (self.totalRows, remainingGlyphs, status) = (totalRows, glyphBudget, emptyQuery ? .complete : .searching)
    }
    private func scan(_ rows: Int = 1) -> LoomFindScan { loom_find_scan(totalRows, processedRows, rows, remainingGlyphs, records.count, omitted) }
    public func batchEnd(maximumRows: Int) -> Int { scan(maximumRows).end }
    public var canScanNextRow: Bool { scan().canScan }
    public mutating func advanceRow() -> Int { defer { processedRows += 1 }; return processedRows }
    public mutating func markOmitted() { omitted = true }
    public mutating func markOmittedAndIncomplete() { (omitted, status) = (true, .incomplete) }
    public mutating func finishBatchIfComplete() {
        let r = scan(); if r.done { status = r.incomplete ? .incomplete : .complete }
    }
    public mutating func append(key: Value, row: Int, path: [Int], location: Int, length: Int, text: String) -> Int? {
        guard scan().canAppend else { omitted = true; return nil }
        records.append(LoomLazyTextFindRecord(key: key, row: row, path: path, location: location, length: length, text: text))
        return records.count - 1
    }
    public func record(at index: Int) -> LoomLazyTextFindRecord? { loom_find_record(index, records.count) ? records[index] : nil }
    public func matchIndex(key: Value, path: [Int], location: Int, length: Int, text: String) -> Int? {
        records.firstIndex { $0.key == key && $0.path == path && $0.location == location && $0.length == length && $0.text == text }
    }
    public mutating func cancel() { status = .cancelled; records.removeAll() }
    public mutating func invalidate() { status = .invalidated; records.removeAll() }
}

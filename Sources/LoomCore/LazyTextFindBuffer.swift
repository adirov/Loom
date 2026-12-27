import CLoomBridge
import Foundation

public enum LoomLazyTextFindStatus: Equatable, Sendable {
    case searching, complete, incomplete, invalidated, cancelled
}

public struct LoomLazyTextFindRecord: Equatable {
    public let key: Value, row: Int, path: [Int], location: Int, length: Int, text: String
}

public struct LoomLazyTextFindBuffer: Equatable {
    public static let initialGlyphBudget = 1_048_576, maximumResults = 16_384, maximumBatchRows = 64

    public let totalRows: Int
    public private(set) var status: LoomLazyTextFindStatus
    public private(set) var processedRows = 0
    public var remainingGlyphs: Int
    public private(set) var omitted = false
    public private(set) var records: [LoomLazyTextFindRecord] = []

    public init(totalRows: Int, emptyQuery: Bool, glyphBudget: Int = LoomLazyTextFindBuffer.initialGlyphBudget) {
        (self.totalRows, remainingGlyphs, status) = (totalRows, glyphBudget, emptyQuery ? .complete : .searching)
    }

    private func scan(_ rows: Int = 1) -> LoomFindScan {
        loom_find_scan(totalRows, processedRows, rows, remainingGlyphs, records.count, omitted)
    }

    public func batchEnd(maximumRows: Int) -> Int {
        loomRustControls ? scan(maximumRows).end : min(totalRows, processedRows + min(max(1, maximumRows), Self.maximumBatchRows))
    }

    public var canScanNextRow: Bool {
        loomRustControls ? scan().canScan : remainingGlyphs > 0 && records.count < Self.maximumResults
    }

    public mutating func advanceRow() -> Int {
        let index = processedRows
        processedRows += 1
        return index
    }

    public mutating func markOmitted() { omitted = true }

    public mutating func markOmittedAndIncomplete() {
        (omitted, status) = (true, .incomplete)
    }

    public mutating func finishBatchIfComplete() {
        if loomRustControls {
            let result = scan()
            if result.done { status = result.incomplete ? .incomplete : .complete }
        } else if processedRows == totalRows {
            status = omitted ? .incomplete : .complete
        }
    }

    public mutating func append(key: Value, row: Int, path: [Int], location: Int, length: Int, text: String) -> Int? {
        guard loomRustControls ? scan().canAppend : records.count < Self.maximumResults else {
            omitted = true
            return nil
        }
        records.append(LoomLazyTextFindRecord(key: key, row: row, path: path, location: location, length: length, text: text))
        return records.count - 1
    }

    public func record(at index: Int) -> LoomLazyTextFindRecord? {
        records.indices.contains(index) ? records[index] : nil
    }

    public func matchIndex(key: Value, path: [Int], location: Int, length: Int, text: String) -> Int? {
        records.firstIndex {
            $0.key == key && $0.path == path && $0.location == location && $0.length == length && $0.text == text
        }
    }

    public mutating func cancel() {
        status = .cancelled
        records.removeAll()
    }

    public mutating func invalidate() {
        status = .invalidated
        records.removeAll()
    }
}

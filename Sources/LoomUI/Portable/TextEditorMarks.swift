import Foundation

struct TextEditorMarks<Value: Equatable> {
    private(set) var runs: [(range: NSRange, value: Value)] = []

    mutating func set(_ value: Value, in range: NSRange) {
        guard range.length > 0 else { return }
        clear(range)
        insert((range, value), at: runs.firstIndex { $0.range.location > range.location } ?? runs.count)
    }

    mutating func clear(_ range: NSRange) {
        guard range.length > 0 else { return }
        runs = runs.flatMap { run -> [(range: NSRange, value: Value)] in
            guard NSIntersectionRange(run.range, range).length > 0 else { return [run] }
            let head = NSRange(location: run.range.location, length: max(0, range.location - run.range.location))
            let tail = NSRange(location: NSMaxRange(range), length: max(0, NSMaxRange(run.range) - NSMaxRange(range)))
            return [head, tail].filter { $0.length > 0 }.map { ($0, run.value) }
        }
    }

    mutating func edit(_ range: NSRange, length: Int) {
        guard !runs.isEmpty else { return }
        clear(range)
        let end = NSMaxRange(range), delta = length - range.length
        let old = runs
        runs = []
        for run in old {
            let start = run.range.location
            if NSMaxRange(run.range) <= range.location {
                insert(run, at: runs.count)
            } else if start >= end {
                insert((NSRange(location: start + delta, length: run.range.length), run.value), at: runs.count)
            } else {
                insert((NSRange(location: start, length: range.location - start), run.value), at: runs.count)
                insert((NSRange(location: end + delta, length: NSMaxRange(run.range) - end), run.value), at: runs.count)
            }
        }
    }

    func run(at index: Int) -> (range: NSRange, value: Value)? { runs.first { NSLocationInRange(index, $0.range) } }

    private mutating func insert(_ run: (range: NSRange, value: Value), at index: Int) {
        var run = run, index = index
        if index < runs.count, runs[index].value == run.value, NSMaxRange(run.range) == runs[index].range.location {
            run.range.length += runs.remove(at: index).range.length
        }
        if index > 0, runs[index - 1].value == run.value, NSMaxRange(runs[index - 1].range) == run.range.location {
            index -= 1
            run.range = NSUnionRange(runs.remove(at: index).range, run.range)
        }
        runs.insert(run, at: index)
    }
}

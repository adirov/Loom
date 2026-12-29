import Foundation

let zone = TimeZone(secondsFromGMT: 0)!
let styles: [(String, DateFormatter.Style, DateFormatter.Style)] = [
    ("short", .short, .none), ("medium", .medium, .none), ("long", .long, .none), ("full", .full, .none), ("time", .none, .short),
    ("shortDateTime", .short, .short), ("dateTime", .medium, .short), ("longDateTime", .long, .short), ("mediumDateTime", .medium, .medium),
]
let days = ["y", "yyyy", "M", "LLLL", "d", "dd", "E", "EEEE", "yM", "yMMM", "yyyyMMMM", "Md", "MMMd", "MMMMdd", "yMd", "yyMMMd", "yMMMMd"]
let weekdays = ["Ed", "EMd", "EMMMd", "EEEEMMMMd", "EyMd", "EEEEyMMMd", "EyMMMMd"]
let times = ["j", "jm", "jms", "h", "hm", "hms", "ms", "m", "MMMMdjm", "MMMdjm", "yMdjms", "EEEEMMMMdhm"]
for name in CommandLine.arguments.count > 1 ? Array(CommandLine.arguments.dropFirst()) : ["de_DE", "es_ES", "hu_HU", "it_IT", "ja_JP", "nl_NL", "pt_BR", "ru_RU", "uk_UA"] {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: name)
    formatter.timeZone = zone
    for (style, date, time) in styles {
        (formatter.dateStyle, formatter.timeStyle) = (date, time)
        print(name, "", style, formatter.dateFormat!, separator: "\t")
    }
    for template in days + weekdays + times {
        print(name, "", template, DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: formatter.locale)!, separator: "\t")
    }
    for month in 0..<12 {
        let seconds = Double(1_704_844_800 + month * 2_635_200 + month * 7_300)
        for template in ["EEEEyMMMMd", "EMMMdhm", "yMMMM", "LLLL"] {
            formatter.dateFormat = DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: formatter.locale)
            print(name, Int(seconds), template, formatter.string(from: Date(timeIntervalSince1970: seconds)), separator: "\t")
        }
    }
}

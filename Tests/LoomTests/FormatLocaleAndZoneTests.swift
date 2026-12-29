import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class FormatLocaleAndZoneTests: XCTestCase {
    private func eval(_ expression: String, locale: String = "en_US", zone: String = "UTC") throws -> Value {
        let doc = try LoomCompiler.compile("state out = nil\non run { out = \(expression) }\nText(\"\")")
        let runtime = LoomTestPage(document: doc, environment: FixedEnvironment(locale: locale, zone: zone))
        _ = runtime.handle("run")
        return runtime.value(of: "out") ?? .null
    }

    func testLocalesThatNameTheirDigitsFormatInsteadOfEndingTheProcess() throws {
        XCTAssertEqual(try eval(#"formatPercent(0.5, 0, "hi-IN-u-nu-deva")"#), try eval(#"formatPercent(0.5, 0, "hi_IN@numbers=deva")"#))
        XCTAssertEqual(try eval(#"formatPercent(0.5, 0, "en-US-u-nu-latn")"#), .string("50%"))
        XCTAssertEqual(try eval(#"formatPercent(0.5, 0, "de-DE-u-co-phonebk-nu-latn")"#), try eval(#"formatPercent(0.5, 0, "de_DE")"#))
        XCTAssertEqual(try eval(#"formatPercent(0.5, 0, "en-US-u-nu-thai")"#), .string("\u{E55}\u{E50}%"))
        XCTAssertEqual(try eval(#"formatDate(1700000000, "medium", "en-US-u-nu-latn", "UTC")"#), try eval(#"formatDate(1700000000, "medium", "en_US", "UTC")"#))
        XCTAssertEqual(try eval(#"shortTime(13, 5, "th-TH-u-nu-thai")"#), try eval(#"shortTime(13, 5, "th_TH@numbers=thai")"#))
        XCTAssertEqual(try eval(#"formatDatePattern(0, "y", "ar-SA-u-nu-arab", "UTC")"#), try eval(#"formatDatePattern(0, "y", "ar_SA@numbers=arab", "UTC")"#))
        XCTAssertEqual(try eval(#"formatPercent(0.5, 0, "hi@numbers=native")"#), try eval(#"formatPercent(0.5, 0, "hi_IN@numbers=deva")"#))
        #if !canImport(Darwin)
        for unknown in ["en@numbers=xxxx", "ar@numbers=latin", "en-u-nu-xxxx"] {
            XCTAssertEqual(try eval("formatPercent(0.5, 0, \"\(unknown)\")"), .null, unknown)
            XCTAssertEqual(try eval("formatDatePattern(0, \"y\", \"\(unknown)\", \"UTC\")"), .null, unknown)
        }
        #endif
    }

    func testLocalesOfAWrongShapeFormatInsteadOfEndingTheProcess() throws {
        var names = ["abcdefghijkl", "999999999999", "x-abcdefghijklmnop", "=u-a=", "i2n=0=X.2Z", "u9.anar2aUi--_", "ni01Z.2-a90X9a_X0-r", "und_u_nu@x=a"]
        #if !canImport(Darwin)
        names += ["ru_u_nu_h23.UTF-8", "zh_a_ru_latn_u_nu@calendar=buddhist"]
        #endif
        for name in names {
            for call in [#"formatDate(0, "B", "\#(name)", "UTC")"#, #"formatDatePattern(0, "hB", "\#(name)", "UTC")"#, #"formatDate(0, "medium", "\#(name)", "UTC")"#, #"formatPercent(0.5, 0, "\#(name)")"#] {
                XCTAssertFalse(try eval(call).asString?.isEmpty ?? true, call)
            }
        }
        for name in ["en_US", "zh-Hans_CN", "sr_Latn_RS", "es-419", "en_US_POSIX", "de_DE@calendar=buddhist", "en-US-u-hc-h23", "ru_RU.UTF-8"] {
            XCTAssertEqual(LoomLocaleFormatters.locale(.string(name), fallback: Locale(identifier: "ja_JP"))?.identifier, Locale(identifier: name).identifier)
        }
    }
}

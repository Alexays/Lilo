import Foundation
import SQLite3
import XCTest

/// A SQLite file as another browser or an older Lilo left it, written through the system's libsqlite3; closed on deinit.
/// Rows a connection still holds open stay in the WAL file.
final class SQLiteFixture {
    private var db: OpaquePointer?

    init(_ url: URL, wal: Bool = false) throws {
        guard unsafe sqlite3_open(url.path, &db) == SQLITE_OK else { throw failure("open") }
        if wal { try execute("PRAGMA journal_mode = WAL") }
    }

    deinit {
        unsafe sqlite3_close(db)
    }

    /// `date` as GRDB stored one, `YYYY-MM-DD HH:MM:SS.SSS` in UTC.
    static func date(_ date: Date) -> String {
        date.formatted(Date.VerbatimFormatStyle(
            format: "\(year: .defaultDigits)-\(month: .twoDigits)-\(day: .twoDigits) \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits):\(second: .twoDigits).\(secondFraction: .fractional(3))",
            timeZone: .gmt, calendar: Calendar(identifier: .gregorian)
        ))
    }

    private func failure(_ what: String) -> NSError {
        NSError(domain: "SQLiteFixture", code: 1, userInfo: [NSLocalizedDescriptionKey: "\(what): \(unsafe String(cString: sqlite3_errmsg(db)))"])
    }

    /// Runs `sql`, one statement or more.
    func execute(_ sql: String) throws {
        guard unsafe sqlite3_exec(db, sql, nil, nil, nil) == SQLITE_OK else { throw failure(sql) }
    }

    /// Runs the statement `sql` once per row of `rows`, its values bound in order: Int, Int64, Double, String, Data or nil.
    func insert(_ sql: String, _ rows: [[Any?]]) throws {
        var statement: OpaquePointer?
        guard unsafe sqlite3_prepare_v2(db, sql, -1, &statement, nil) == SQLITE_OK else { throw failure(sql) }
        defer { unsafe sqlite3_finalize(statement) }
        let transient = unsafe unsafeBitCast(-1, to: sqlite3_destructor_type.self)
        try execute("BEGIN")
        for row in rows {
            for (index, value) in row.enumerated() {
                let column = Int32(index + 1)
                switch value {
                case let value as Int: unsafe sqlite3_bind_int64(statement, column, Int64(value))
                case let value as Int64: unsafe sqlite3_bind_int64(statement, column, value)
                case let value as Double: unsafe sqlite3_bind_double(statement, column, value)
                case let value as String: unsafe sqlite3_bind_text(statement, column, value, -1, transient)
                case let value as Data:
                    unsafe value.withUnsafeBytes { bytes in
                        _ = unsafe sqlite3_bind_blob(statement, column, bytes.baseAddress, Int32(bytes.count), transient)
                    }
                default: unsafe sqlite3_bind_null(statement, column)
                }
            }
            guard unsafe sqlite3_step(statement) == SQLITE_DONE else { throw failure(sql) }
            unsafe sqlite3_reset(statement)
        }
        try execute("COMMIT")
    }
}

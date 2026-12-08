//! Reads SQLite files through the system's libsqlite3: another browser's databases, and Lilo's own from before
//! lilo-store. A statement's rows are visited in place; nothing is bound, so every query is a literal.
#![expect(unsafe_code, reason = "the C interface of libsqlite3")]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::marker::PhantomData;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};

#[repr(C)]
struct Sqlite3 {
    _private: [u8; 0],
}

#[repr(C)]
struct Stmt {
    _private: [u8; 0],
}

const OK: c_int = 0;
const BUSY: c_int = 5;
const LOCKED: c_int = 6;
const CORRUPT: c_int = 11;
const NOTADB: c_int = 26;
const ROW: c_int = 100;
const DONE: c_int = 101;
const NULL: c_int = 5;
const OPEN_READWRITE: c_int = 0x2;
const OPEN_CREATE: c_int = 0x4;

#[link(name = "sqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut Sqlite3,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close_v2(db: *mut Sqlite3) -> c_int;
    fn sqlite3_errmsg(db: *mut Sqlite3) -> *const c_char;
    fn sqlite3_exec(
        db: *mut Sqlite3,
        sql: *const c_char,
        callback: *const c_void,
        argument: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut Sqlite3,
        sql: *const c_char,
        length: c_int,
        stmt: *mut *mut Stmt,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut Stmt) -> c_int;
    fn sqlite3_finalize(stmt: *mut Stmt) -> c_int;
    fn sqlite3_column_type(stmt: *mut Stmt, column: c_int) -> c_int;
    fn sqlite3_column_int64(stmt: *mut Stmt, column: c_int) -> i64;
    fn sqlite3_column_double(stmt: *mut Stmt, column: c_int) -> f64;
    fn sqlite3_column_text(stmt: *mut Stmt, column: c_int) -> *const u8;
    fn sqlite3_column_blob(stmt: *mut Stmt, column: c_int) -> *const c_void;
    fn sqlite3_column_bytes(stmt: *mut Stmt, column: c_int) -> c_int;
}

/// An open database file, closed on drop.
#[derive(Debug)]
pub struct Db(NonNull<Sqlite3>);

// SAFETY: the system libsqlite3 is built serialized, and a `Db` is used by one thread at a time.
unsafe impl Send for Db {}

impl Drop for Db {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and `rows` finalized every statement of it.
        unsafe { sqlite3_close_v2(self.0.as_ptr()) };
    }
}

impl Db {
    /// Opens the database at `path` for reading and writing, which a WAL file needs; `create` makes a missing one.
    pub fn open(path: &Path, create: bool) -> io::Result<Self> {
        let name = CString::new(path.as_os_str().as_bytes())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let flags = OPEN_READWRITE | if create { OPEN_CREATE } else { 0 };
        let mut db = ptr::null_mut();
        // SAFETY: `name` is a C string and `db` is writable.
        let code = unsafe { sqlite3_open_v2(name.as_ptr(), &raw mut db, flags, ptr::null()) };
        let db = Self(NonNull::new(db).ok_or_else(|| io::Error::other("out of memory"))?);
        if code == OK {
            Ok(db)
        } else {
            Err(db.error(code))
        }
    }

    fn error(&self, code: c_int) -> io::Error {
        // SAFETY: the handle is open.
        let message = unsafe { sqlite3_errmsg(self.0.as_ptr()) };
        // SAFETY: the message is a C string that lives until the next call on the handle.
        let message = unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned();
        let kind = match code & 0xff {
            BUSY | LOCKED => io::ErrorKind::ResourceBusy,
            // The file itself is damaged: reading it again fails again.
            CORRUPT | NOTADB => io::ErrorKind::InvalidData,
            _ => io::ErrorKind::Other,
        };
        io::Error::new(kind, message)
    }

    /// Runs `sql`, one statement or more, ignoring any rows.
    pub fn exec(&self, sql: &str) -> io::Result<()> {
        let sql = CString::new(sql)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        // SAFETY: the handle is open and `sql` is a C string; no callback, and no message asked for.
        let code = unsafe {
            sqlite3_exec(
                self.0.as_ptr(),
                sql.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if code == OK {
            Ok(())
        } else {
            Err(self.error(code))
        }
    }

    /// Runs the one statement `sql`, visiting each row in turn.
    pub fn rows(&self, sql: &str, mut visit: impl FnMut(&Row<'_>)) -> io::Result<()> {
        let length = c_int::try_from(sql.len())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let mut stmt = ptr::null_mut();
        // SAFETY: the handle is open, `sql` names `length` bytes and `stmt` is writable.
        let code = unsafe {
            sqlite3_prepare_v2(
                self.0.as_ptr(),
                sql.as_ptr().cast(),
                length,
                &raw mut stmt,
                ptr::null_mut(),
            )
        };
        if code != OK {
            return Err(self.error(code));
        }
        let Some(stmt) = NonNull::new(stmt) else {
            return Ok(());
        };
        let row = Row(stmt, PhantomData);
        let code = loop {
            // SAFETY: the statement is prepared and not finalized.
            match unsafe { sqlite3_step(stmt.as_ptr()) } {
                ROW => visit(&row),
                code => break code,
            }
        };
        // SAFETY: the statement is prepared and finalized once; `row` is not used after.
        unsafe { sqlite3_finalize(stmt.as_ptr()) };
        if code == DONE {
            Ok(())
        } else {
            Err(self.error(code))
        }
    }

    /// Whether the table `name` exists.
    pub fn has_table(&self, name: &str) -> io::Result<bool> {
        let mut found = false;
        let sql = format!(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '{}'",
            name.replace('\'', "''")
        );
        self.rows(&sql, |_| found = true)?;
        Ok(found)
    }

    /// The column names of the table `name`.
    pub fn columns(&self, name: &str) -> io::Result<Vec<String>> {
        let mut columns = Vec::new();
        let sql = format!("PRAGMA table_info('{}')", name.replace('\'', "''"));
        self.rows(&sql, |row| {
            columns.push(row.text(1).unwrap_or_default().to_owned());
        })?;
        Ok(columns)
    }
}

/// The row a statement is on. Read each column as one type: its text or bytes live until the next step.
#[derive(Debug)]
pub struct Row<'a>(NonNull<Stmt>, PhantomData<&'a Db>);

impl Row<'_> {
    fn is_null(&self, column: c_int) -> bool {
        // SAFETY: the statement is on a row.
        unsafe { sqlite3_column_type(self.0.as_ptr(), column) == NULL }
    }

    /// The column as an integer, None when NULL.
    pub fn int(&self, column: c_int) -> Option<i64> {
        if self.is_null(column) {
            return None;
        }
        // SAFETY: the statement is on a row.
        Some(unsafe { sqlite3_column_int64(self.0.as_ptr(), column) })
    }

    /// The column as a real, None when NULL.
    pub fn real(&self, column: c_int) -> Option<f64> {
        if self.is_null(column) {
            return None;
        }
        // SAFETY: the statement is on a row.
        Some(unsafe { sqlite3_column_double(self.0.as_ptr(), column) })
    }

    /// The column as text, None when NULL or not UTF-8.
    pub fn text(&self, column: c_int) -> Option<&str> {
        std::str::from_utf8(self.bytes(column, true)?).ok()
    }

    /// The column as bytes, None when NULL.
    pub fn blob(&self, column: c_int) -> Option<&[u8]> {
        self.bytes(column, false)
    }

    fn bytes(&self, column: c_int, text: bool) -> Option<&[u8]> {
        if self.is_null(column) {
            return None;
        }
        let stmt = self.0.as_ptr();
        let start: *const u8 = if text {
            // SAFETY: the statement is on a row.
            unsafe { sqlite3_column_text(stmt, column) }
        } else {
            // SAFETY: the statement is on a row.
            unsafe { sqlite3_column_blob(stmt, column) }.cast()
        };
        // SAFETY: the statement is on a row; the length is that of the conversion just made.
        let length = usize::try_from(unsafe { sqlite3_column_bytes(stmt, column) }).ok()?;
        if start.is_null() || length == 0 {
            return Some(&[]);
        }
        // SAFETY: SQLite keeps `length` bytes at `start` until the next step or conversion of this column.
        Some(unsafe { std::slice::from_raw_parts(start, length) })
    }
}

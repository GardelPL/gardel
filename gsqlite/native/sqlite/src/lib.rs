//! The shim of `SQLITE` (src/sqlite.gdl) over `rusqlite`, with SQLite built in.
//!
//! A `DB` is a [`Handle`] of [`Db`]: the connection and the text of its last error.
//! Parameters and rows cross as JSON in the row format of `SQL` (src/sql.gdl): `null`,
//! `{"i":"42"}`, `{"r":"1.5"}`, `{"t":"text"}`, `{"b":"68656c"}`.
//!
//! `gsqlite_service` (the SQLite service of reactive programs) reuses the row format, the
//! error codes and the reading of rows from here, and the same `rusqlite` and `serde_json`.

use gardel_ffi::{gardel_bytes, guard, BytesIn, BytesOut, Handle, Status};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value as Json};
use std::ffi::c_void;
use std::fmt::Write;

pub use rusqlite;
pub use serde_json;

/// Checks, written by `gardelc ffi-bindings SQLITE`, that each function below has the
/// signature its Gardel declaration gives.
mod gardel_sqlite;

/// SQLite's primary result codes the shim gives itself.
pub const SQLITE_ERROR: Status = 1;
pub const SQLITE_CANTOPEN: Status = 14;
pub const SQLITE_MISUSE: Status = 21;

/// The primary result code of a `rusqlite` error: SQLite's own, else `SQLITE_ERROR`.
#[must_use]
pub fn code(e: &rusqlite::Error) -> Status {
    match e {
        rusqlite::Error::SqliteFailure(f, _) => f.extended_code & 0xff,
        _ => SQLITE_ERROR,
    }
}

/// The rows `sql` gives with `values` bound, each an array of values in the row format.
///
/// # Errors
/// What `rusqlite` gives for a statement that does not prepare or run.
pub fn query_rows(conn: &Connection, sql: &str, values: Vec<Value>) -> rusqlite::Result<Vec<Json>> {
    let mut stmt = conn.prepare(sql)?;
    let columns = stmt.column_count();
    let mut rows = stmt.query(params_from_iter(values))?;
    let mut all = Vec::new();
    while let Some(row) = rows.next()? {
        let cells = (0..columns).map(|i| row.get_ref(i).map(to_json)).collect::<rusqlite::Result<Vec<_>>>()?;
        all.push(Json::Array(cells));
    }
    Ok(all)
}

/// An open database and the text of the last error through it.
pub struct Db {
    conn: Connection,
    message: String,
}

impl Db {
    /// Records `text` as the last error and gives `code`.
    fn fail(&mut self, code: Status, text: String) -> Status {
        self.message = text;
        code
    }

    /// Records a `rusqlite` error and gives its primary result code.
    fn sqlite_error(&mut self, e: &rusqlite::Error) -> Status {
        self.fail(code(e), e.to_string())
    }

    /// The statement parameters in `params`, a JSON array of values.
    fn params(&mut self, params: &[u8]) -> Result<Vec<Value>, Status> {
        let parsed: Result<Vec<Json>, String> = serde_json::from_slice(params).map_err(|e| e.to_string());
        let values = parsed.and_then(|items| items.iter().map(from_json).collect());
        values.map_err(|e| self.fail(SQLITE_MISUSE, format!("gsqlite: bad parameters: {e}")))
    }
}

/// A parameter in the row format, as a value to bind.
///
/// # Errors
/// A text saying why `v` is not a value in the row format.
pub fn from_json(v: &Json) -> Result<Value, String> {
    let tagged = |key: &str| v.get(key).and_then(Json::as_str);
    if v.is_null() {
        Ok(Value::Null)
    } else if let Some(s) = tagged("i") {
        s.parse().map(Value::Integer).map_err(|_| format!("not an integer: {s}"))
    } else if let Some(s) = tagged("r") {
        s.parse().map(Value::Real).map_err(|_| format!("not a real: {s}"))
    } else if let Some(s) = tagged("t") {
        Ok(Value::Text(s.to_string()))
    } else if let Some(s) = tagged("b") {
        hex(s).map(Value::Blob).ok_or_else(|| format!("not hexadecimal: {s}"))
    } else {
        Err(format!("not a value: {v}"))
    }
}

/// A column value in the row format.
#[must_use]
pub fn to_json(v: ValueRef<'_>) -> Json {
    let tagged = |key: &str, s: String| Json::Object(Map::from_iter([(key.to_string(), Json::String(s))]));
    match v {
        ValueRef::Null => Json::Null,
        ValueRef::Integer(i) => tagged("i", i.to_string()),
        ValueRef::Real(r) => tagged("r", format!("{r:?}")),
        ValueRef::Text(t) => tagged("t", String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => tagged(
            "b",
            b.iter().fold(String::with_capacity(2 * b.len()), |mut s, x| {
                let _ = write!(s, "{x:02x}");
                s
            }),
        ),
    }
}

/// The bytes the hexadecimal text `s` gives.
fn hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|d| u8::from_str_radix(d, 16).ok())).collect()
}

/// The UTF-8 text at `ptr`, or `SQLITE_MISUSE`.
///
/// # Safety
/// Gardel passes `len` bytes at `ptr`, borrowed for the call.
unsafe fn text<'a>(ptr: *const u8, len: usize) -> Result<&'a str, Status> {
    // SAFETY: as above.
    unsafe { BytesIn::new(ptr, len) }.as_str().ok_or(SQLITE_MISUSE)
}

/// `SQLITE.open`.
///
/// # Safety
/// `ptr` and `len` are a borrowed `STRING`, and `out` is valid for one write.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_open(ptr: *const u8, len: usize, out: *mut *mut c_void) -> Status {
    guard(|| {
        // SAFETY: Gardel passes the path as `len` bytes at `ptr`.
        let path = unsafe { text(ptr, len) }?;
        let conn = Connection::open(path).map_err(|_| SQLITE_CANTOPEN)?;
        // SAFETY: `out` is the routine's out pointer.
        unsafe { *out = Handle::new(Db { conn, message: String::new() }) };
        Ok(())
    })
}

/// `SQLITE.exec`.
///
/// # Safety
/// `db` is a handle `gsqlite_open` gave; the other pointers are borrowed `STRING`/`BYTES`
/// and the out pointer is valid for one write.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_exec(
    db: *mut c_void,
    sql_ptr: *const u8,
    sql_len: usize,
    params_ptr: *const u8,
    params_len: usize,
    out: *mut u64,
) -> Status {
    guard(|| {
        // SAFETY: as the function's contract says.
        let sql = unsafe { text(sql_ptr, sql_len) }?;
        // SAFETY: as above.
        let params = unsafe { BytesIn::new(params_ptr, params_len) };
        // SAFETY: `db` is a handle of `Db`.
        let changed = unsafe {
            Handle::<Db>::with(db, |d| {
                let values = d.params(params.as_slice())?;
                d.conn.execute(sql, params_from_iter(values)).map_err(|e| d.sqlite_error(&e))
            })
        }?;
        // SAFETY: `out` is the routine's out pointer.
        unsafe { *out = changed as u64 };
        Ok(())
    })
}

/// `SQLITE.query`.
///
/// # Safety
/// As [`gsqlite_exec`].
#[no_mangle]
pub unsafe extern "C" fn gsqlite_query(
    db: *mut c_void,
    sql_ptr: *const u8,
    sql_len: usize,
    params_ptr: *const u8,
    params_len: usize,
    out: *mut gardel_bytes,
) -> Status {
    guard(|| {
        // SAFETY: as the function's contract says.
        let sql = unsafe { text(sql_ptr, sql_len) }?;
        // SAFETY: as above.
        let params = unsafe { BytesIn::new(params_ptr, params_len) };
        // SAFETY: `db` is a handle of `Db`.
        let rows = unsafe {
            Handle::<Db>::with(db, |d| {
                let values = d.params(params.as_slice())?;
                let all = query_rows(&d.conn, sql, values);
                all.map_err(|e| d.sqlite_error(&e))
            })
        }?;
        let text = json!(rows).to_string();
        // SAFETY: `out` is the routine's out pointer.
        unsafe { *out = BytesOut::from_slice(text.as_bytes()).into_raw() };
        Ok(())
    })
}

/// `SQLITE.message`: "" when there was no error, and a fixed text once closed.
///
/// # Safety
/// `db` is a handle `gsqlite_open` gave.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_message(db: *mut c_void) -> gardel_bytes {
    // SAFETY: `db` is a handle of `Db`.
    let text = unsafe { Handle::<Db>::with(db, |d| Ok(d.message.clone())) };
    let text = text.unwrap_or_else(|_| "gsqlite: the database is closed".to_string());
    BytesOut::from_slice(text.as_bytes()).into_raw()
}

/// `SQLITE.close`.
///
/// # Safety
/// `db` is a handle `gsqlite_open` gave.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_close(db: *mut c_void) {
    // SAFETY: `db` is a handle of `Db`.
    unsafe { Handle::<Db>::close(db) }
}

/// The release of `DB`: once, by Gardel's runtime, on any thread.
///
/// # Safety
/// `db` is a handle `gsqlite_open` gave, released only once.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_release(db: *mut c_void) {
    // SAFETY: as above.
    unsafe { Handle::<Db>::release(db) }
}

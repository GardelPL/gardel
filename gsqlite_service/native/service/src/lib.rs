//! The SQLite service of reactive programs (`[native.services] sqlite`), over `gsqlite`'s
//! shim: the same `rusqlite`, SQLite built in, and the same row format.
//!
//! A request is one JSON object; the reply to a request that succeeds is JSON too:
//!
//! - `{"op":"open","path":"todos.db"}` gives `{"db":1}`: databases are numbered from 1, and a
//!   number is never given twice;
//! - `{"op":"exec","db":1,"sql":"...","params":[...]}` gives `{"changed":n}`;
//! - `{"op":"query","db":1,"sql":"...","params":[...]}` gives the rows, `[[v, ...], ...]`;
//! - `{"op":"batch","db":1,"steps":[{"sql":"...","params":[...]}, ...]}` runs every step in
//!   one transaction, all or none, and gives `{"changed":[n, ...]}`;
//! - `{"op":"close","db":1}` gives `{}`, and may be sent again.
//!
//! `params` may be left out. A failure is a status: SQLite's primary result code, 14 for an
//! open that fails, 21 (`SQLITE_MISUSE`) for a request not in this format or an unknown
//! database, 71 (`CLOSED`) for a closed one. The host runs the service on one thread of its
//! own, so the table of databases is never contended; the lock only makes it `Sync`.

use gardel_ffi::{gardel_bytes, guard, BytesIn, BytesOut, Status, CLOSED};
use gsqlite_shim::rusqlite::types::Value;
use gsqlite_shim::rusqlite::{params_from_iter, Connection};
use gsqlite_shim::serde_json::{self, json, Value as Json};
use gsqlite_shim::{code, from_json, query_rows, SQLITE_CANTOPEN, SQLITE_MISUSE};
use std::sync::{Mutex, MutexGuard};

/// The databases opened, by number less one; `None` once closed.
static DATABASES: Mutex<Vec<Option<Connection>>> = Mutex::new(Vec::new());

/// The table of databases, also after a panic of an earlier request.
fn databases() -> MutexGuard<'static, Vec<Option<Connection>>> {
    DATABASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The text of the field `key` of the request.
fn text<'a>(r: &'a Json, key: &str) -> Result<&'a str, Status> {
    r.get(key).and_then(Json::as_str).ok_or(SQLITE_MISUSE)
}

/// The parameters of `r` (none if it gives none), as values to bind.
fn params(r: &Json) -> Result<Vec<Value>, Status> {
    match r.get("params") {
        None => Ok(Vec::new()),
        Some(Json::Array(items)) => items.iter().map(|v| from_json(v).map_err(|_| SQLITE_MISUSE)).collect(),
        Some(_) => Err(SQLITE_MISUSE),
    }
}

/// Runs `f` on the open database `r` names.
fn with_db<R>(r: &Json, f: impl FnOnce(&mut Connection) -> Result<R, Status>) -> Result<R, Status> {
    let n = r.get("db").and_then(Json::as_u64).ok_or(SQLITE_MISUSE)?;
    let mut all = databases();
    let slot = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)).and_then(|i| all.get_mut(i));
    match slot {
        Some(Some(conn)) => f(conn),
        Some(None) => Err(CLOSED),
        None => Err(SQLITE_MISUSE),
    }
}

/// The reply to the request `req`, or the status of its failure.
///
/// # Errors
/// The status of the failure, as the module's documentation lists them.
pub fn answer(req: &[u8]) -> Result<Json, Status> {
    let r: Json = serde_json::from_slice(req).map_err(|_| SQLITE_MISUSE)?;
    match text(&r, "op")? {
        "open" => {
            let conn = Connection::open(text(&r, "path")?).map_err(|_| SQLITE_CANTOPEN)?;
            let mut all = databases();
            all.push(Some(conn));
            Ok(json!({ "db": all.len() }))
        }
        "exec" => {
            let (sql, values) = (text(&r, "sql")?, params(&r)?);
            with_db(&r, |c| c.execute(sql, params_from_iter(values)).map(|n| json!({ "changed": n })).map_err(|e| code(&e)))
        }
        "query" => {
            let (sql, values) = (text(&r, "sql")?, params(&r)?);
            with_db(&r, |c| query_rows(c, sql, values).map(Json::Array).map_err(|e| code(&e)))
        }
        "batch" => {
            let steps = r.get("steps").and_then(Json::as_array).ok_or(SQLITE_MISUSE)?;
            let steps = steps.iter().map(|s| Ok((text(s, "sql")?, params(s)?))).collect::<Result<Vec<_>, Status>>()?;
            with_db(&r, |c| {
                // Dropped without `commit`, the transaction rolls back.
                let tx = c.transaction().map_err(|e| code(&e))?;
                let mut changed = Vec::with_capacity(steps.len());
                for (sql, values) in steps {
                    changed.push(tx.execute(sql, params_from_iter(values)).map_err(|e| code(&e))?);
                }
                tx.commit().map_err(|e| code(&e))?;
                Ok(json!({ "changed": changed }))
            })
        }
        "close" => {
            let n = r.get("db").and_then(Json::as_u64).ok_or(SQLITE_MISUSE)?;
            let mut all = databases();
            let slot = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)).and_then(|i| all.get_mut(i));
            match slot {
                Some(s) => {
                    // The connection closes when it is dropped, after the lock is released.
                    let conn = s.take();
                    drop(all);
                    drop(conn);
                    Ok(json!({}))
                }
                None => Err(SQLITE_MISUSE),
            }
        }
        _ => Err(SQLITE_MISUSE),
    }
}

/// The service: one request in, its reply out, or a status.
///
/// # Safety
/// The host passes `len` bytes at `request`, borrowed for the call, and `reply` valid for
/// one write.
#[no_mangle]
pub unsafe extern "C" fn gsqlite_service(request: *const u8, len: usize, reply: *mut gardel_bytes) -> Status {
    guard(|| {
        // SAFETY: as the function's contract says.
        let req = unsafe { BytesIn::new(request, len) };
        let text = answer(req.as_slice())?.to_string();
        // SAFETY: `reply` is valid for one write, and is written only when the status is 0.
        unsafe { *reply = BytesOut::from_slice(text.as_bytes()).into_raw() };
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gardel's allocator, which a program defines; never called by these tests.
    #[no_mangle]
    extern "C" fn gardel_ffi_bytes_new(_len: usize) -> gardel_bytes {
        unreachable!("the tests call `answer`, which allocates no BYTES")
    }

    fn ask(req: &Json) -> Result<Json, Status> {
        answer(req.to_string().as_bytes())
    }

    fn open() -> u64 {
        ask(&json!({ "op": "open", "path": ":memory:" })).unwrap()["db"].as_u64().unwrap()
    }

    #[test]
    fn each_op_answers() {
        let db = open();
        let made = ask(&json!({ "op": "exec", "db": db, "sql": "create table t (a, b)" }));
        assert_eq!(made, Ok(json!({ "changed": 0 })));
        let step = |a: Json, b: Json| json!({ "sql": "insert into t values (?1, ?2)", "params": [a, b] });
        let batch = json!({ "op": "batch", "db": db, "steps": [
            step(json!({ "i": "-7" }), json!({ "r": "1.5" })),
            step(json!({ "t": "it's" }), json!({ "b": "00ff10" })),
            step(Json::Null, json!({ "t": "zürich" })),
        ] });
        assert_eq!(ask(&batch), Ok(json!({ "changed": [1, 1, 1] })));
        let rows = ask(&json!({ "op": "query", "db": db, "sql": "select a, b from t order by rowid" }));
        assert_eq!(
            rows,
            Ok(json!([
                [{ "i": "-7" }, { "r": "1.5" }],
                [{ "t": "it's" }, { "b": "00ff10" }],
                [null, { "t": "zürich" }],
            ]))
        );
        let one = ask(&json!({ "op": "query", "db": db, "sql": "select count(*) from t where a = ?1", "params": [{ "t": "it's" }] }));
        assert_eq!(one, Ok(json!([[{ "i": "1" }]])));
        assert_eq!(ask(&json!({ "op": "close", "db": db })), Ok(json!({})));
        assert_eq!(ask(&json!({ "op": "close", "db": db })), Ok(json!({})), "close may be sent again");
    }

    #[test]
    fn a_batch_that_fails_writes_nothing() {
        let db = open();
        ask(&json!({ "op": "exec", "db": db, "sql": "create table t (a not null)" })).unwrap();
        let batch = json!({ "op": "batch", "db": db, "steps": [
            { "sql": "insert into t values (1)" },
            { "sql": "insert into t values (null)" },
        ] });
        assert_eq!(ask(&batch), Err(19), "SQLITE_CONSTRAINT");
        let rows = ask(&json!({ "op": "query", "db": db, "sql": "select count(*) from t" }));
        assert_eq!(rows, Ok(json!([[{ "i": "0" }]])), "the first step is rolled back");
    }

    #[test]
    fn databases_are_numbered_and_checked() {
        let (a, b) = (open(), open());
        assert!(b > a, "a number is not given twice");
        ask(&json!({ "op": "close", "db": a })).unwrap();
        assert_eq!(ask(&json!({ "op": "query", "db": a, "sql": "select 1" })), Err(CLOSED));
        assert_eq!(ask(&json!({ "op": "query", "db": b, "sql": "select 1" })), Ok(json!([[{ "i": "1" }]])));
        assert_eq!(ask(&json!({ "op": "query", "db": 0, "sql": "select 1" })), Err(SQLITE_MISUSE));
        assert_eq!(ask(&json!({ "op": "query", "db": 1_000_000, "sql": "select 1" })), Err(SQLITE_MISUSE));
    }

    #[test]
    fn requests_out_of_format_are_misuse() {
        let db = open();
        assert_eq!(answer(b"not json"), Err(SQLITE_MISUSE));
        assert_eq!(ask(&json!({ "op": "drop" })), Err(SQLITE_MISUSE));
        assert_eq!(ask(&json!({ "op": "exec", "db": db })), Err(SQLITE_MISUSE), "no sql");
        let bad = json!({ "op": "query", "db": db, "sql": "select ?1", "params": [{ "i": "x" }] });
        assert_eq!(ask(&bad), Err(SQLITE_MISUSE), "not an integer");
        assert_eq!(ask(&json!({ "op": "query", "db": db, "sql": "selec 1" })), Err(1), "a syntax error is SQLITE_ERROR");
        assert_eq!(ask(&json!({ "op": "open", "path": "/no/such/dir/x.db" })), Err(SQLITE_CANTOPEN));
    }
}

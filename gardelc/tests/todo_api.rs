//! `examples/todo_api` (Task F.6): a REST service with a state, on `grest`, kept in SQLite
//! (G.6b, `plan/ffi/sqlite_service_plan.md` Step 4). It verifies under `--strict`, its store's
//! invariant is a fact a client proves through the contracts alone, and it serves create,
//! read, replace and delete over real sockets; its todos outlive a restart, a recorded session
//! replays with no database, and a write that fails stops it.

use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output};

/// The suffix gardelc gives an executable: `.exe` on Windows, none elsewhere.
const EXE: &str = std::env::consts::EXE_SUFFIX;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn all(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn assert_ok(out: &Output) {
    assert!(out.status.success(), "{}", all(out));
    assert!(all(out).contains("0 errors, 0 warnings"), "{}", all(out));
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("gardelc_todo_{}_{name}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).expect("temporary directory");
        Self(dir)
    }

    fn check(&self, project: &PathBuf) -> Output {
        Command::new(env!("CARGO_BIN_EXE_gardelc"))
            .current_dir(&self.0)
            .env("GARDEL_CACHE_DIR", self.0.join("cache"))
            .args(["--project", &project.to_string_lossy(), "--strict"])
            .output()
            .expect("gardelc runs")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A package holding the example's `TODO` and `TODO_STORE`, and a client module with a
/// routine for each of `claims`, which ensures it.
fn store_client(dir: &Dir, claims: &[(&str, &str)]) -> PathBuf {
    let project = dir.0.join("client");
    fs::create_dir_all(project.join("src")).expect("source directory");
    let gjson = root().join("gjson").canonicalize().expect("gjson exists");
    let gjson = gjson.to_string_lossy().replace('\\', "/").replace("//?/", "");
    fs::write(
        project.join("Gardel.toml"),
        format!("[project]\nname = \"store-client\"\nversion = \"0.1.0\"\n\n[dependencies]\ngjson = {{ path = \"{gjson}\" }}\n"),
    )
    .expect("manifest");
    for file in ["todo.gdl", "todo_store.gdl"] {
        fs::copy(root().join("examples/todo_api/src").join(file), project.join("src").join(file)).expect("the example's file");
    }
    let routines: Vec<String> = claims
        .iter()
        .map(|(tag, claim)| format!("  {tag}_holds(s: TODO_STORE, t: TODO, k: NAT): BOOL\n    do\n      True\n    ensure\n      {tag}: {claim}\n    end\n"))
        .collect();
    fs::write(project.join("src/client.gdl"), format!("functions CLIENT\n\nfeature {{ANY}}\n\n{}\nend\n", routines.join("\n")))
        .expect("client");
    project
}

/// What any state of the service satisfies, whatever requests led to it: each todo is kept
/// under its own id, no todo has an id at or past the next, and so an added todo leaves every
/// id past its own free. And what each change does: an added todo is found, a deleted one is
/// not, a replaced one has its new `done`, and the other todos stay.
#[test]
fn a_client_proves_the_store_invariant() {
    let dir = Dir::new("facts");
    let project = store_client(
        &dir,
        &[
            ("keyed", "s.find(k).is_some implies s.find(k).get.todo_id = k"),
            ("fresh", "k >= s.next_id implies s.find(k).is_none"),
            ("added_fresh", "(s.has_room and t.todo_id = s.next_id and k > s.next_id) implies s.add(t).find(k).is_none"),
            ("deleted_keep_next", "s.remove(k).next_id = s.next_id"),
            ("deleted_gone", "s.remove(k).find(k).is_none"),
            ("added_found", "(s.has_room and t.todo_id = s.next_id) implies s.add(t).find(t.todo_id).is_some"),
            ("others_kept", "(s.find(k).is_some and k != t.todo_id) implies s.remove(t.todo_id).find(k).is_some"),
            ("replaced_done", "s.find(t.todo_id).is_some implies (s.replace(t).find(t.todo_id).get.is_done = t.is_done)"),
            ("started", "(k >= 1 and k <= 1000001) implies TODO_STORE.starting_at(k).next_id = k"),
            ("restored_found", "(t.todo_id < s.next_id and s.find(t.todo_id).is_none) implies s.restored(t).find(t.todo_id).is_some"),
            ("restored_next", "(t.todo_id < s.next_id and s.find(t.todo_id).is_none) implies s.restored(t).next_id = s.next_id"),
        ],
    );
    assert_ok(&dir.check(&project));
}

#[test]
fn a_claim_past_the_store_invariant_does_not_verify() {
    let lies = [
        // A store may be empty.
        ("claim_found", "s.find(k).is_some"),
        // A deleted todo leaves a gap below the next id.
        ("claim_dense", "k < s.next_id implies s.find(k).is_some"),
        // The next id never goes back, so a store never reuses one.
        ("claim_reuse", "s.remove(k).next_id < s.next_id"),
        // A delete deletes one todo, not every other.
        ("claim_delete_all", "s.remove(t.todo_id).find(k).is_none"),
    ];
    let dir = Dir::new("lies");
    let out = dir.check(&store_client(&dir, &lies));
    assert!(!out.status.success(), "the lies must fail:\n{}", all(&out));
    for (tag, _) in lies {
        assert!(all(&out).contains(&format!("condition `{tag}` failed")), "{tag} must be refused:\n{}", all(&out));
    }
}

/// A port nothing holds: the one the system gives, let go of.
fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port").local_addr().expect("its address").port()
}

/// Whether something listens on `port` within 5 seconds.
fn listens(port: u16) -> bool {
    (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    })
}

/// The service verifies, then answers a session of requests over real sockets, each on its
/// own connection, in the state the requests before it left, and keeps the todos in the
/// database given as its second argument.
#[test]
fn todo_api_verifies_and_serves_crud_over_sockets() {
    let dir = Dir::new("serve");
    assert_ok(&dir.check(&root().join("examples/todo_api")));

    let db = dir.0.join("todos.db");
    let port = free_port();
    let mut server = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .arg(port.to_string())
        .arg(&db)
        .spawn()
        .expect("the service starts");
    let up = listens(port);
    // The whole session is one persistent connection: each answer is read by its length.
    let socket = std::cell::RefCell::new(None::<std::net::TcpStream>);
    let ask = |method: &str, path: &str, body: Option<&str>| -> String {
        let mut slot = socket.borrow_mut();
        let socket = slot.get_or_insert_with(|| std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect"));
        let request = match body {
            None => format!("{method} {path} HTTP/1.1\r\nHost: test\r\n\r\n"),
            Some(b) => format!("{method} {path} HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n{b}", b.len()),
        };
        socket.write_all(request.as_bytes()).expect("request");
        read_answer(socket)
    };
    let session: &[(&str, &str, Option<&str>)] = &[
        ("POST", "/todos", Some(r#"{"title":"milk"}"#)),
        ("POST", "/todos", Some(r#"{"title":"eggs","done":true}"#)),
        ("GET", "/todos", None),
        ("PUT", "/todos/1", Some(r#"{"title":"oat milk","done":true}"#)),
        ("DELETE", "/todos/2", None),
        ("GET", "/todos/2", None),
        ("POST", "/todos", Some(r#"{"title":""}"#)),
        ("POST", "/todos", Some("not json")),
        ("POST", "/todos", Some(r#"{"title":"tea"}"#)),
        ("GET", "/todos", None),
        ("GET", "/todos/3", None),
        ("DELETE", "/todos/2", None),
        ("PUT", "/todos/9", Some(r#"{"title":"x"}"#)),
        ("PATCH", "/todos/1", None),
    ];
    let answers: Vec<String> = if up { session.iter().map(|(m, p, b)| ask(m, p, *b)).collect() } else { vec![] };
    // After the last answer the server closes the connection.
    let closed = up && {
        let mut rest = Vec::new();
        socket.borrow_mut().as_mut().expect("the connection").read_to_end(&mut rest).map_or(false, |_| rest.is_empty())
    };
    drop(server.kill());
    drop(server.wait());
    assert!(up, "the service did not start listening");
    let json = |code: u32, body: &str| format!("HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let not_found = json(404, r#"{"error":"not found"}"#);
    let expected = [
        json(201, r#"{"done":false,"id":1,"title":"milk"}"#),
        json(201, r#"{"done":true,"id":2,"title":"eggs"}"#),
        json(200, r#"[{"done":false,"id":1,"title":"milk"},{"done":true,"id":2,"title":"eggs"}]"#),
        json(200, r#"{"done":true,"id":1,"title":"oat milk"}"#),
        "HTTP/1.1 204\r\nContent-Length: 0\r\n\r\n".to_string(),
        not_found.clone(),
        json(400, r#"{"error":"a todo is an object with a title of 1 to 200 bytes and a boolean done"}"#),
        json(400, r#"{"at":0,"error":"invalid JSON body"}"#),
        // The id of the deleted todo is not given again.
        json(201, r#"{"done":false,"id":3,"title":"tea"}"#),
        json(200, r#"[{"done":true,"id":1,"title":"oat milk"},{"done":false,"id":3,"title":"tea"}]"#),
        json(200, r#"{"done":false,"id":3,"title":"tea"}"#),
        not_found.clone(),
        not_found,
        // `ghttp` knows no `PATCH`, so the request never reaches the router, and the
        // connection is closed after the error.
        "HTTP/1.1 501\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string(),
    ];
    for (i, (got, want)) in answers.iter().zip(expected.iter()).enumerate() {
        assert_eq!(got, want, "request {i}: {:?}", session[i]);
    }
    assert!(closed, "the connection stays open after the error");

    the_todos_outlive_a_restart(&dir, &db);
    logs_each_request_on_the_port_from_the_environment(&dir);
    refuses_a_command_line_that_does_not_fit(&dir);
    a_file_that_is_not_a_database_stops_it(&dir);
    a_write_that_fails_answers_500_and_stops_it(&dir);
    the_trust_report_names_the_service(&dir);
}

/// Each request on a connection of its own, answered.
fn ask_once(port: u16, method: &str, path: &str, body: Option<&str>) -> String {
    let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let request = match body {
        None => format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n"),
        Some(b) => format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{b}", b.len()),
    };
    socket.write_all(request.as_bytes()).expect("request");
    read_answer(&mut socket)
}

/// Started again on the same database, the service has the todos the session left, and the
/// next id: the id of the deleted todo 2 is not given again, nor the 3 of the last one.
fn the_todos_outlive_a_restart(dir: &Dir, db: &std::path::Path) {
    let port = free_port();
    let mut server = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .arg(port.to_string())
        .arg(db)
        .spawn()
        .expect("the service starts again");
    let up = listens(port);
    let answers: Vec<String> = if up {
        vec![ask_once(port, "GET", "/todos", None), ask_once(port, "POST", "/todos", Some(r#"{"title":"jam"}"#))]
    } else {
        vec![]
    };
    drop(server.kill());
    drop(server.wait());
    assert!(up, "the service did not start again");
    let body = |a: &String| a.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
    assert_eq!(body(&answers[0]), r#"[{"done":true,"id":1,"title":"oat milk"},{"done":false,"id":3,"title":"tea"}]"#, "{answers:?}");
    assert!(answers[1].starts_with("HTTP/1.1 201"), "{answers:?}");
    assert_eq!(body(&answers[1]), r#"{"done":false,"id":4,"title":"jam"}"#, "{answers:?}");
}

/// A file that is not a database stops the service with exit status 1 and SQLite's code (26)
/// before it listens.
fn a_file_that_is_not_a_database_stops_it(dir: &Dir) {
    let bad = dir.0.join("not_a.db");
    fs::write(&bad, "this is not a database, but it is long enough to have a header to read.\n".repeat(20)).expect("the file");
    let out = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .arg(free_port().to_string())
        .arg(&bad)
        .output()
        .expect("the service runs");
    assert_eq!(out.status.code(), Some(1), "{}", all(&out));
    assert!(all(&out).contains("todo_api: the database could not be prepared (code 26)"), "{}", all(&out));
}

/// A script gives the database's replies (no service runs, and no database is made): the
/// start-up's four, then a `POST` whose write fails. It is answered `500`, and the service
/// stops with exit status 1 and a log line naming the code.
fn a_write_that_fails_answers_500_and_stops_it(dir: &Dir) {
    let pct = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let body = r#"{"title":"milk"}"#;
    let post = format!("POST /todos HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let script = [
        format!("NativeReply:1:{}", pct(r#"{"db":1}"#)),
        format!("NativeReply:2:{}", pct(r#"{"changed":[0,0,1]}"#)),
        format!("NativeReply:3:{}", pct(r#"[[{"i":"1"}]]"#)),
        format!("NativeReply:4:{}", pct("[]")),
        "Accepted:1".to_string(),
        format!("Received:1:{}", pct(&post)),
        "NativeFailed:0:13".to_string(),
    ]
    .join(" ");
    let db = dir.0.join("scripted.db");
    let out = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .args(["8000", &db.to_string_lossy()])
        .env("GARDEL_EVENTS", &script)
        .env_remove("GARDEL_LOG_LEVEL")
        .output()
        .expect("the scripted run");
    let err = String::from_utf8_lossy(&out.stderr).replace('\r', "");
    assert_eq!(out.status.code(), Some(1), "{}", all(&out));
    assert!(err.contains("native: 0 sqlite %7B%22op%22%3A%22batch%22"), "{err}");
    assert!(err.contains("net: Send 1 HTTP%2F1%2E1%20500"), "{err}");
    assert!(err.contains("severe: todo_api: a write to the database failed with code 13; stopping"), "{err}");
    assert!(!db.exists(), "a scripted run opens no database");
}

/// The trust report of `todo_api`: the `sqlite` service and its crate, and `gsqlite`'s crate,
/// handle and five routines, linked in with it though `todo_api` calls none.
fn the_trust_report_names_the_service(dir: &Dir) {
    let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
        .current_dir(&dir.0)
        .args(["--trust-report", "--project", &root().join("examples/todo_api").to_string_lossy()])
        .output()
        .expect("gardelc runs");
    let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    assert!(text.contains("  service sqlite  \"gsqlite_service\"  Gardel.toml:"), "{text}");
    assert!(text.contains("  Rust crates: native/service (gsqlite_service_shim)\n"), "{text}");
    assert!(text.contains("  Rust crates: native/sqlite (gsqlite_shim)\n") && text.contains("  handle DB  release \"gsqlite_release\""), "{text}");
    assert!(
        text.contains("5 foreign routines (0 pure, 5 effectful), 1 handle type, 1 native service, 0 trusted clauses, 0 C files, 2 Rust crates,"),
        "{text}"
    );
}

/// The command line is read with `gcli` (Task H.13): one that does not fit prints the usage
/// and stops with exit status 2, and `--help` prints it and stops with 0.
fn refuses_a_command_line_that_does_not_fit(dir: &Dir) {
    let run = |args: &[&str]| {
        Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
            .args(args)
            .env_remove("TODO_API_PORT")
            .output()
            .expect("the service runs")
    };
    let out = run(&["8000", "todos.db", "extra"]);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("todo_api: unexpected argument extra"), "{}", all(&out));
    assert!(all(&out).contains("usage: todo_api [<port>] [<database>]"), "{}", all(&out));
    let out = run(&["--port", "8000"]);
    assert_eq!(out.status.code(), Some(2), "{}", all(&out));
    assert!(all(&out).contains("todo_api: unknown option --port"), "{}", all(&out));
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0), "{}", all(&out));
    assert!(all(&out).starts_with("usage: todo_api [<port>] [<database>]"), "{}", all(&out));
}

/// With no argument the service listens on `TODO_API_PORT` (Task H.2), keeps its todos in the
/// file `TODO_API_DB` names, and logs each request it answers at `Info` on standard error; the
/// run's recording replays to the same lines with the database deleted, and makes none.
fn logs_each_request_on_the_port_from_the_environment(dir: &Dir) {
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port").local_addr().expect("its address").port();
    let mut server = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .current_dir(&dir.0)
        .env("TODO_API_PORT", port.to_string())
        .env("TODO_API_DB", "env.db")
        .env("GARDEL_RECORD", "env.log")
        .env_remove("GARDEL_LOG_LEVEL")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the service starts");
    let up = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    let answers: Vec<String> = if up {
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let body = r#"{"title":"milk"}"#;
        let asks = [
            format!("POST /todos HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
            "GET /todos/1 HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n".to_string(),
        ];
        asks.iter()
            .map(|a| {
                socket.write_all(a.as_bytes()).expect("request");
                read_answer(&mut socket)
            })
            .collect()
    } else {
        vec![]
    };
    // The answers are out before the lines are read: the second closed the connection.
    std::thread::sleep(std::time::Duration::from_millis(300));
    drop(server.kill());
    let out = server.wait_with_output().expect("the service's output");
    assert!(up, "the service did not listen on TODO_API_PORT:\n{}", all(&out));
    assert!(answers.len() == 2 && answers[0].starts_with("HTTP/1.1 201") && answers[1].starts_with("HTTP/1.1 200"), "{answers:?}");
    let lines = |o: &Output| -> Vec<String> {
        String::from_utf8_lossy(&o.stderr).lines().filter(|l| l.starts_with("info: ")).map(str::to_string).collect()
    };
    assert_eq!(lines(&out), ["info: POST /todos", "info: GET /todos/1"], "{}", all(&out));
    let log = fs::read_to_string(dir.0.join("env.log")).expect("a recording");
    assert!(log.contains("command ReadEnv:1:TODO%5FAPI%5FPORT\n") && log.contains("command Log:info:GET%20%2Ftodos%2F1\n"), "{log}");
    assert!(log.contains("command ReadEnv:2:TODO%5FAPI%5FDB\n") && log.contains("command Native:0:sqlite:%7B%22op%22%3A%22batch%22"), "{log}");
    assert!(dir.0.join("env.db").exists(), "the database is made");
    fs::remove_file(dir.0.join("env.db")).expect("delete the database");

    // The recording stops where the service was killed; its replay listens on nothing, reads
    // no variable, and writes the same lines.
    let again = Command::new(dir.0.join(format!("build/todo_api_bin{EXE}")))
        .current_dir(&dir.0)
        .env("GARDEL_REPLAY", "env.log")
        .env_remove("TODO_API_PORT")
        .env_remove("TODO_API_DB")
        .env_remove("GARDEL_LOG_LEVEL")
        .output()
        .expect("the replay runs");
    assert_eq!(lines(&again), lines(&out), "{}", all(&again));
    assert!(!all(&again).contains("differs from the log"), "{}", all(&again));
    assert!(!dir.0.join("env.db").exists(), "a replay opens no database");

    // `grest`'s trace properties hold over the recording (Task H.20): both requests were
    // answered, and the one that asked to close was the last, with the connection closed.
    for property in ["REST_TRACE.each_request_answered", "REST_TRACE.closes_when_asked"] {
        let out = Command::new(env!("CARGO_BIN_EXE_gardelc"))
            .current_dir(&dir.0)
            .env("GARDEL_CACHE_DIR", dir.0.join("cache"))
            .args(["check-log", "env.log", property, "--project", &root().join("grest").to_string_lossy()])
            .output()
            .expect("gardelc runs");
        assert!(out.status.success() && all(&out).contains(&format!("{property} holds")), "{}\n{log}", all(&out));
    }
}

/// One answer from `socket`: its head, up to the blank line, and as many body bytes as its
/// `Content-Length` says. A connection that ends first gives what arrived.
pub fn read_answer(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(10))).expect("timeout");
    let mut got: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    while !got.ends_with(b"\r\n\r\n") {
        match socket.read(&mut byte) {
            Ok(1) => got.push(byte[0]),
            _ => return String::from_utf8_lossy(&got).into_owned(),
        }
    }
    let head = String::from_utf8_lossy(&got).into_owned();
    let length = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, v)| v.trim().parse::<usize>().expect("a length"));
    let mut body = vec![0u8; length];
    socket.read_exact(&mut body).expect("the body");
    got.extend(body);
    String::from_utf8_lossy(&got).into_owned()
}

//! `gardelc check-log` (Task H.20, decision 12): runs a trace property over a recorded event log
//! (spec §11.6). A property is a pure routine `holds(log: LIST[LOG_ENTRY]): BOOL` of a package
//! that depends on `gtrace`, or of `gtrace` itself. The command writes a small client package in
//! `DIR/build/check_log`, whose one program reads the log on its standard input with
//! `LOG_READER` and calls the property; it verifies and builds that package as any other, then
//! runs the program over the log. The exit status is 0 when the property holds, 1 when it does
//! not, and 2 when the log or the command is wrong or the package does not build.
//!
//! This proves nothing about runs that were not recorded: it is a test.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Options {
    log: PathBuf,
    module: String,
    routine: String,
    project: PathBuf,
}

fn usage(msg: &str) -> i32 {
    eprintln!("[ERROR] gardelc check-log: {msg}");
    eprintln!("Usage: gardelc check-log <LOG> <MODULE.routine> [--project <DIR>]");
    eprintln!("  LOG is a log written with GARDEL_RECORD; MODULE.routine is a property,");
    eprintln!("  `routine(log: LIST[LOG_ENTRY]): BOOL`, of the package in DIR (default `.`),");
    eprintln!("  which is `gtrace` or depends on it.");
    2
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut words = Vec::new();
    let mut project = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--project" {
            project = Some(PathBuf::from(args.get(i + 1).ok_or("--project: expected a directory")?));
            i += 2;
        } else if a.starts_with("--") {
            return Err(format!("unknown flag `{a}`"));
        } else {
            words.push(a.to_string());
            i += 1;
        }
    }
    let [log, property] = words.as_slice() else {
        return Err("expected a log and a property".to_string());
    };
    let (module, routine) = property.split_once('.').ok_or(format!("`{property}` is not MODULE.routine"))?;
    let upper = !module.is_empty()
        && module.starts_with(|c: char| c.is_ascii_uppercase())
        && module.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let lower = !routine.is_empty()
        && routine.starts_with(|c: char| c.is_ascii_lowercase())
        && routine.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !upper || !lower {
        return Err(format!("`{property}` is not MODULE.routine"));
    }
    Ok(Options {
        log: PathBuf::from(log),
        module: module.to_string(),
        routine: routine.to_string(),
        project: project.unwrap_or_else(|| PathBuf::from(".")),
    })
}

/// A path as a manifest or a message writes it: absolute, with forward slashes.
fn plain(p: &Path) -> String {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    p.to_string_lossy().replace('\\', "/").replace("//?/", "")
}

/// The client package's manifest: it depends on the property's package and on `gtrace`.
fn manifest(project: &Path) -> Result<String, String> {
    let (m, _) = crate::manifest::resolve_manifest_project_dir(project).map_err(|e| e.message)?;
    let mut deps = vec![(m.project.name.clone(), plain(project))];
    if m.project.name != "gtrace" {
        let gtrace = m.dependencies.iter().find(|d| d.name == "gtrace").ok_or(format!(
            "`{}` does not depend on gtrace, so it has no property over a log",
            m.project.name
        ))?;
        deps.push(("gtrace".to_string(), plain(&project.join(&gtrace.path))));
    }
    let mut text = "[project]\nname = \"check-log\"\nversion = \"0.1.0\"\n\n[dependencies]\n".to_string();
    for (name, path) in deps {
        let _ = writeln!(text, "\"{name}\" = {{ path = \"{path}\" }}");
    }
    Ok(text)
}

/// The program: it reads the log's lines, then calls the property.
fn program(module: &str, routine: &str) -> String {
    format!(
        "-- Written by `gardelc check-log`: reads an event log on standard input and runs
-- `{module}.{routine}` over it. Exit status 0: it holds; 1: it does not; 2: not a log.
program CHECK_LOG

feature {{ANY}}

  say(text: STRING, code: EXIT_CODE): IO[EXIT_CODE]
    do
      with IO
        IO.print_line(text)
        IO.exit(code)
      end
    end

  verdict(lines: LIST[STRING]): IO[EXIT_CODE]
    do
      match LOG_READER.read(LIST_OPS.reverse(lines))
        case Ok(log) then
          if {module}.{routine}(log) then
            say(\"holds\", 0)
          else
            say(\"fails\", 1)
          end
        case Error(e) then
          match e
            case NotALog then say(\"not a log: no gardel-log 1 header\", 2)
            case BadLine(n) then say(\"not a log: line \".concat(NUMBER_TEXT.nat_to_text(n)), 2)
          end
      end
    end

  read_lines(n: NAT, lines: LIST[STRING]): IO[EXIT_CODE]
    require
      bounded: n <= 100000000
    variant
      100000000 - n
    do
      with IO
        line_res <- IO.read_line
        match line_res
          case Ok(line) then
            if n < 100000000 then
              read_lines(n + 1, lines.prepend(line))
            else
              verdict(lines)
            end
          case Error(_) then
            verdict(lines)
        end
      end
    end

  main(args: SEQ[STRING]): IO[EXIT_CODE]
    do
      read_lines(0, LIST.empty)
    end

end
"
    )
}

/// The last `n` lines of `text`, indented.
fn quote(text: &str, n: usize) {
    let lines: Vec<&str> = text.lines().collect();
    for l in &lines[lines.len().saturating_sub(n)..] {
        println!("    {l}");
    }
}

pub(crate) fn run(args: &[String]) -> i32 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    let property = format!("{}.{}", opts.module, opts.routine);
    if !opts.log.is_file() {
        eprintln!("[ERROR] gardelc check-log: there is no log `{}`", opts.log.display());
        return 2;
    }
    let manifest = match manifest(&opts.project) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("[ERROR] gardelc check-log: {e}");
            return 2;
        }
    };
    let work = opts.project.join("build").join("check_log");
    let written = fs::create_dir_all(work.join("src"))
        .and_then(|()| fs::write(work.join("Gardel.toml"), manifest))
        .and_then(|()| fs::write(work.join("src").join("check_log.gdl"), program(&opts.module, &opts.routine)));
    if let Err(e) = written {
        eprintln!("[ERROR] gardelc check-log: cannot write `{}`: {e}", work.display());
        return 2;
    }
    let me = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[ERROR] gardelc check-log: cannot find this gardelc: {e}");
            return 2;
        }
    };
    let build = Command::new(&me).current_dir(&work).args(["--project", ".", "--strict"]).stdin(Stdio::null()).output();
    let build = match build {
        Ok(b) => b,
        Err(e) => {
            eprintln!("[ERROR] gardelc check-log: the build could not start: {e}");
            return 2;
        }
    };
    if !build.status.success() {
        println!("[check-log] `{property}` did not verify or build:");
        quote(&format!("{}{}", String::from_utf8_lossy(&build.stdout), String::from_utf8_lossy(&build.stderr)), 40);
        return 2;
    }
    let mut native = crate::manifest::load_packages(&work)
        .map(|pkgs| crate::manifest::collect_native_inputs(&pkgs))
        .unwrap_or_default();
    if work.join("build/gardel_ffi.h").is_file() {
        native.include_dirs.push(work.join("build"));
    }
    if let Err(e) = crate::rust_build::prepare(&mut native, &work.join("build")) {
        println!("[check-log] the Rust shims did not build: {e}");
        return 2;
    }
    let c = work.join("build").join("check_log.c");
    let exe = work.join("build").join(format!("check_log_bin{}", std::env::consts::EXE_SUFFIX));
    let (c_s, exe_s) = (c.to_string_lossy().into_owned(), exe.to_string_lossy().into_owned());
    if !crate::executable_is_current(&c_s, &exe_s, &native) {
        match crate::compile_program_c(&c_s, &exe_s, &native) {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                println!("[check-log] gcc failed on `{c_s}`:");
                quote(&String::from_utf8_lossy(&out.stderr), 20);
                return 2;
            }
            Err(e) => {
                println!("[check-log] gcc could not be started: {e}");
                return 2;
            }
        }
    }
    let log = match fs::File::open(&opts.log) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[ERROR] gardelc check-log: cannot read `{}`: {e}", opts.log.display());
            return 2;
        }
    };
    let out = match Command::new(&exe).stdin(log).output() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("[ERROR] gardelc check-log: the check could not start: {e}");
            return 2;
        }
    };
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match out.status.code() {
        Some(0) => {
            println!("[check-log] {property} holds over `{}`", opts.log.display());
            0
        }
        Some(1) => {
            println!("[check-log] {property} FAILS over `{}`", opts.log.display());
            1
        }
        _ => {
            println!("[check-log] `{}`: {said}", opts.log.display());
            quote(&String::from_utf8_lossy(&out.stderr), 20);
            2
        }
    }
}

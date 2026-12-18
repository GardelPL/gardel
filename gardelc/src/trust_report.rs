//! `gardelc --trust-report` (Phase G, task G.7, §11.7): the code a package's proofs take on
//! trust. The verifier cannot see inside a foreign routine, so the report lists, for the
//! package and each of its dependencies, every `foreign` routine with its C symbol and its
//! kind (a pure one is trusted to be deterministic, total and stateless), every `trusted`
//! `ensure` clause (assumed by callers and never checked), and the `[native]` C files and
//! libraries the build links. It lists too the routines a package exports to C (G.9), with
//! each `trusted` `require` clause, which is the C caller's duty and is not checked.
//! `gardelc doc` puts the same list on the package's front page.
//!
//! The report reads the sources and does not verify them: it says what is declared, so it
//! is cheap to run on a package before trusting it.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::{Parser, RoutineDecl};

/// One `foreign` routine.
pub(crate) struct ForeignEntry {
    pub module: String,
    pub signature: String,
    pub symbol: String,
    /// `IO[A]`: an effect, trusted to return; otherwise pure, trusted to be a function.
    pub effectful: bool,
    /// The file, relative to its package, and the line of the `foreign` clause.
    pub file: String,
    pub line: usize,
    /// Each `trusted` clause: its label and its text.
    pub trusted: Vec<(String, String)>,
}

/// One routine exported to C (§11.7, Export; G.9).
pub(crate) struct ExportEntry {
    pub module: String,
    pub signature: String,
    pub symbol: String,
    /// The file, relative to its package, and the line of the `export` clause.
    pub file: String,
    pub line: usize,
    /// Each `trusted` `require` clause: its label and its text.
    pub trusted: Vec<(String, String)>,
}

/// What one package of the build takes on trust.
pub(crate) struct PackageTrust {
    pub name: String,
    pub version: String,
    pub c_files: Vec<String>,
    pub link: Vec<String>,
    /// Native services declared in `[native.services]`: `(service_name, c_symbol, line)`.
    pub services: Vec<(String, String, usize)>,
    /// Rust shim crates in `[native].rust` (G.4): `(directory, crate name)`.
    pub rust: Vec<(String, String)>,
    /// Handle types (G.6): `(module, release symbol, file, line)`.
    pub handles: Vec<(String, String, String, usize)>,
    pub routines: Vec<ForeignEntry>,
    pub exports: Vec<ExportEntry>,
}

/// The crates the build's Rust shims depend on, from crates.io, as the last build's
/// `build/rust/Cargo.lock` gives them: `None` when there is no lock yet.
pub(crate) type RustDependencies = Option<Vec<(String, String)>>;

impl PackageTrust {
    fn is_empty(&self) -> bool {
        self.c_files.is_empty()
            && self.link.is_empty()
            && self.services.is_empty()
            && self.rust.is_empty()
            && self.handles.is_empty()
            && self.routines.is_empty()
            && self.exports.is_empty()
    }
}

/// The trust of the package in `dir` and of its dependencies, dependencies first and the
/// package last, as they are built.
pub(crate) fn collect(dir: &Path) -> Result<Vec<PackageTrust>, String> {
    let packages = crate::manifest::load_packages(dir).map_err(|e| e.message)?;
    let mut out = Vec::new();
    for p in packages {
        let files = crate::package_files(&p.manifest, &p.src_dir).map_err(|e| e.message)?;
        let root = fs::canonicalize(&p.dir).unwrap_or_else(|_| p.dir.clone());
        let mut routines = Vec::new();
        let mut exports = Vec::new();
        let mut handles = Vec::new();
        for file in &files {
            let text = fs::read_to_string(file).map_err(|e| format!("cannot read `{file}`: {e}"))?;
            let shown = fs::canonicalize(file)
                .ok()
                .and_then(|f| f.strip_prefix(&root).ok().map(Path::to_path_buf))
                .map_or_else(|| file.clone(), |f| f.to_string_lossy().replace('\\', "/"));
            let (tokens, lines) = crate::tokenize_with_lines(&text).map_err(|e| format!("{file}: {e}"))?;
            let ast = Parser::new_with_lines(tokens, lines).parse_file().map_err(|e| format!("{file}: {e}"))?;
            for m in &ast.modules {
                if let Some(h) = &m.foreign_handle {
                    handles.push((m.name.clone(), h.symbol.clone(), shown.clone(), h.span));
                }
                for (_, r) in &m.feature_routines {
                    if let Some(entry) = foreign_entry(&m.name, r, &shown) {
                        routines.push(entry);
                    }
                    if let Some(entry) = export_entry(&m.name, r, &shown) {
                        exports.push(entry);
                    }
                }
            }
        }
        out.push(PackageTrust {
            name: p.manifest.project.name.clone(),
            version: p.manifest.project.version.clone(),
            c_files: p.manifest.native.c.iter().map(|(c, _)| c.clone()).collect(),
            link: p.manifest.native.link.clone(),
            services: p.manifest.native.services.clone(),
            rust: p
                .manifest
                .native
                .rust
                .iter()
                .map(|(d, _)| {
                    let name = crate::rust_build::package_name(&p.dir.join(d)).unwrap_or_else(|_| "?".to_string());
                    (d.clone(), name)
                })
                .collect(),
            handles,
            routines,
            exports,
        });
    }
    Ok(out)
}

/// The crates.io crates of `dir/build/rust/Cargo.lock` (the shims, `gardel-ffi` and the
/// generated crate are path crates, with no `source`, and are left out).
pub(crate) fn rust_dependencies(dir: &Path, ps: &[PackageTrust]) -> RustDependencies {
    if ps.iter().all(|p| p.rust.is_empty()) {
        return Some(Vec::new());
    }
    let lock = fs::read_to_string(dir.join("build/rust/Cargo.lock")).ok()?;
    let mut out = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let field = |key: &str| {
            block.lines().find_map(|l| {
                let (k, v) = l.split_once('=')?;
                (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
            })
        };
        if let (Some(name), Some(version), Some(_)) = (field("name"), field("version"), field("source")) {
            out.push((name, version));
        }
    }
    Some(out)
}

fn dependencies_line(deps: &RustDependencies) -> Option<String> {
    match deps {
        Some(d) if d.is_empty() => None,
        Some(d) => {
            let list: Vec<String> = d.iter().map(|(n, v)| format!("{n} {v}")).collect();
            Some(format!(
                "Rust dependencies, from crates.io (build/rust/Cargo.lock): {}: {}.",
                plural(d.len(), "crate", "crates"),
                list.join(", ")
            ))
        }
        None => Some(
            "Rust dependencies: not resolved yet; a build writes them to build/rust/Cargo.lock.".to_string(),
        ),
    }
}

fn export_entry(module: &str, r: &RoutineDecl, file: &str) -> Option<ExportEntry> {
    let x = r.export.as_ref()?;
    let trusted = r
        .requires
        .iter()
        .filter(|(label, _)| r.trusted_requires.contains(label))
        .map(|(label, e)| (label.clone(), crate::format_gardel_expr(e)))
        .collect();
    Some(ExportEntry {
        module: module.to_string(),
        signature: crate::c_export::signature(r),
        symbol: x.symbol.clone(),
        file: file.to_string(),
        line: x.span,
        trusted,
    })
}

fn foreign_entry(module: &str, r: &RoutineDecl, file: &str) -> Option<ForeignEntry> {
    let f = r.foreign.as_ref()?;
    let signature = crate::c_export::signature(r);
    let trusted = r
        .ensures
        .iter()
        .filter(|(label, _)| r.trusted.contains(label))
        .map(|(label, e)| (label.clone(), crate::format_gardel_expr(e)))
        .collect();
    Some(ForeignEntry {
        module: module.to_string(),
        signature,
        symbol: f.symbol.clone(),
        effectful: r.ret_type.trim_start().starts_with("IO["),
        file: file.to_string(),
        line: f.span,
        trusted,
    })
}

fn kind(e: &ForeignEntry) -> &'static str {
    if e.effectful {
        "effectful"
    } else {
        "pure"
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// One line that counts what the build takes on trust.
fn totals(ps: &[PackageTrust]) -> String {
    let routines: Vec<&ForeignEntry> = ps.iter().flat_map(|p| &p.routines).collect();
    let pure = routines.iter().filter(|e| !e.effectful).count();
    let services: usize = ps.iter().map(|p| p.services.len()).sum();
    let exports: Vec<&ExportEntry> = ps.iter().flat_map(|p| &p.exports).collect();
    let trusted: usize = routines.iter().map(|e| e.trusted.len()).sum::<usize>()
        + exports.iter().map(|e| e.trusted.len()).sum::<usize>();
    let c: usize = ps.iter().map(|p| p.c_files.len()).sum();
    let link: usize = ps.iter().map(|p| p.link.len()).sum();
    let rust: usize = ps.iter().map(|p| p.rust.len()).sum();
    let handles: usize = ps.iter().map(|p| p.handles.len()).sum();
    let with = ps.iter().filter(|p| !p.is_empty()).count();
    // Rust crates are counted only where there are some, so the line of a C-only build stays.
    let rust = if rust == 0 { String::new() } else { format!(", {}", plural(rust, "Rust crate", "Rust crates")) };
    let handles = if handles == 0 { String::new() } else { format!(", {}", plural(handles, "handle type", "handle types")) };
    let exports = if exports.is_empty() {
        String::new()
    } else {
        format!(", {}", plural(exports.len(), "export to C", "exports to C"))
    };
    format!(
        "{} ({pure} pure, {} effectful){handles}{exports}, {}, {}, {}{rust}, {}, in {with} of {}.",
        plural(routines.len(), "foreign routine", "foreign routines"),
        routines.len() - pure,
        plural(services, "native service", "native services"),
        plural(trusted, "trusted clause", "trusted clauses"),
        plural(c, "C file", "C files"),
        plural(link, "library", "libraries"),
        plural(ps.len(), "package", "packages"),
    )
}

/// The report as text, for `gardelc --trust-report`.
pub(crate) fn text(ps: &[PackageTrust], deps: &RustDependencies) -> String {
    let mut s = String::new();
    let root = ps.last().map_or_else(String::new, |p| format!(" {} {}", p.name, p.version));
    let _ = writeln!(s, "Trust report for{root}: the code its proofs take on trust (§11.7).");
    if ps.iter().all(PackageTrust::is_empty) {
        let _ = writeln!(s, "\nNone: neither the package nor its dependencies have foreign code.");
    }
    for p in ps.iter().filter(|p| !p.is_empty()) {
        let _ = writeln!(s, "\n{} {}", p.name, p.version);
        if !p.c_files.is_empty() {
            let _ = writeln!(s, "  C files: {}", p.c_files.join(", "));
        }
        if !p.rust.is_empty() {
            let crates: Vec<String> = p.rust.iter().map(|(d, n)| format!("{d} ({n})")).collect();
            let _ = writeln!(s, "  Rust crates: {}", crates.join(", "));
        }
        if !p.link.is_empty() {
            let _ = writeln!(s, "  libraries: {}", p.link.join(", "));
        }
        for (name, sym, line) in &p.services {
            let _ = writeln!(s, "  service {name}  \"{sym}\"  Gardel.toml:{line}");
        }
        for (module, sym, file, line) in &p.handles {
            let _ = writeln!(s, "  handle {module}  release \"{sym}\"  {file}:{line}");
        }
        for e in &p.routines {
            let _ = writeln!(
                s,
                "  {}.{}  {}  \"{}\"  {}:{}",
                e.module,
                e.signature,
                kind(e),
                e.symbol,
                e.file,
                e.line
            );
            for (label, clause) in &e.trusted {
                let _ = writeln!(s, "    trusted {label}: {clause}");
            }
        }
        for e in &p.exports {
            let _ = writeln!(s, "  export {}.{}  \"{}\"  {}:{}", e.module, e.signature, e.symbol, e.file, e.line);
            for (label, clause) in &e.trusted {
                let _ = writeln!(s, "    trusted require {label}: {clause}");
            }
        }
    }
    if let Some(line) = dependencies_line(deps) {
        let _ = writeln!(s, "\n{line}");
    }
    let _ = writeln!(s, "\n{}", totals(ps));
    s
}

/// The report as one JSON object, for `gardelc --trust-report --json-diagnostics`.
pub(crate) fn json(ps: &[PackageTrust], deps: &RustDependencies) -> String {
    let strs = |v: &[String]| crate::json_list(v.iter().map(|x| crate::json_str(x)));
    let packages = ps.iter().map(|p| {
        let routines = p.routines.iter().map(|e| {
            let trusted = e.trusted.iter().map(|(l, c)| {
                format!("{{\"label\": {}, \"clause\": {}}}", crate::json_str(l), crate::json_str(c))
            });
            format!(
                "{{\"module\": {}, \"signature\": {}, \"symbol\": {}, \"kind\": {}, \"file\": {}, \"line\": {}, \"trusted\": {}}}",
                crate::json_str(&e.module),
                crate::json_str(&e.signature),
                crate::json_str(&e.symbol),
                crate::json_str(kind(e)),
                crate::json_str(&e.file),
                e.line,
                crate::json_list(trusted)
            )
        });
        let services = p.services.iter().map(|(name, sym, line)| {
            format!(
                "{{\"name\": {}, \"symbol\": {}, \"line\": {line}}}",
                crate::json_str(name),
                crate::json_str(sym)
            )
        });
        let handles = p.handles.iter().map(|(module, sym, file, line)| {
            format!(
                "{{\"module\": {}, \"release\": {}, \"file\": {}, \"line\": {line}}}",
                crate::json_str(module),
                crate::json_str(sym),
                crate::json_str(file)
            )
        });
        let exports = p.exports.iter().map(|e| {
            let trusted = e.trusted.iter().map(|(l, c)| {
                format!("{{\"label\": {}, \"clause\": {}}}", crate::json_str(l), crate::json_str(c))
            });
            format!(
                "{{\"module\": {}, \"signature\": {}, \"symbol\": {}, \"file\": {}, \"line\": {}, \"trusted_requires\": {}}}",
                crate::json_str(&e.module),
                crate::json_str(&e.signature),
                crate::json_str(&e.symbol),
                crate::json_str(&e.file),
                e.line,
                crate::json_list(trusted)
            )
        });
        let rust = p.rust.iter().map(|(d, n)| {
            format!("{{\"path\": {}, \"crate\": {}}}", crate::json_str(d), crate::json_str(n))
        });
        format!(
            "{{\"name\": {}, \"version\": {}, \"c\": {}, \"link\": {}, \"services\": {}, \"rust\": {}, \"handles\": {}, \"foreign\": {}, \"exports\": {}}}",
            crate::json_str(&p.name),
            crate::json_str(&p.version),
            strs(&p.c_files),
            strs(&p.link),
            crate::json_list(services),
            crate::json_list(rust),
            crate::json_list(handles),
            crate::json_list(routines),
            crate::json_list(exports)
        )
    });
    let deps = match deps {
        Some(d) => crate::json_list(d.iter().map(|(n, v)| {
            format!("{{\"name\": {}, \"version\": {}}}", crate::json_str(n), crate::json_str(v))
        })),
        None => "null".to_string(),
    };
    format!("{{\"packages\": {}, \"rust_dependencies\": {deps}}}\n", crate::json_list(packages))
}

/// The section of `gardelc doc`'s front page.
pub(crate) fn markdown(ps: &[PackageTrust], deps: &RustDependencies) -> String {
    let mut s = String::from(
        "\n## Trusted code\n\nThe proofs cannot see inside foreign code (§11.7): they take on trust that each \
         pure routine is a deterministic, total function, that each effectful one returns, and each \
         `trusted` clause, which is never checked. `gardelc --trust-report` lists the same.\n\n",
    );
    if ps.iter().all(PackageTrust::is_empty) {
        s.push_str("None: neither the package nor its dependencies have foreign code.\n");
        return s;
    }
    for p in ps.iter().filter(|p| !p.is_empty()) {
        let _ = writeln!(s, "### {} {}\n", p.name, p.version);
        if !p.c_files.is_empty() {
            let files: Vec<String> = p.c_files.iter().map(|c| format!("`{c}`")).collect();
            let _ = writeln!(s, "- C files: {}", files.join(", "));
        }
        if !p.rust.is_empty() {
            let crates: Vec<String> = p.rust.iter().map(|(d, n)| format!("`{d}` (`{n}`)")).collect();
            let _ = writeln!(s, "- Rust crates: {}", crates.join(", "));
        }
        if !p.link.is_empty() {
            let libs: Vec<String> = p.link.iter().map(|l| format!("`{l}`")).collect();
            let _ = writeln!(s, "- Libraries: {}", libs.join(", "));
        }
        for (name, sym, line) in &p.services {
            let _ = writeln!(s, "- Native service `{name}`, C symbol `{sym}`, at `Gardel.toml:{line}`");
        }
        for (module, sym, file, line) in &p.handles {
            let _ = writeln!(s, "- Handle `{module}`, released by C symbol `{sym}`, at `{file}:{line}`");
        }
        for e in &p.routines {
            let _ = writeln!(
                s,
                "- `{}.{}`, {}, C symbol `{}`, at `{}:{}`",
                e.module,
                e.signature,
                kind(e),
                e.symbol,
                e.file,
                e.line
            );
            for (label, clause) in &e.trusted {
                let _ = writeln!(s, "  - trusted `{label}: {clause}`");
            }
        }
        for e in &p.exports {
            let _ = writeln!(
                s,
                "- `{}.{}`, exported to C as `{}`, at `{}:{}`",
                e.module, e.signature, e.symbol, e.file, e.line
            );
            for (label, clause) in &e.trusted {
                let _ = writeln!(s, "  - trusted `require {label}: {clause}`, the C caller's duty");
            }
        }
        s.push('\n');
    }
    if let Some(line) = dependencies_line(deps) {
        let _ = writeln!(s, "{line}\n");
    }
    let _ = writeln!(s, "{}", totals(ps));
    s
}

/// Runs `gardelc --trust-report [DIR | --project DIR] [--json-diagnostics]`: 0 when the
/// report is printed, 1 when the package cannot be read, 2 for a wrong command line.
pub(crate) fn run(args: &[String]) -> i32 {
    let mut dir = None;
    let mut json_out = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--trust-report" => {}
            "--json-diagnostics" => json_out = true,
            "--project" => match args.get(i + 1) {
                Some(d) if dir.is_none() => {
                    dir = Some(d.clone());
                    i += 1;
                }
                _ => return usage("`--project` needs one directory"),
            },
            s if s.starts_with("--") => return usage(&format!("`{s}` does not go with --trust-report")),
            s if dir.is_none() => dir = Some(s.to_string()),
            s => return usage(&format!("unexpected `{s}`")),
        }
        i += 1;
    }
    let dir = dir.unwrap_or_else(|| ".".to_string());
    match collect(Path::new(&dir)) {
        Ok(ps) => {
            let deps = rust_dependencies(Path::new(&dir), &ps);
            print!("{}", if json_out { json(&ps, &deps) } else { text(&ps, &deps) });
            0
        }
        Err(e) => {
            eprintln!("[ERROR] gardelc --trust-report: {e}");
            1
        }
    }
}

fn usage(msg: &str) -> i32 {
    eprintln!("[ERROR] gardelc --trust-report: {msg}");
    eprintln!("Usage: gardelc --trust-report [DIR | --project <DIR>] [--json-diagnostics]");
    2
}

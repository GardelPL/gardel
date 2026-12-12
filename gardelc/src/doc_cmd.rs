//! `gardelc doc` (Task H.18): a Markdown page for each module and concept of a package, and a
//! front page that lists them, the `assume`s the package's proofs rest on, and the foreign
//! code they take on trust (Task G.7, `trust_report.rs`).
//!
//! A module's page is what a client sees of it: its contract-only interface (Task E.2), with
//! the signature, `require` and `ensure` of each routine it exports, its laws and its
//! invariant. Private routines and the clauses that mention hidden names are left out, as a
//! client does not see them, and so are bodies. Each module, routine and law has the comment
//! written on the lines just above it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{ConceptDecl, Expr, LawDecl, ModuleDecl, ModuleKind, Parser, ReprKind, RoutineDecl, Visibility};

fn usage(msg: &str) -> i32 {
    eprintln!("[ERROR] gardelc doc: {msg}");
    eprintln!("Usage: gardelc doc [DIR] [--out <DIR>]");
    eprintln!("  DIR is the package (default `.`); the pages go to DIR/build/doc, or to --out");
    2
}

/// The routines of a section, each with whom it is exported to.
type Routines = Vec<(Visibility, RoutineDecl)>;

/// One page: the module or concept, the first sentence of its comment, and its text.
struct Page {
    name: String,
    summary: String,
    text: String,
}

/// Runs `gardelc doc` and returns its exit status: 0 when the pages are written, 1 when the
/// package cannot be read, and 2 for a wrong command line.
pub(crate) fn run(args: &[String]) -> i32 {
    let mut package = None;
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => match args.get(i + 1) {
                Some(d) => {
                    out = Some(PathBuf::from(d));
                    i += 1;
                }
                None => return usage("`--out` needs a directory"),
            },
            s if s.starts_with("--") => return usage(&format!("unknown flag `{s}`")),
            s if package.is_none() => package = Some(PathBuf::from(s)),
            s => return usage(&format!("unexpected `{s}`")),
        }
        i += 1;
    }
    let package = package.unwrap_or_else(|| PathBuf::from("."));
    let out = out.unwrap_or_else(|| package.join("build").join("doc"));
    match document(&package, &out) {
        Ok(n) => {
            println!("{n} pages written to {}", out.display());
            0
        }
        Err(e) => {
            eprintln!("[ERROR] gardelc doc: {e}");
            1
        }
    }
}

/// Writes the pages of the package in `package` to `out` and returns how many there are,
/// with the front page.
fn document(package: &Path, out: &Path) -> Result<usize, String> {
    let packages = crate::resolve_package_inputs(package).map_err(|e| e.message)?;
    let (manifest, files) = packages.last().ok_or("the package has no sources")?;
    let root = fs::canonicalize(package).map_err(|e| format!("cannot read `{}`: {e}", package.display()))?;
    let mut pages = Vec::new();
    let mut assumes = Vec::new();
    for file in files {
        let text = fs::read_to_string(file).map_err(|e| format!("cannot read `{file}`: {e}"))?;
        let shown = fs::canonicalize(file)
            .ok()
            .and_then(|p| p.strip_prefix(&root).ok().map(Path::to_path_buf))
            .map_or_else(|| file.clone(), |p| p.to_string_lossy().replace('\\', "/"));
        let tokens = crate::tokenize(&text).map_err(|e| format!("{file}: {e}"))?;
        let ast = Parser::new(tokens).parse_file().map_err(|e| format!("{file}: {e}"))?;
        let lines: Vec<&str> = text.lines().collect();
        for c in &ast.concepts {
            pages.push(concept_page(c, &lines, &shown));
        }
        for m in &ast.modules {
            for d in crate::assume_diagnostics(m, &text, file, false, true) {
                let line = d.span.as_ref().map_or(0, |s| s.line);
                assumes.push(format!("- `{}.{}`, `{}`, at `{shown}:{line}`", m.name, d.routine, d.tag));
            }
            if !m.kind.is_entry_point() {
                pages.push(module_page(m, &lines, &text, &shown));
            }
        }
    }
    pages.sort_by(|a, b| a.name.cmp(&b.name));
    fs::create_dir_all(out).map_err(|e| format!("cannot create `{}`: {e}", out.display()))?;
    let mut front = format!("# {} {}\n\n", manifest.project.name, manifest.project.version);
    front.push_str("What a client of the package sees: each module's routines with their contracts, and its laws.\n\n## Modules\n\n");
    for p in &pages {
        let _ = writeln!(front, "- [{0}]({0}.md){1}", p.name, if p.summary.is_empty() { String::new() } else { format!(": {}", p.summary) });
    }
    front.push_str("\n## Assumptions\n\nThe proofs of the package take these `assume`s as true, without proof.\n\n");
    if assumes.is_empty() {
        front.push_str("None.\n");
    } else {
        for a in &assumes {
            front.push_str(a);
            front.push('\n');
        }
    }
    let trust = crate::trust_report::collect(package)?;
    let deps = crate::trust_report::rust_dependencies(package, &trust);
    front.push_str(&crate::trust_report::markdown(&trust, &deps));
    write(&out.join("index.md"), &front)?;
    for p in &pages {
        write(&out.join(format!("{}.md", p.name)), &p.text)?;
    }
    Ok(pages.len() + 1)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("cannot write `{}`: {e}", path.display()))
}

/// The comment on the lines just above line `line` (1-based), without its `--`.
fn comment_above(lines: &[&str], line: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut i = line.saturating_sub(1);
    while i > 0 {
        let t = lines[i - 1].trim();
        let Some(c) = t.strip_prefix("--") else { break };
        found.push(c.strip_prefix(' ').unwrap_or(c).to_string());
        i -= 1;
    }
    found.reverse();
    found
}

/// The comment as a paragraph, and its first sentence for a list.
fn prose(comment: &[String]) -> (String, String) {
    let text = comment.join("\n");
    let joined = comment.join(" ");
    let first = joined.split_once(". ").map_or(joined.as_str(), |(s, _)| s).trim_end_matches('.');
    (text, if first.is_empty() { String::new() } else { format!("{first}.") })
}

/// The 1-based line on which `keyword name` starts, as a module or concept is declared.
fn header_line(lines: &[&str], keyword: &str, name: &str) -> usize {
    let head = format!("{keyword} {name}");
    lines
        .iter()
        .position(|l| {
            l.strip_prefix(&head).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        })
        .map_or(0, |i| i + 1)
}

fn signature(name: &str, type_params: &[String], params: &[(String, String)], ret: Option<&str>) -> String {
    let mut s = name.to_string();
    if !type_params.is_empty() {
        let _ = write!(s, "[{}]", type_params.join(", "));
    }
    if !params.is_empty() {
        let ps: Vec<String> = params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
        let _ = write!(s, "({})", ps.join(", "));
    }
    if let Some(r) = ret {
        let _ = write!(s, ": {r}");
    }
    s
}

fn clauses(out: &mut String, keyword: &str, clauses: &[(String, Expr)]) {
    if clauses.is_empty() {
        return;
    }
    let _ = writeln!(out, "{keyword}");
    for (tag, e) in clauses {
        let _ = writeln!(out, "  {tag}: {}", crate::format_gardel_expr(e));
    }
}

/// The section of a page for one routine or law: its heading, comment and contract.
fn entry(page: &mut String, heading: &str, vis: Option<&Visibility>, comment: &[String], contract: &str) {
    let to = match vis {
        Some(v) if *v != Visibility::Any => format!(" (to `{v}`)"),
        _ => String::new(),
    };
    let _ = writeln!(page, "### `{heading}`{to}\n");
    let (text, _) = prose(comment);
    if !text.is_empty() {
        let _ = writeln!(page, "{text}\n");
    }
    if !contract.is_empty() {
        let _ = writeln!(page, "```\n{contract}```\n");
    }
}

fn routine_contract(r: &RoutineDecl) -> String {
    let mut c = String::new();
    clauses(&mut c, "require", &r.requires);
    // A foreign routine's body is C, taken on trust (§11.7), and so is a `trusted` clause.
    if let Some(f) = &r.foreign {
        let _ = writeln!(c, "foreign \"{}\" \"{}\"", f.abi, f.symbol);
    }
    if !r.ensures.is_empty() {
        c.push_str("ensure\n");
        for (tag, e) in &r.ensures {
            let trusted = if r.trusted.contains(tag) { "trusted " } else { "" };
            let _ = writeln!(c, "  {trusted}{tag}: {}", crate::format_gardel_expr(e));
        }
    }
    c
}

fn law_contract(l: &LawDecl) -> String {
    let mut c = String::new();
    clauses(&mut c, "require", &l.requires);
    if !l.triggers.is_empty() {
        let ts: Vec<String> = l.triggers.iter().map(crate::format_gardel_expr).collect();
        let _ = writeln!(c, "trigger {}", ts.join(", "));
    }
    clauses(&mut c, "ensure", &l.ensures);
    c
}

fn module_page(raw: &ModuleDecl, lines: &[&str], text: &str, file: &str) -> Page {
    let m = crate::contract_only_module(raw);
    let keyword = if m.kind == ModuleKind::Functions { "functions" } else { "module" };
    let header = header_line(lines, keyword, &m.name);
    let found = crate::declaration_lines(text, header);
    let comment_of = |section: &'static str, name: &str| {
        found.get(&(section, name.to_string())).map_or_else(Vec::new, |&l| comment_above(lines, l))
    };
    let (intro, summary) = prose(&comment_above(lines, header));
    let mut head = format!("{keyword} {}", m.name);
    if !m.type_params.is_empty() {
        let tps: Vec<String> = m
            .type_params
            .iter()
            .map(|t| m.declared_bounds.get(t).map_or_else(|| t.clone(), |b| format!("{t}: {b}")))
            .collect();
        let _ = write!(head, "[{}]", tps.join(", "));
    }
    if let Some(s) = &m.satisfies {
        let _ = write!(head, " satisfies {}", s.concepts.join(", "));
        if !s.where_constraints.is_empty() {
            let ws: Vec<String> = s.where_constraints.iter().map(|(t, c)| format!("{t} satisfies {c}")).collect();
            let _ = write!(head, " where {}", ws.join(", "));
        }
    }
    let mut page = format!("# {}\n\n`{head}`, in `{file}`\n\n", m.name);
    if !intro.is_empty() {
        let _ = writeln!(page, "{intro}\n");
    }
    if m.kind == ModuleKind::Module && m.repr_vis != Visibility::None {
        let _ = writeln!(page, "## Representation\n");
        let mut r = String::new();
        match &m.repr {
            ReprKind::Sum(vs) => {
                for v in vs {
                    if v.fields.is_empty() {
                        let _ = writeln!(r, "| {}", v.name);
                    } else {
                        let fs: Vec<String> = v.fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                        let _ = writeln!(r, "| {}({})", v.name, fs.join(", "));
                    }
                }
            }
            ReprKind::Product(fs) => {
                for (n, t) in fs {
                    let _ = writeln!(r, "{n}: {t}");
                }
            }
        }
        let to = if m.repr_vis == Visibility::Any { String::new() } else { format!(" Shown to `{}`.", m.repr_vis) };
        let _ = writeln!(page, "```\n{r}```\n{to}");
    }
    let sections: [(&str, &'static str, &Routines); 3] = [
        ("Creation", "create", &m.create_routines),
        ("Features", "feature", &m.feature_routines),
        ("Specification", "specify", &m.specify_routines),
    ];
    for (title, section, routines) in sections {
        if routines.is_empty() {
            continue;
        }
        let _ = writeln!(page, "## {title}\n");
        for (vis, r) in routines {
            let heading = signature(&r.name, &r.type_params, &r.params, Some(&r.ret_type));
            entry(&mut page, &heading, Some(vis), &comment_of(section, &r.name), &routine_contract(r));
        }
    }
    if !m.specify_laws.is_empty() {
        let _ = writeln!(page, "## Laws\n");
        for (vis, l) in &m.specify_laws {
            let heading = format!("law {}", signature(&l.name, &l.type_params, &l.params, None));
            entry(&mut page, &heading, Some(vis), &comment_of("law", &l.name), &law_contract(l));
        }
    }
    if !m.invariants.is_empty() {
        let mut c = String::new();
        clauses(&mut c, "invariant", &m.invariants);
        let _ = writeln!(page, "## Invariant\n\n```\n{c}```\n");
    }
    Page { name: m.name.clone(), summary, text: page }
}

fn concept_page(c: &ConceptDecl, lines: &[&str], file: &str) -> Page {
    let header = header_line(lines, "concept", &c.name);
    // A member is a line at the depth of the first one after the header that starts with its name.
    let member_line = |name: &str| -> usize {
        lines
            .iter()
            .enumerate()
            .skip(header)
            .find(|(_, l)| {
                let t = l.trim_start().strip_prefix("law ").unwrap_or_else(|| l.trim_start());
                t.strip_prefix(name).is_some_and(|rest| rest.starts_with(['(', ':', '[']) || rest.is_empty())
            })
            .map_or(0, |(i, _)| i + 1)
    };
    let (intro, summary) = prose(&comment_above(lines, header));
    let mut head = format!("concept {}", c.name);
    if !c.type_params.is_empty() {
        let tps: Vec<String> = c
            .type_params
            .iter()
            .map(|(t, b)| b.as_ref().map_or_else(|| t.clone(), |b| format!("{t}: {b}")))
            .collect();
        let _ = write!(head, "[{}]", tps.join(", "));
    }
    if !c.refines.is_empty() {
        let _ = write!(head, " refines {}", c.refines.join(", "));
    }
    let mut page = format!("# {}\n\n`{head}`, in `{file}`\n\n", c.name);
    if !intro.is_empty() {
        let _ = writeln!(page, "{intro}\n");
    }
    if !c.signatures.is_empty() || !c.default_routines.is_empty() {
        let _ = writeln!(page, "## Routines\n");
        for s in &c.signatures {
            let heading = signature(&s.name, &[], &s.params, Some(&s.ret_type));
            entry(&mut page, &heading, None, &comment_above(lines, member_line(&s.name)), "");
        }
        for r in &c.default_routines {
            let heading = signature(&r.name, &r.type_params, &r.params, Some(&r.ret_type));
            entry(&mut page, &heading, None, &comment_above(lines, member_line(&r.name)), &routine_contract(r));
        }
    }
    if !c.laws.is_empty() {
        let _ = writeln!(page, "## Laws\n");
        for l in &c.laws {
            let heading = format!("law {}", signature(&l.name, &l.type_params, &l.params, None));
            entry(&mut page, &heading, None, &comment_above(lines, member_line(&l.name)), &law_contract(l));
        }
    }
    Page { name: c.name.clone(), summary, text: page }
}

// Copyright 2026 The Gardel Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

//! Manifest (`Gardel.toml`) parser and project model for Phase E (Task E.1).
//!
//! Implements the strict TOML 1.0 subset specified in Roadmap Decision 10:
//! - Tables, quoted and bare keys, basic strings, inline tables of strings, and comments.
//! - Validates package names according to Decision 11 (lowercase, digits, `-`, `.`,
//!   segments starting with a lowercase letter, no reserved `gardel` / `GARDEL` identity).
//! - Dependency-free, deterministic (`BTreeMap`) implementation reporting 1-based line
//!   numbers for any syntax error, duplicate key/table, bad escape, or construct outside
//!   the subset.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Parsed `Gardel.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The `[project]` section.
    pub project: ProjectSection,
    /// The `[dependencies]` section, in source order.
    pub dependencies: Vec<Dependency>,
    /// The optional `[native]` section (Phase G, §11.7).
    pub native: NativeSection,
}

/// The optional `[native]` and `[native.services]` tables in `Gardel.toml` (Phase G, §11.6–§11.7).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeSection {
    /// C source files relative to the manifest directory, with 1-based line numbers.
    pub c: Vec<(String, usize)>,
    /// System libraries passed as `-l<name>`.
    pub link: Vec<String>,
    /// Rust shim crate directories relative to the manifest, with 1-based line numbers (G.4).
    pub rust: Vec<(String, usize)>,
    /// Native services declared in `[native.services]`: `(service_name, c_symbol, line)`.
    pub services: Vec<(String, String, usize)>,
}

/// One entry of `[dependencies]`: `"acme.json" = { path = "../json", as = "J" }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// The package's full name, which is its identity (Decision 8).
    pub name: String,
    /// How this manifest spells the package. It belongs to this manifest, and never reaches
    /// a symbol (Decision 11).
    pub alias: String,
    /// Directory of the package, relative to this manifest.
    pub path: String,
    /// 1-based line of the entry in `Gardel.toml`.
    pub line: usize,
}

/// The `[project]` table in `Gardel.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSection {
    /// Package name (e.g. `"echo-server"`, `"acme.json"`).
    pub name: String,
    /// Package version string (e.g. `"0.1.0"`).
    pub version: String,
}

/// An error encountered while parsing or validating a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    /// 1-based line number in `Gardel.toml`.
    pub line: usize,
    /// Human-readable diagnostic description.
    pub message: String,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line.max(1), self.message)
    }
}

impl std::error::Error for ManifestError {}

/// Derives the default alias from a package name (Decision 11).
///
/// Aliases are uppercase, defaulting to the last `.`-separated segment of the
/// package name with hyphens replaced by underscores.
/// Examples:
/// - `acme.json` -> `JSON`
/// - `acme.http-client` -> `HTTP_CLIENT`
/// - `echo-server` -> `ECHO_SERVER`
pub fn default_alias_for_package(pkg_name: &str) -> String {
    let last_seg = pkg_name.rsplit('.').next().unwrap_or(pkg_name);
    last_seg.to_ascii_uppercase().replace('-', "_")
}

/// Validates a package name against Decision 8 & Decision 11 rules:
/// - Only lowercase ASCII letters, digits, `-`, and `.`.
/// - Cannot be empty.
/// - Segments separated by `.` cannot be empty.
/// - Each segment must start with a lowercase ASCII letter (`a..=z`) and cannot end with `-`.
/// - Package name cannot start with `gardel.` or derive the alias `GARDEL` (reserved for Standard Prelude).
///
/// # Errors
///
/// Returns a descriptive `Err(String)` if `name` violates any package naming rule.
pub fn validate_package_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("package name cannot be empty".to_string());
    }
    for c in name.chars() {
        if !c.is_ascii_lowercase() && !c.is_ascii_digit() && c != '-' && c != '.' {
            return Err(format!(
                "invalid package name '{name}': package names may only contain lowercase letters, digits, '-' and '.'"
            ));
        }
    }
    let segments: Vec<&str> = name.split('.').collect();
    for seg in &segments {
        let Some(first) = seg.chars().next() else {
            return Err(format!(
                "invalid package name '{name}': segments separated by '.' cannot be empty"
            ));
        };
        if !first.is_ascii_lowercase() {
            return Err(format!(
                "invalid package name '{name}': segment '{seg}' must start with a lowercase letter"
            ));
        }
        if seg.ends_with('-') {
            return Err(format!(
                "invalid package name '{name}': segment '{seg}' cannot end with '-'"
            ));
        }
    }
    let alias = default_alias_for_package(name);
    if alias == "GARDEL" || segments[0] == "gardel" {
        return Err(format!(
            "invalid package name '{name}': 'gardel' and alias 'GARDEL' are reserved for the Standard Prelude"
        ));
    }
    Ok(())
}

/// Validates a dependency alias against Decision 11: an upper-case identifier, and not
/// `GARDEL`, which names the prelude.
///
/// # Errors
///
/// Returns a descriptive `Err(String)` if `alias` violates either rule.
pub fn validate_alias(alias: &str) -> Result<(), String> {
    let mut chars = alias.chars();
    let well_formed = chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !well_formed {
        return Err(format!(
            "invalid alias '{alias}': an alias uses upper-case letters, digits and '_', and starts with a letter"
        ));
    }
    if alias == "GARDEL" {
        return Err("invalid alias 'GARDEL': it is reserved for the Standard Prelude".to_string());
    }
    Ok(())
}

/// A value in the TOML subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TomlValue {
    /// A basic string literal `"..."`.
    String(String),
    /// An array of basic strings `["a", "b"]`.
    Array(Vec<String>),
    /// An inline table of strings `{ key = "val", ... }`.
    InlineTable(BTreeMap<String, String>),
}

/// A parsed TOML table and the 1-based line number of its `[header]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTable {
    /// 1-based line number of the table header.
    pub line: usize,
    /// Map from key name to `(line_number, TomlValue)`.
    pub entries: BTreeMap<String, (usize, TomlValue)>,
}

/// Error returned when resolving a manifest project directory (`Gardel.toml` + `src/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectResolutionError {
    pub rule: &'static str,
    pub tag: &'static str,
    pub path: String,
    pub line: usize,
    pub message: String,
}

/// Resolves a project directory (`Gardel.toml` + `src/` directory).
///
/// # Errors
///
/// Returns [`ProjectResolutionError`] if `Gardel.toml` is missing or invalid,
/// or if `src/` is missing.
pub fn resolve_manifest_project_dir(
    dir: &Path,
) -> Result<(Manifest, PathBuf), ProjectResolutionError> {
    let manifest_path = dir.join("Gardel.toml");
    let manifest_path_str = manifest_path.to_string_lossy().replace('\\', "/");
    if !manifest_path.is_file() {
        return Err(ProjectResolutionError {
            rule: "IO",
            tag: "io_error",
            path: manifest_path_str,
            line: 1,
            message: format!("Could not find manifest 'Gardel.toml' in '{}'", dir.display()),
        });
    }
    let manifest_src =
        std::fs::read_to_string(&manifest_path).map_err(|e| ProjectResolutionError {
            rule: "IO",
            tag: "io_error",
            path: manifest_path_str.clone(),
            line: 1,
            message: format!("Failed to read manifest '{manifest_path_str}': {e}"),
        })?;
    let manifest = parse_manifest(&manifest_src).map_err(|err| ProjectResolutionError {
        rule: "Manifest",
        tag: "manifest_error",
        path: manifest_path_str.clone(),
        line: err.line,
        message: format!("{manifest_path_str}:{}: {}", err.line, err.message),
    })?;
    let dir_canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    for (c_path, line) in &manifest.native.c {
        let rel = Path::new(c_path);
        if rel.is_absolute() {
            return Err(ProjectResolutionError {
                rule: "Manifest",
                tag: "manifest_error",
                path: manifest_path_str.clone(),
                line: *line,
                message: format!(
                    "{manifest_path_str}:{line}: native C file '{c_path}' must be relative to the package directory"
                ),
            });
        }
        let full = dir.join(rel);
        if !full.is_file() {
            return Err(ProjectResolutionError {
                rule: "Manifest",
                tag: "manifest_error",
                path: manifest_path_str.clone(),
                line: *line,
                message: format!(
                    "{manifest_path_str}:{line}: native C file '{c_path}' does not exist"
                ),
            });
        }
        let full_canon = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
        if !full_canon.starts_with(&dir_canon) {
            return Err(ProjectResolutionError {
                rule: "Manifest",
                tag: "manifest_error",
                path: manifest_path_str.clone(),
                line: *line,
                message: format!(
                    "{manifest_path_str}:{line}: native C file '{c_path}' escapes the package directory"
                ),
            });
        }
    }
    for (crate_path, line) in &manifest.native.rust {
        let fail = |what: &str| ProjectResolutionError {
            rule: "Manifest",
            tag: "manifest_error",
            path: manifest_path_str.clone(),
            line: *line,
            message: format!("{manifest_path_str}:{line}: Rust crate '{crate_path}' {what}"),
        };
        let full = dir.join(crate_path);
        if !full.is_dir() {
            return Err(fail("is not a directory"));
        }
        if !full.join("Cargo.toml").is_file() {
            return Err(fail("has no Cargo.toml"));
        }
        let full_canon = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
        if !full_canon.starts_with(&dir_canon) {
            return Err(fail("escapes the package directory"));
        }
    }
    let src_dir = dir.join("src");
    let src_dir_str = src_dir.to_string_lossy().replace('\\', "/");
    if !src_dir.is_dir() {
        return Err(ProjectResolutionError {
            rule: "IO",
            tag: "io_error",
            path: src_dir_str,
            line: 1,
            message: format!(
                "Project '{}' in '{}' is missing its 'src/' directory",
                manifest.project.name,
                dir.display()
            ),
        });
    }
    Ok((manifest, src_dir))
}

/// Parses a `Gardel.toml` source string into a `Manifest`.
///
/// # Errors
///
/// Returns a [`ManifestError`] with a 1-based line number if the TOML syntax is
/// outside the supported subset, a duplicate key or table is present, an unknown
/// table or key is used, or package metadata is invalid.
pub fn parse_manifest(src: &str) -> Result<Manifest, ManifestError> {
    let raw_tables = parse_toml_subset(src)?;

    // Sort tables by source line number so unknown-table diagnostics are deterministic.
    let mut tables_by_line: Vec<(&String, &RawTable)> = raw_tables.iter().collect();
    tables_by_line.sort_by_key(|(_, tbl)| tbl.line);

    for (tbl_name, tbl) in tables_by_line {
        if tbl_name != "project"
            && tbl_name != "dependencies"
            && tbl_name != "native"
            && tbl_name != "native.services"
        {
            return Err(ManifestError {
                line: tbl.line,
                message: format!("unknown table '[{tbl_name}]' in manifest"),
            });
        }
    }

    let Some(project_table) = raw_tables.get("project") else {
        return Err(ManifestError {
            line: 1,
            message: "missing required `[project]` table in manifest".to_string(),
        });
    };

    // Sort entries by line number for deterministic error reporting.
    let mut entries_by_line: Vec<(&String, &(usize, TomlValue))> =
        project_table.entries.iter().collect();
    entries_by_line.sort_by_key(|(_, (line, _))| *line);

    let mut name = None;
    let mut version = None;

    for (k, (line, val)) in entries_by_line {
        match k.as_str() {
            "name" => match val {
                TomlValue::String(s) => {
                    if let Err(e) = validate_package_name(s) {
                        return Err(ManifestError {
                            line: *line,
                            message: e,
                        });
                    }
                    name = Some(s.clone());
                }
                TomlValue::InlineTable(_) | TomlValue::Array(_) => {
                    return Err(ManifestError {
                        line: *line,
                        message: "key 'name' in `[project]` must be a string".to_string(),
                    });
                }
            },
            "version" => match val {
                TomlValue::String(s) => {
                    if s.trim().is_empty() {
                        return Err(ManifestError {
                            line: *line,
                            message: "key 'version' in `[project]` cannot be empty".to_string(),
                        });
                    }
                    version = Some(s.clone());
                }
                TomlValue::InlineTable(_) | TomlValue::Array(_) => {
                    return Err(ManifestError {
                        line: *line,
                        message: "key 'version' in `[project]` must be a string".to_string(),
                    });
                }
            },
            other => {
                return Err(ManifestError {
                    line: *line,
                    message: format!("unknown key '{other}' in `[project]` table"),
                });
            }
        }
    }

    let Some(name) = name else {
        return Err(ManifestError {
            line: project_table.line,
            message: "missing required key 'name' in `[project]`".to_string(),
        });
    };

    let Some(version) = version else {
        return Err(ManifestError {
            line: project_table.line,
            message: "missing required key 'version' in `[project]`".to_string(),
        });
    };

    let dependencies = match raw_tables.get("dependencies") {
        Some(table) => parse_dependencies(table)?,
        None => Vec::new(),
    };

    let mut native = match raw_tables.get("native") {
        Some(table) => parse_native(table)?,
        None => NativeSection::default(),
    };
    if let Some(table) = raw_tables.get("native.services") {
        native.services = parse_native_services(table)?;
    }

    Ok(Manifest {
        project: ProjectSection { name, version },
        dependencies,
        native,
    })
}

/// C keywords (C11 and C23), names the generated program defines, and C standard
/// library functions the runtime links, which a shim or native service may not redefine.
const RESERVED_C_NAMES: &[&str] = &[
    // C keywords
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double",
    "else", "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long",
    "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool",
    "true", "false", "nullptr", "alignas", "alignof", "constexpr", "static_assert",
    "thread_local", "typeof", "typeof_unqual",
    // the entry point
    "main",
    // C standard library functions the runtime uses
    "abort", "atexit", "calloc", "exit", "fclose", "fflush", "fopen", "fprintf",
    "fputs", "fread", "free", "fwrite", "getenv", "malloc", "memcmp", "memcpy",
    "memmove", "memset", "printf", "putchar", "puts", "qsort", "realloc", "snprintf",
    "sprintf", "strcmp", "strlen", "strncmp",
];

/// Why `sym` is reserved, if it is.
#[allow(dead_code, reason = "used by foreign.rs; manifest.rs is included standalone by tests/gtoml.rs")]
pub(crate) fn reserved_c_name(sym: &str) -> Option<&'static str> {
    if RESERVED_C_NAMES.contains(&sym) {
        return Some("is a C keyword, `main`, or a C library function the runtime uses");
    }
    if ["drop_", "dup_", "make_", "string_", "TAG_"]
        .iter()
        .any(|p| sym.starts_with(p))
        || sym.contains("__")
    {
        return Some(
            "starts with `drop_`, `dup_`, `make_`, `string_` or `TAG_`, or contains `__`, which the C backend uses for the names it generates",
        );
    }
    let b = sym.as_bytes();
    if b.len() >= 2 && b[0] == b'_' && (b[1] == b'_' || b[1].is_ascii_uppercase()) {
        return Some("starts with `__` or `_` and an uppercase letter, which C reserves");
    }
    None
}

/// Whether `sym` is a valid, non-reserved C identifier (`E0508` / `[native.services]`).
pub(crate) fn is_valid_c_symbol(sym: &str) -> bool {
    let mut chars = sym.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !sym.starts_with("gardel_") && reserved_c_name(sym).is_none()
}

/// Validates a native service name in `[native.services]` (`[A-Za-z_][A-Za-z0-9_-]*`).
pub(crate) fn validate_service_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err("native service name in `[native.services]` cannot be empty".to_string());
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(format!(
            "invalid native service name '{name}' in `[native.services]`: must match [A-Za-z_][A-Za-z0-9_-]*"
        ));
    }
    Ok(())
}

/// Reads `[native.services]`, validating each service name and its C symbol.
fn parse_native_services(table: &RawTable) -> Result<Vec<(String, String, usize)>, ManifestError> {
    let mut entries: Vec<(&String, &(usize, TomlValue))> = table.entries.iter().collect();
    entries.sort_by_key(|(_, (line, _))| *line);

    let mut out = Vec::new();
    let mut seen_syms: BTreeMap<String, String> = BTreeMap::new();
    for (service_name, (line, val)) in entries {
        let line = *line;
        if let Err(message) = validate_service_name(service_name) {
            return Err(ManifestError { line, message });
        }
        let TomlValue::String(sym) = val else {
            return Err(ManifestError {
                line,
                message: format!(
                    "native service '{service_name}' in `[native.services]` must map to a C symbol string"
                ),
            });
        };
        if !is_valid_c_symbol(sym) {
            return Err(ManifestError {
                line,
                message: format!(
                    "native service '{service_name}' in `[native.services]` has invalid or reserved C symbol '{sym}'"
                ),
            });
        }
        if let Some(prev_svc) = seen_syms.get(sym) {
            return Err(ManifestError {
                line,
                message: format!(
                    "C symbol '{sym}' is mapped by both native service '{prev_svc}' and '{service_name}' in `[native.services]`: each service must have a distinct C symbol so it runs on one thread"
                ),
            });
        }
        seen_syms.insert(sym.clone(), service_name.clone());
        out.push((service_name.clone(), sym.clone(), line));
    }
    Ok(out)
}

/// Validates a system library name in `[native].link` (`[A-Za-z0-9_+.-]+`).
pub(crate) fn validate_link_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '.' | '-'))
        || name.starts_with('-')
    {
        return Err(format!(
            "invalid link library name '{name}': must match [A-Za-z0-9_+.-]+ and not start with '-'"
        ));
    }
    Ok(())
}

/// Reads `[native]`, validating `c` (relative paths) and `link` (`[A-Za-z0-9_+.-]+`).
fn parse_native(table: &RawTable) -> Result<NativeSection, ManifestError> {
    let mut entries: Vec<(&String, &(usize, TomlValue))> = table.entries.iter().collect();
    entries.sort_by_key(|(_, (line, _))| *line);

    let mut native = NativeSection::default();
    for (k, (line, val)) in entries {
        let line = *line;
        match k.as_str() {
            "c" => {
                let TomlValue::Array(items) = val else {
                    return Err(ManifestError {
                        line,
                        message: "key 'c' in `[native]` must be an array of strings".to_string(),
                    });
                };
                for p in items {
                    if p.trim().is_empty() {
                        return Err(ManifestError {
                            line,
                            message: "native C file path in `[native].c` cannot be empty".to_string(),
                        });
                    }
                    if Path::new(p).is_absolute() {
                        return Err(ManifestError {
                            line,
                            message: format!(
                                "native C file path '{p}' in `[native].c` must be relative to the manifest"
                            ),
                        });
                    }
                    native.c.push((p.clone(), line));
                }
            }
            "rust" => {
                let TomlValue::Array(items) = val else {
                    return Err(ManifestError {
                        line,
                        message: "key 'rust' in `[native]` must be an array of strings".to_string(),
                    });
                };
                for p in items {
                    if p.trim().is_empty() {
                        return Err(ManifestError {
                            line,
                            message: "Rust crate path in `[native].rust` cannot be empty".to_string(),
                        });
                    }
                    if Path::new(p).is_absolute() {
                        return Err(ManifestError {
                            line,
                            message: format!(
                                "Rust crate path '{p}' in `[native].rust` must be relative to the manifest"
                            ),
                        });
                    }
                    if native.rust.iter().any(|(q, _)| q == p) {
                        return Err(ManifestError {
                            line,
                            message: format!("Rust crate path '{p}' is named twice in `[native].rust`"),
                        });
                    }
                    native.rust.push((p.clone(), line));
                }
            }
            "link" => {
                let TomlValue::Array(items) = val else {
                    return Err(ManifestError {
                        line,
                        message: "key 'link' in `[native]` must be an array of strings".to_string(),
                    });
                };
                for lib in items {
                    if let Err(e) = validate_link_name(lib) {
                        return Err(ManifestError { line, message: e });
                    }
                    native.link.push(lib.clone());
                }
            }
            other => {
                return Err(ManifestError {
                    line,
                    message: format!(
                        "unknown key '{other}' in `[native]` table (expected 'c', 'rust' or 'link')"
                    ),
                });
            }
        }
    }
    Ok(native)
}

/// Reads `[dependencies]`, applying the rules of Decision 11.
fn parse_dependencies(table: &RawTable) -> Result<Vec<Dependency>, ManifestError> {
    let mut entries: Vec<(&String, &(usize, TomlValue))> = table.entries.iter().collect();
    entries.sort_by_key(|(_, (line, _))| *line);

    let mut dependencies: Vec<Dependency> = Vec::new();
    for (name, (line, value)) in entries {
        let line = *line;
        let fail = |message: String| ManifestError { line, message };
        validate_package_name(name).map_err(fail)?;
        let TomlValue::InlineTable(fields) = value else {
            return Err(fail(format!(
                "dependency '{name}' must be an inline table such as {{ path = \"../{name}\" }}"
            )));
        };
        if let Some(other) = fields.keys().find(|k| k.as_str() != "path" && k.as_str() != "as") {
            return Err(fail(format!(
                "unknown key '{other}' in dependency '{name}': a dependency has 'path' and optionally 'as'"
            )));
        }
        let Some(path) = fields.get("path").filter(|p| !p.is_empty()) else {
            return Err(fail(format!("dependency '{name}' has no 'path'")));
        };
        let alias = fields.get("as").cloned().unwrap_or_else(|| default_alias_for_package(name));
        validate_alias(&alias).map_err(fail)?;
        if let Some(other) = dependencies.iter().find(|d| d.alias == alias) {
            return Err(fail(format!(
                "dependencies '{}' and '{name}' both have the alias '{alias}': give one of them another with `as`",
                other.name
            )));
        }
        dependencies.push(Dependency { name: name.clone(), alias, path: path.clone(), line });
    }
    Ok(dependencies)
}

/// A package of a build, with its manifest read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub src_dir: PathBuf,
}

/// Native C build inputs collected across a project and its dependencies (Phase G.3, §11.7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeBuildInputs {
    /// C shim source files, deduplicated in dependency order (dependencies first, root last).
    pub c_files: Vec<PathBuf>,
    /// System library names passed as `-l<name>`, deduplicated in dependency order.
    pub link_libs: Vec<String>,
    /// Include directories passed as `-I <dir>` (e.g. `build/` for `gardel_ffi.h`).
    pub include_dirs: Vec<PathBuf>,
    /// Manifest files (`Gardel.toml`) whose modification times trigger a rebuild.
    pub manifests: Vec<PathBuf>,
    /// Declared native services `(service_name, c_symbol)` in dependency order.
    pub services: Vec<(String, String)>,
    /// Rust shim crate directories, deduplicated in dependency order (G.4).
    pub rust_crates: Vec<PathBuf>,
    /// The static library built from `rust_crates`, once `rust_build::prepare` has run.
    pub rust_archive: Option<PathBuf>,
    /// The system libraries that library needs (`--print native-static-libs`), as `-l` names.
    pub rust_libs: Vec<String>,
}

/// Collects `[native]` C files, `-l` libraries, `Gardel.toml` paths, and `[native.services]`
/// from `packages` (which are already ordered dependencies-first, root-last).
pub fn collect_native_inputs(packages: &[Package]) -> NativeBuildInputs {
    let mut out = NativeBuildInputs::default();
    let mut seen_c: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut seen_lib: std::collections::HashSet<String> = std::collections::HashSet::new();
    for pkg in packages {
        let manifest_path = pkg.dir.join("Gardel.toml");
        if manifest_path.is_file() {
            out.manifests.push(manifest_path);
        }
        for (c_rel, _) in &pkg.manifest.native.c {
            let full = pkg.dir.join(c_rel);
            let key = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
            if seen_c.insert(key) {
                out.c_files.push(full);
            }
        }
        for (crate_rel, _) in &pkg.manifest.native.rust {
            let full = pkg.dir.join(crate_rel);
            let key = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
            if seen_c.insert(key) {
                out.rust_crates.push(full);
            }
        }
        for lib in &pkg.manifest.native.link {
            if seen_lib.insert(lib.clone()) {
                out.link_libs.push(lib.clone());
            }
        }
        for (svc, sym, _) in &pkg.manifest.native.services {
            out.services.push((svc.clone(), sym.clone()));
        }
    }
    out
}

/// An error about the entry on `line` of the manifest at `manifest_path`.
fn dependency_error(manifest_path: &str, line: usize, message: String) -> ProjectResolutionError {
    ProjectResolutionError {
        rule: "Manifest",
        tag: "manifest_error",
        path: manifest_path.to_string(),
        line,
        message: format!("{manifest_path}:{line}: {message}"),
    }
}

/// Every package of a build, dependencies before what depends on them and the root last.
/// A package appears once, however many others depend on it (Decision 5).
///
/// # Errors
///
/// Returns [`ProjectResolutionError`] for a manifest that cannot be read, a dependency that
/// is not the package it was declared as, a dependency cycle, or two packages of one name.
pub fn load_packages(root: &Path) -> Result<Vec<Package>, ProjectResolutionError> {
    let mut loader = PackageLoader { seen: BTreeMap::new(), active: Vec::new(), done: Vec::new() };
    let (manifest, src_dir) = resolve_manifest_project_dir(root)?;
    loader.visit(root, manifest, src_dir)?;
    // Reject duplicate native service names or C symbols across packages (Phase G.6b).
    let mut seen_services: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_service_syms: BTreeMap<String, (String, String)> = BTreeMap::new();
    for pkg in &loader.done {
        let manifest_path = pkg
            .dir
            .join("Gardel.toml")
            .to_string_lossy()
            .replace('\\', "/");
        for (svc, sym, line) in &pkg.manifest.native.services {
            if let Some(prev_pkg) = seen_services.get(svc) {
                return Err(dependency_error(
                    &manifest_path,
                    *line,
                    format!(
                        "native service '{svc}' is declared by both package '{prev_pkg}' and package '{}'",
                        pkg.manifest.project.name
                    ),
                ));
            }
            if let Some((prev_pkg, prev_svc)) = seen_service_syms.get(sym) {
                return Err(dependency_error(
                    &manifest_path,
                    *line,
                    format!(
                        "C symbol '{sym}' is mapped by both native service '{prev_svc}' (in package '{prev_pkg}') and '{svc}' (in package '{}'): each service must have a distinct C symbol so it runs on one thread",
                        pkg.manifest.project.name
                    ),
                ));
            }
            seen_services.insert(svc.clone(), pkg.manifest.project.name.clone());
            seen_service_syms.insert(
                sym.clone(),
                (pkg.manifest.project.name.clone(), svc.clone()),
            );
        }
    }
    Ok(loader.done)
}

struct PackageLoader {
    /// Package name -> canonical directory.
    seen: BTreeMap<String, PathBuf>,
    /// Names of the packages being visited, outermost first.
    active: Vec<String>,
    done: Vec<Package>,
}

impl PackageLoader {
    fn visit(
        &mut self,
        dir: &Path,
        manifest: Manifest,
        src_dir: PathBuf,
    ) -> Result<(), ProjectResolutionError> {
        let manifest_path = dir.join("Gardel.toml").to_string_lossy().replace('\\', "/");
        let canonical = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.seen.insert(manifest.project.name.clone(), canonical);
        self.active.push(manifest.project.name.clone());
        for dep in &manifest.dependencies {
            let fail = |message: String| dependency_error(&manifest_path, dep.line, message);
            let dep_dir = dir.join(&dep.path);
            if !dep_dir.join("Gardel.toml").is_file() {
                return Err(fail(format!(
                    "dependency '{}': no Gardel.toml in '{}'",
                    dep.name,
                    dep_dir.display()
                )));
            }
            let (dep_manifest, dep_src) = resolve_manifest_project_dir(&dep_dir)?;
            if dep_manifest.project.name != dep.name {
                return Err(fail(format!(
                    "dependency '{}': '{}' is the package '{}'",
                    dep.name,
                    dep_dir.display(),
                    dep_manifest.project.name
                )));
            }
            let canonical = std::fs::canonicalize(&dep_dir).unwrap_or_else(|_| dep_dir.clone());
            if let Some(known) = self.seen.get(&dep.name) {
                if *known != canonical {
                    return Err(fail(format!(
                        "two packages are named '{}', in '{}' and '{}': a build holds one package of a name",
                        dep.name,
                        known.display(),
                        canonical.display()
                    )));
                }
                if let Some(start) = self.active.iter().position(|n| *n == dep.name) {
                    let mut cycle = self.active[start..].to_vec();
                    cycle.push(dep.name.clone());
                    return Err(fail(format!("dependency cycle: {}", cycle.join(" -> "))));
                }
                continue;
            }
            self.visit(&dep_dir, dep_manifest, dep_src)?;
        }
        self.active.pop();
        self.done.push(Package { manifest, dir: dir.to_path_buf(), src_dir });
        Ok(())
    }
}

/// Parses the strict TOML subset into a map of table names to [`RawTable`]s.
///
/// # Errors
///
/// Returns a [`ManifestError`] with the 1-based line number on any syntax error or
/// construct outside the subset.
pub fn parse_toml_subset(src: &str) -> Result<BTreeMap<String, RawTable>, ManifestError> {
    let mut tables: BTreeMap<String, RawTable> = BTreeMap::new();
    let mut current_table: Option<String> = None;

    for (zero_line, line_raw) in src.lines().enumerate() {
        let line_num = zero_line + 1;
        check_comment_control_chars(line_raw, line_num)?;
        let line = toml_trim(line_raw);

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') {
            let table_name = parse_table_header(line, line_num)?;
            if tables.contains_key(&table_name) {
                return Err(ManifestError {
                    line: line_num,
                    message: format!("duplicate table '[{table_name}]'"),
                });
            }
            tables.insert(
                table_name.clone(),
                RawTable {
                    line: line_num,
                    entries: BTreeMap::new(),
                },
            );
            current_table = Some(table_name);
            continue;
        }

        let Some(table) = &current_table else {
            return Err(ManifestError {
                line: line_num,
                message: "key-value pair found before any table header".to_string(),
            });
        };

        let (key, val) = parse_key_value(line, line_num)?;
        // Arrays exist for `[native]` only: elsewhere the subset stays the one the
        // `gtoml` package reads, which its test checks text by text.
        if matches!(val, TomlValue::Array(_)) && table != "native" {
            return Err(ManifestError {
                line: line_num,
                message: format!(
                    "arrays are supported only in the `[native]` table, not in '[{table}]'"
                ),
            });
        }

        let Some(table_map) = tables.get_mut(table) else {
            return Err(ManifestError {
                line: line_num,
                message: format!("internal error: missing table '[{table}]'"),
            });
        };
        if table_map.entries.contains_key(&key) {
            return Err(ManifestError {
                line: line_num,
                message: format!("duplicate key '{key}' in table '[{table}]'"),
            });
        }

        table_map.entries.insert(key, (line_num, val));
    }

    Ok(tables)
}

/// Rejects control characters (`U+0000..=U+0008`, `U+000A..=U+001F`, `U+007F`) inside comments.
fn check_comment_control_chars(line: &str, line_num: usize) -> Result<(), ManifestError> {
    let mut in_str = false;
    let mut escape = false;
    let mut in_comment = false;

    for c in line.chars() {
        if in_comment {
            if is_disallowed_toml_control(c) {
                return Err(ManifestError {
                    line: line_num,
                    message: format!(
                        "control character U+{:04X} is not permitted in TOML comments",
                        u32::from(c)
                    ),
                });
            }
        } else if in_str {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            in_comment = true;
        }
    }
    Ok(())
}

/// Strips what TOML calls whitespace, space and tab. `str::trim` also strips Unicode spaces and
/// control characters such as a form feed, which TOML refuses outside a string.
fn toml_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}

/// Parses a `[table]` header line.
fn parse_table_header(line: &str, line_num: usize) -> Result<String, ManifestError> {
    if line.starts_with("[[") {
        return Err(ManifestError {
            line: line_num,
            message: "array of tables '[[...]]' is not supported in manifest subset".to_string(),
        });
    }
    let Some(end_idx) = find_unquoted_char(line, ']') else {
        return Err(ManifestError {
            line: line_num,
            message: "unclosed table header (missing ']')".to_string(),
        });
    };

    let raw_name = toml_trim(&line[1..end_idx]);
    if raw_name.is_empty() {
        return Err(ManifestError {
            line: line_num,
            message: "table header name cannot be empty".to_string(),
        });
    }

    let trailing = toml_trim(&line[end_idx + 1..]);
    if !trailing.is_empty() && !trailing.starts_with('#') {
        return Err(ManifestError {
            line: line_num,
            message: format!("unexpected trailing content '{trailing}' after table header"),
        });
    }

    if raw_name == "native.services" {
        return Ok("native.services".to_string());
    }
    parse_key(raw_name, line_num)
}

/// Parses a single `key = value` line.
fn parse_key_value(line: &str, line_num: usize) -> Result<(String, TomlValue), ManifestError> {
    let Some(eq_pos) = find_unquoted_char(line, '=') else {
        return Err(ManifestError {
            line: line_num,
            message: "expected '=' in key-value pair".to_string(),
        });
    };

    let key_part = toml_trim(&line[..eq_pos]);
    let val_part = toml_trim(&line[eq_pos + 1..]);

    if key_part.is_empty() {
        return Err(ManifestError {
            line: line_num,
            message: "key cannot be empty".to_string(),
        });
    }

    let key = parse_key(key_part, line_num)?;
    let val = parse_value(val_part, line_num)?;

    Ok((key, val))
}

/// Parses a bare or quoted key (rejecting dotted keys and trailing characters).
fn parse_key(key_str: &str, line_num: usize) -> Result<String, ManifestError> {
    if key_str.starts_with('"') {
        let (parsed, trailing) = extract_string_literal(key_str, line_num)?;
        if !toml_trim(trailing).is_empty() {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing characters '{trailing}' in quoted key"),
            });
        }
        Ok(parsed)
    } else {
        if key_str.is_empty() {
            return Err(ManifestError {
                line: line_num,
                message: "key cannot be empty".to_string(),
            });
        }
        for c in key_str.chars() {
            if !c.is_ascii_alphanumeric() && c != '_' && c != '-' {
                return Err(ManifestError {
                    line: line_num,
                    message: format!("invalid character '{c}' in bare key '{key_str}'"),
                });
            }
        }
        Ok(key_str.to_string())
    }
}

/// Parses a TOML value in our strict subset (basic string or inline table of strings).
fn parse_value(val_str: &str, line_num: usize) -> Result<TomlValue, ManifestError> {
    if val_str.starts_with("\"\"\"") {
        return Err(ManifestError {
            line: line_num,
            message: "multi-line strings are not supported in manifest subset".to_string(),
        });
    }
    if val_str.starts_with('"') {
        let (s, trailing) = extract_string_literal(val_str, line_num)?;
        let trailing = toml_trim(trailing);
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing characters '{trailing}' after string value"),
            });
        }
        Ok(TomlValue::String(s))
    } else if val_str.starts_with('[') {
        let (arr, trailing) = parse_string_array(val_str, line_num)?;
        let trailing = toml_trim(trailing);
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing characters '{trailing}' after array"),
            });
        }
        Ok(TomlValue::Array(arr))
    } else if val_str.starts_with('{') {
        let (tbl, trailing) = parse_inline_table(val_str, line_num)?;
        let trailing = toml_trim(trailing);
        if !trailing.is_empty() && !trailing.starts_with('#') {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing characters '{trailing}' after inline table"),
            });
        }
        Ok(TomlValue::InlineTable(tbl))
    } else {
        let clean = match find_unquoted_char(val_str, '#') {
            Some(idx) => toml_trim(&val_str[..idx]),
            None => val_str,
        };
        Err(ManifestError {
            line: line_num,
            message: format!(
                "unsupported value '{clean}' (only basic strings, arrays of strings, and inline tables of strings are supported in manifest subset)"
            ),
        })
    }
}

/// Extracts a `"..."` basic string literal and returns `(parsed_string, remaining_slice)`.
fn extract_string_literal(src: &str, line_num: usize) -> Result<(String, &str), ManifestError> {
    if !src.starts_with('"') {
        return Err(ManifestError {
            line: line_num,
            message: "expected '\"'".to_string(),
        });
    }

    let mut escape = false;
    let mut end_idx = None;

    for (idx, c) in src.char_indices().skip(1) {
        if escape {
            escape = false;
        } else if c == '\\' {
            escape = true;
        } else if c == '"' {
            end_idx = Some(idx);
            break;
        }
    }

    let Some(end_idx) = end_idx else {
        return Err(ManifestError {
            line: line_num,
            message: "unterminated string literal".to_string(),
        });
    };

    let inner = &src[1..end_idx];
    let remaining = &src[end_idx + 1..];
    let parsed = parse_string_literal(inner, line_num)?;
    Ok((parsed, remaining))
}

/// Whether `c` is a control character forbidden unescaped in TOML 1.0 basic strings and comments.
fn is_disallowed_toml_control(c: char) -> bool {
    let code = u32::from(c);
    (code < 0x20 && c != '\t') || code == 0x7F
}

/// Parses an N-digit hex unicode scalar escape (`\uXXXX` or `\UXXXXXXXX`).
fn parse_unicode_escape<I: Iterator<Item = char>>(
    chars: &mut I,
    digits: usize,
    prefix: char,
    line_num: usize,
) -> Result<char, ManifestError> {
    let mut hex = String::with_capacity(digits);
    for _ in 0..digits {
        match chars.next() {
            Some(h) if h.is_ascii_hexdigit() => hex.push(h),
            Some(bad) => {
                return Err(ManifestError {
                    line: line_num,
                    message: format!("invalid unicode escape char '{bad}'"),
                });
            }
            None => {
                return Err(ManifestError {
                    line: line_num,
                    message: format!("incomplete unicode escape \\{prefix}"),
                });
            }
        }
    }
    let Ok(code) = u32::from_str_radix(&hex, 16) else {
        return Err(ManifestError {
            line: line_num,
            message: format!("invalid unicode code point \\{prefix}{hex}"),
        });
    };
    let Some(ch) = char::from_u32(code) else {
        return Err(ManifestError {
            line: line_num,
            message: format!("invalid unicode code point \\{prefix}{hex}"),
        });
    };
    Ok(ch)
}

/// Parses TOML 1.0 escape sequences in a basic string body.
fn parse_string_literal(inner: &str, line_num: usize) -> Result<String, ManifestError> {
    let mut result = String::with_capacity(inner.len());
    let mut chars = inner.chars();

    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('b') => result.push('\x08'),
                Some('t') => result.push('\t'),
                Some('n') => result.push('\n'),
                Some('f') => result.push('\x0c'),
                Some('r') => result.push('\r'),
                Some('"') => result.push('"'),
                Some('\\') => result.push('\\'),
                Some('u') => result.push(parse_unicode_escape(&mut chars, 4, 'u', line_num)?),
                Some('U') => result.push(parse_unicode_escape(&mut chars, 8, 'U', line_num)?),
                Some(bad) => {
                    return Err(ManifestError {
                        line: line_num,
                        message: format!("bad escape '\\{bad}' in string literal"),
                    });
                }
                None => {
                    return Err(ManifestError {
                        line: line_num,
                        message: "trailing backslash in string literal".to_string(),
                    });
                }
            }
        } else if c == '"' {
            return Err(ManifestError {
                line: line_num,
                message: "unescaped '\"' in string literal".to_string(),
            });
        } else if is_disallowed_toml_control(c) {
            return Err(ManifestError {
                line: line_num,
                message: format!(
                    "unescaped control character U+{:04X} in string literal",
                    u32::from(c)
                ),
            });
        } else {
            result.push(c);
        }
    }

    Ok(result)
}

/// Parses a single-line TOML 1.0 array of basic strings `["a", "b"]` (trailing comma allowed).
fn parse_string_array(
    src: &str,
    line_num: usize,
) -> Result<(Vec<String>, &str), ManifestError> {
    if !src.starts_with('[') {
        return Err(ManifestError {
            line: line_num,
            message: "expected '[' for array".to_string(),
        });
    }
    let Some(end_idx) = find_unquoted_char(src, ']') else {
        return Err(ManifestError {
            line: line_num,
            message: "unclosed array (missing ']')".to_string(),
        });
    };

    let inner = toml_trim(&src[1..end_idx]);
    let remaining = &src[end_idx + 1..];

    let mut out = Vec::new();
    if inner.is_empty() {
        return Ok((out, remaining));
    }

    let items = split_unquoted(inner, ',');
    let last_idx = items.len() - 1;
    for (idx, raw) in items.into_iter().enumerate() {
        let item = toml_trim(raw);
        if item.is_empty() {
            // TOML 1.0 allows a single trailing comma after at least one element.
            if idx == last_idx && !out.is_empty() {
                break;
            }
            return Err(ManifestError {
                line: line_num,
                message: "empty element in array".to_string(),
            });
        }
        if !item.starts_with('"') || item.starts_with("\"\"\"") {
            return Err(ManifestError {
                line: line_num,
                message: format!("array element must be a basic string (found '{item}')"),
            });
        }
        let (val, trailing) = extract_string_literal(item, line_num)?;
        if !toml_trim(trailing).is_empty() {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing content '{trailing}' in array element"),
            });
        }
        out.push(val);
    }

    Ok((out, remaining))
}

/// Parses a TOML 1.0 inline table `{ key1 = "val1", key2 = "val2" }`.
///
/// Trailing commas, leading commas, and empty entries are rejected per TOML 1.0.
fn parse_inline_table(
    src: &str,
    line_num: usize,
) -> Result<(BTreeMap<String, String>, &str), ManifestError> {
    if !src.starts_with('{') {
        return Err(ManifestError {
            line: line_num,
            message: "expected '{' for inline table".to_string(),
        });
    }

    let Some(end_idx) = find_unquoted_char(src, '}') else {
        return Err(ManifestError {
            line: line_num,
            message: "unclosed inline table (missing '}')".to_string(),
        });
    };

    let inner = toml_trim(&src[1..end_idx]);
    let remaining = &src[end_idx + 1..];

    let mut table = BTreeMap::new();
    if inner.is_empty() {
        return Ok((table, remaining));
    }

    let items = split_unquoted(inner, ',');
    for item in items {
        let item = toml_trim(item);
        if item.is_empty() {
            return Err(ManifestError {
                line: line_num,
                message: "trailing or empty comma is not permitted in TOML inline tables"
                    .to_string(),
            });
        }

        let Some(eq_idx) = find_unquoted_char(item, '=') else {
            return Err(ManifestError {
                line: line_num,
                message: "expected '=' in inline table entry".to_string(),
            });
        };

        let k_str = toml_trim(&item[..eq_idx]);
        let v_str = toml_trim(&item[eq_idx + 1..]);

        let key = parse_key(k_str, line_num)?;
        if !v_str.starts_with('"') || v_str.starts_with("\"\"\"") {
            return Err(ManifestError {
                line: line_num,
                message: format!("inline table entry '{key}' must be a basic string (found '{v_str}')"),
            });
        }

        let (val, trailing) = extract_string_literal(v_str, line_num)?;
        if !toml_trim(trailing).is_empty() {
            return Err(ManifestError {
                line: line_num,
                message: format!("unexpected trailing content '{trailing}' in inline table entry"),
            });
        }

        if table.contains_key(&key) {
            return Err(ManifestError {
                line: line_num,
                message: format!("duplicate key '{key}' in inline table"),
            });
        }

        table.insert(key, val);
    }

    Ok((table, remaining))
}

/// Finds the byte index of `target` in `s` outside double-quoted strings, stopping at `#` comments.
fn find_unquoted_char(s: &str, target: char) -> Option<usize> {
    let mut in_str = false;
    let mut escape = false;

    for (idx, c) in s.char_indices() {
        if in_str {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            return None;
        } else if c == target {
            return Some(idx);
        }
    }
    None
}

/// Splits `s` by `delimiter` where `delimiter` is outside double-quoted strings.
fn split_unquoted(s: &str, delimiter: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_str = false;
    let mut escape = false;

    for (idx, c) in s.char_indices() {
        if in_str {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == delimiter {
            parts.push(&s[start..idx]);
            start = idx + c.len_utf8();
        }
    }

    if start <= s.len() {
        parts.push(&s[start..]);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_manifest() {
        let src = r#"
            # Project manifest
            [project]
            name = "echo-server"
            version = "0.1.0"
        "#;
        let m = parse_manifest(src).expect("manifest should parse");
        assert_eq!(m.project.name, "echo-server");
        assert_eq!(m.project.version, "0.1.0");
        assert_eq!(default_alias_for_package(&m.project.name), "ECHO_SERVER");
    }

    #[test]
    fn test_package_name_rules() {
        assert!(validate_package_name("my-package").is_ok());
        assert!(validate_package_name("acme.json").is_ok());
        assert_eq!(default_alias_for_package("acme.json"), "JSON");
        assert!(validate_package_name("acme.http-client").is_ok());
        assert_eq!(default_alias_for_package("acme.http-client"), "HTTP_CLIENT");

        // Reject uppercase
        assert!(validate_package_name("EchoServer").is_err());
        // Reject underscore
        assert!(validate_package_name("echo_server").is_err());
        // Reject empty
        assert!(validate_package_name("").is_err());
        // Reject empty segment
        assert!(validate_package_name("foo..bar").is_err());
        // Reject hyphen at start/end of segment
        assert!(validate_package_name("-foo").is_err());
        assert!(validate_package_name("foo-").is_err());
        assert!(validate_package_name("foo.-bar").is_err());
        // Reject digit-leading package or segment
        assert!(validate_package_name("123").is_err());
        assert!(validate_package_name("9gag").is_err());
        assert!(validate_package_name("acme.9gag").is_err());
        // Reject GARDEL alias and gardel.* prefix
        assert!(validate_package_name("gardel").is_err());
        assert!(validate_package_name("foo.gardel").is_err());
        assert!(validate_package_name("gardel.core").is_err());
    }

    #[test]
    fn test_toml_1_0_strictness() {
        // \0 is not a valid TOML 1.0 escape (\u0000 must be used)
        let null_escape = "[project]\nname = \"echo-server\"\nversion = \"0.1.\\0\"\n";
        let err = parse_manifest(null_escape).expect_err("\\0 must be rejected");
        assert_eq!(err.line, 3);
        assert!(err.message.contains("bad escape '\\0'"));

        // \u0000 is valid TOML 1.0
        let unicode_null = "[project]\nname = \"echo-server\"\nversion = \"0.1.\\u0030\"\n";
        let m = parse_manifest(unicode_null).expect("\\u0030 must be accepted");
        assert_eq!(m.project.version, "0.1.0");

        // Trailing comma in inline table is invalid in TOML 1.0
        let trailing_comma = "a = { path = \"../foo\", }";
        let err = parse_key_value(trailing_comma, 5).expect_err("trailing comma must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("trailing or empty comma"));

        // Leading comma and double comma in inline table must fail
        assert!(parse_key_value("a = { , path = \"../foo\" }", 1).is_err());
        assert!(parse_key_value("a = { path = \"../foo\", , as = \"FOO\" }", 1).is_err());

        // Quoted key with trailing garbage or unescaped quote must fail
        let bad_quoted_key = "[project]\n\"name\" \"extra\" = \"echo-server\"\nversion = \"0.1.0\"\n";
        let err = parse_manifest(bad_quoted_key).expect_err("split quoted key must fail");
        assert_eq!(err.line, 2);

        let dotted_quoted_key = "[project]\n\"a\".\"b\" = \"echo-server\"\nversion = \"0.1.0\"\n";
        let err = parse_manifest(dotted_quoted_key).expect_err("dotted quoted key must fail");
        assert_eq!(err.line, 2);

        // Valid quoted key and quoted table header work
        let quoted_manifest = "[\"project\"]\n\"name\" = \"echo-server\"\n\"version\" = \"0.1.0\"\n";
        let m = parse_manifest(quoted_manifest).expect("quoted table and keys should parse");
        assert_eq!(m.project.name, "echo-server");

        // DEL (U+007F) in string or comment must fail
        let del_in_str = "[project]\nname = \"echo-server\"\nversion = \"0.1.\x7f\"\n";
        let err = parse_manifest(del_in_str).expect_err("DEL in string must fail");
        assert_eq!(err.line, 3);

        let del_in_comment = "# bad \x7f comment\n[project]\nname = \"echo-server\"\nversion = \"0.1.0\"\n";
        let err = parse_manifest(del_in_comment).expect_err("DEL in comment must fail");
        assert_eq!(err.line, 1);
    }

    #[test]
    fn test_bad_escape_and_duplicate_key() {
        let bad_escape = "[project]\nname = \"echo-server\"\nversion = \"0.1.\\x\"\n";
        let err = parse_manifest(bad_escape).expect_err("should fail");
        assert_eq!(err.line, 3);
        assert!(err.message.contains("bad escape '\\x'"));

        let dup_key = "[project]\nname = \"echo-server\"\nname = \"other\"\nversion = \"0.1.0\"\n";
        let err = parse_manifest(dup_key).expect_err("should fail");
        assert_eq!(err.line, 3);
        assert!(err.message.contains("duplicate key 'name'"));
    }

    #[test]
    fn test_duplicate_table_and_missing_keys_have_line_numbers() {
        let dup_table = "[project]\nname = \"a\"\nversion = \"1\"\n[project]\nname = \"b\"\n";
        let err = parse_manifest(dup_table).expect_err("should fail");
        assert_eq!(err.line, 4);
        assert!(err.message.contains("duplicate table '[project]'"));

        let missing_name = "# comment\n[project]\nversion = \"0.1.0\"\n";
        let err = parse_manifest(missing_name).expect_err("missing name should fail");
        assert_eq!(err.line, 2);
        assert!(err.message.contains("missing required key 'name'"));

        let missing_version = "\n\n[project]\nname = \"echo-server\"\n";
        let err = parse_manifest(missing_version).expect_err("missing version should fail");
        assert_eq!(err.line, 3);
        assert!(err.message.contains("missing required key 'version'"));

        let empty_manifest = "# empty\n";
        let err = parse_manifest(empty_manifest).expect_err("missing [project] should fail");
        assert_eq!(err.line, 1);
    }

    #[test]
    fn test_only_space_and_tab_are_toml_whitespace() {
        let name = "name = \"echo-server\"";
        let version = "version = \"0.1.0\"";
        let good = format!("\t[project] \t\r\n \t{name}\t# note\r\n \t\r\n{version} \r\n");
        parse_manifest(&good).expect("space, tab and CRLF are TOML");

        for (bad, line) in [
            (format!("\u{a0}[project]\n{name}\n{version}\n"), 1),
            (format!("[project]\u{a0}\n{name}\n{version}\n"), 1),
            (format!("[project]\n{name}\u{a0}\n{version}\n"), 2),
            (format!("[project]\n\u{3000}{name}\n{version}\n"), 2),
            (format!("[project]\nname\u{c} = \"echo-server\"\n{version}\n"), 2),
            (format!("[project]\nname =\u{b} \"echo-server\"\n{version}\n"), 2),
            (format!("[project]\n\u{a0}\n{name}\n{version}\n"), 2),
            (format!("[project]\n\u{c}\n{name}\n{version}\n"), 2),
            (format!("[project]\n{name}\r\r\n{version}\n"), 2),
        ] {
            let err = parse_manifest(&bad).expect_err(&format!("{bad:?} must be refused"));
            assert_eq!(err.line, line, "{bad:?}");
        }
        assert!(parse_key_value("a = {\u{a0}path = \"x\" }", 1).is_err());
        assert!(parse_key_value("a = { path\u{c} = \"x\" }", 1).is_err());
    }

    #[test]
    fn test_unsupported_value() {
        let non_string = "[project]\nname = \"a\"\nversion = 1\n";
        let err = parse_manifest(non_string).expect_err("should fail");
        assert_eq!(err.line, 3);
        assert!(err.message.contains("unsupported value"));
    }

    #[test]
    fn test_inline_table_subset() {
        let line = "a = { path = \"../foo\", as = \"FOO\" }";
        let (k, v) = parse_key_value(line, 1).expect("inline table should parse");
        assert_eq!(k, "a");
        match v {
            TomlValue::InlineTable(map) => {
                assert_eq!(map.get("path").expect("path key"), "../foo");
                assert_eq!(map.get("as").expect("as key"), "FOO");
            }
            TomlValue::String(_) | TomlValue::Array(_) => panic!("expected inline table"),
        }
    }

    #[test]
    fn test_native_section_valid_and_errors() {
        let good = r#"
            [project]
            name = "gmath"
            version = "0.1.0"

            [native]
            c = ["native/libm.c", "native/extra.c",]
            link = ["m", "c++", "sqlite3_0.1", "foo-bar"]
        "#;
        let m = parse_manifest(good).expect("valid [native] should parse");
        assert_eq!(
            m.native.c,
            vec![
                ("native/libm.c".to_string(), 7),
                ("native/extra.c".to_string(), 7),
            ]
        );
        assert_eq!(m.native.link, vec!["m", "c++", "sqlite3_0.1", "foo-bar"]);

        // Empty arrays are valid.
        let empty = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = []\nlink = []\n";
        let m = parse_manifest(empty).expect("empty [native] arrays should parse");
        assert!(m.native.c.is_empty());
        assert!(m.native.link.is_empty());

        // Unknown key in [native].
        let bad_key = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\ncrates = [\"x\"]\n";
        let err = parse_manifest(bad_key).expect_err("unknown key must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("unknown key 'crates'"));

        // Non-array value in [native].
        let non_arr = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = \"a.c\"\n";
        let err = parse_manifest(non_arr).expect_err("non-array c must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("must be an array of strings"));

        let non_arr_link = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nlink = \"m\"\n";
        let err = parse_manifest(non_arr_link).expect_err("non-array link must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("must be an array of strings"));

        // Non-string element in array.
        let bad_elem = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = [123]\n";
        let err = parse_manifest(bad_elem).expect_err("non-string array element must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("must be a basic string"));

        // Empty or leading comma in array.
        let lead_comma = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = [,\"a.c\"]\n";
        assert!(parse_manifest(lead_comma).is_err());

        // Invalid link name.
        for bad in ["", "-lm", "foo bar", "a/b", "lib;rm"] {
            let src = format!(
                "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nlink = [\"{bad}\"]\n"
            );
            let err = parse_manifest(&src).expect_err(&format!("link '{bad}' must fail"));
            assert_eq!(err.line, 5);
            assert!(err.message.contains("invalid link library name"));
        }

        // Empty or absolute c path.
        let empty_c = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = [\"\"]\n";
        assert!(parse_manifest(empty_c).is_err());
        let abs_path = if cfg!(windows) { "C:/shim.c" } else { "/tmp/shim.c" };
        let abs_c = format!(
            "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nc = [\"{abs_path}\"]\n"
        );
        let err = parse_manifest(&abs_c).expect_err("absolute c path must fail");
        assert!(err.message.contains("must be relative"));
    }

    #[test]
    fn test_native_c_file_existence_and_dependency_preservation() {
        let base = std::env::temp_dir().join(format!(
            "gardel_native_manifest_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let dep_dir = base.join("dep");
        let app_dir = base.join("app");
        std::fs::create_dir_all(dep_dir.join("src")).unwrap();
        std::fs::create_dir_all(dep_dir.join("native")).unwrap();
        std::fs::create_dir_all(app_dir.join("src")).unwrap();

        // Missing C file fails resolve_manifest_project_dir.
        std::fs::write(
            dep_dir.join("Gardel.toml"),
            "[project]\nname = \"my-dep\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/missing.c\"]\n",
        )
        .unwrap();
        let err = resolve_manifest_project_dir(&dep_dir).expect_err("missing C file must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("native/missing.c"));

        // Existing C file succeeds and is preserved on the dependency's Package.
        std::fs::write(dep_dir.join("native/shim.c"), "int x(void) { return 0; }\n").unwrap();
        std::fs::write(
            dep_dir.join("Gardel.toml"),
            "[project]\nname = \"my-dep\"\nversion = \"0.1.0\"\n[native]\nc = [\"native/shim.c\"]\nlink = [\"m\"]\n",
        )
        .unwrap();
        std::fs::write(
            app_dir.join("Gardel.toml"),
            "[project]\nname = \"my-app\"\nversion = \"0.1.0\"\n[dependencies]\nmy-dep = { path = \"../dep\" }\n",
        )
        .unwrap();

        let pkgs = load_packages(&app_dir).expect("packages with native dep should load");
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].manifest.project.name, "my-dep");
        assert_eq!(pkgs[0].manifest.native.c, vec![("native/shim.c".to_string(), 5)]);
        assert_eq!(pkgs[0].manifest.native.link, vec!["m".to_string()]);

        let native = collect_native_inputs(&pkgs);
        assert_eq!(native.c_files.len(), 1);
        assert!(native.c_files[0].ends_with("shim.c"));
        assert_eq!(native.link_libs, vec!["m".to_string()]);
        assert_eq!(native.manifests.len(), 2);

        // A `..` path that escapes the package directory must be refused (even if it exists).
        std::fs::write(base.join("outside.c"), "int y(void) { return 1; }\n").unwrap();
        std::fs::write(
            dep_dir.join("Gardel.toml"),
            "[project]\nname = \"my-dep\"\nversion = \"0.1.0\"\n[native]\nc = [\"../outside.c\"]\n",
        )
        .unwrap();
        let err = load_packages(&app_dir).expect_err("escaping native C path must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("escapes the package directory"), "{}", err.message);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn native_rust_crates_parse_and_resolve() {
        let m = parse_manifest(
            "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/x\", \"native/y\"]\n",
        )
        .expect("rust crates parse");
        assert_eq!(m.native.rust, vec![("native/x".to_string(), 5), ("native/y".to_string(), 5)]);
        for (bad, why) in [
            ("rust = \"native/x\"", "must be an array of strings"),
            ("rust = [\"\"]", "cannot be empty"),
            ("rust = [\"native/x\", \"native/x\"]", "named twice"),
            ("crates = [\"native/x\"]", "expected 'c', 'rust' or 'link'"),
        ] {
            let src = format!("[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\n{bad}\n");
            let err = parse_manifest(&src).expect_err(bad);
            assert!(err.message.contains(why), "{bad}: {}", err.message);
        }

        let base = std::env::temp_dir().join(format!("gardel_native_rust_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src")).unwrap();
        std::fs::create_dir_all(base.join("native/shim")).unwrap();
        let toml = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native]\nrust = [\"native/shim\"]\n";
        std::fs::write(base.join("Gardel.toml"), toml).unwrap();
        let err = load_packages(&base).expect_err("a crate without Cargo.toml");
        assert!(err.message.contains("Rust crate 'native/shim' has no Cargo.toml"), "{}", err.message);
        std::fs::write(base.join("native/shim/Cargo.toml"), "[package]\nname = \"shim\"\n").unwrap();
        let pkgs = load_packages(&base).expect("a crate with Cargo.toml");
        let native = collect_native_inputs(&pkgs);
        assert_eq!(native.rust_crates.len(), 1);
        assert!(native.rust_crates[0].ends_with("native/shim"));
        std::fs::write(base.join("Gardel.toml"), toml.replace("native/shim", "native/none")).unwrap();
        let err = load_packages(&base).expect_err("a missing crate directory");
        assert!(err.message.contains("is not a directory"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn native_services_section_parses_and_validates() {
        let good = r#"
            [project]
            name = "svc-app"
            version = "0.1.0"

            [native]
            c = ["native/echo.c"]

            [native.services]
            echo = "gecho_service"
            slow_echo = "gslow_service"
        "#;
        let m = parse_manifest(good).expect("valid [native.services] should parse");
        assert_eq!(
            m.native.services,
            vec![
                ("echo".to_string(), "gecho_service".to_string(), 10),
                ("slow_echo".to_string(), "gslow_service".to_string(), 11),
            ]
        );

        // Invalid service name (colon breaks log format).
        let bad_name = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native.services]\n\"a:b\" = \"sym\"\n";
        let err = parse_manifest(bad_name).expect_err("service name with colon must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("invalid native service name"), "{}", err.message);

        // Reserved C symbol.
        let bad_sym = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native.services]\necho = \"gardel_echo\"\n";
        let err = parse_manifest(bad_sym).expect_err("reserved symbol must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("invalid or reserved C symbol"), "{}", err.message);

        // Non-string value (inline table).
        let non_str = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native.services]\necho = { a = \"sym\" }\n";
        let err = parse_manifest(non_str).expect_err("non-string service value must fail");
        assert_eq!(err.line, 5);
        assert!(err.message.contains("must map to a C symbol string"), "{}", err.message);

        // Duplicate C symbol mapped by two services in one manifest must fail.
        let dup_sym = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n[native.services]\na = \"same_sym\"\nb = \"same_sym\"\n";
        let err = parse_manifest(dup_sym).expect_err("duplicate C symbol in [native.services] must fail");
        assert_eq!(err.line, 6);
        assert!(err.message.contains("same_sym"), "{}", err.message);

        // Duplicate service name or C symbol across dependency and root package is rejected by load_packages.
        let base = std::env::temp_dir().join(format!(
            "gardel_native_services_dup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let dep_dir = base.join("dep");
        let app_dir = base.join("app");
        std::fs::create_dir_all(dep_dir.join("src")).unwrap();
        std::fs::create_dir_all(app_dir.join("src")).unwrap();
        std::fs::write(
            dep_dir.join("Gardel.toml"),
            "[project]\nname = \"my-dep\"\nversion = \"0.1.0\"\n[native.services]\necho = \"dep_echo\"\n",
        )
        .unwrap();
        std::fs::write(
            app_dir.join("Gardel.toml"),
            "[project]\nname = \"my-app\"\nversion = \"0.1.0\"\n[dependencies]\n\"my-dep\" = { path = \"../dep\", as = \"D\" }\n[native.services]\necho = \"app_echo\"\n",
        )
        .unwrap();
        let err = load_packages(&app_dir).expect_err("duplicate service name across packages must fail");
        assert!(err.message.contains("my-dep") && err.message.contains("my-app"), "{}", err.message);

        std::fs::write(
            app_dir.join("Gardel.toml"),
            "[project]\nname = \"my-app\"\nversion = \"0.1.0\"\n[dependencies]\n\"my-dep\" = { path = \"../dep\", as = \"D\" }\n[native.services]\nother = \"dep_echo\"\n",
        )
        .unwrap();
        let err = load_packages(&app_dir).expect_err("duplicate C symbol across packages must fail");
        assert!(err.message.contains("dep_echo") && err.message.contains("my-dep"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&base);
    }
}

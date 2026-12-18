// Copyright 2026 The Gardel Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

//! Static checks for `foreign "C" "<symbol>"` routines (Phase G, §11.7).
//!
//! Enforces `E0501` through `E0510`:
//! - `E0501: foreign_type_not_crossable`
//! - `E0502: foreign_with_do`
//! - `E0503: foreign_misplaced`
//! - `E0504: foreign_symbol_clash`
//! - `E0505: foreign_ensure_unchecked`
//! - `E0506: trusted_outside_foreign`
//! - `E0507: foreign_in_contract`
//! - `E0508: foreign_symbol_invalid`
//! - `E0509: foreign_handle_in_pure`
//! - `E0510: foreign_handle_invalid`
//! - `E0511: export_require_unchecked`
//!
//! and the checks of `export "C" "<symbol>"` (G.9, `plan/ffi/export.md`), which reuse
//! `E0501` (a type that does not cross), `E0503` (a mark out of place), `E0504` (a symbol
//! used twice), `E0506` (`trusted` on a `require` of a routine not exported) and `E0508`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    locate_span, standard_prelude, Diagnostic, Expr, IoStmt, ModuleDecl, ModuleKind, RoutineDecl,
    SourceUnit, Span, Stmt,
};

pub(crate) const E0501: &str = "E0501: foreign_type_not_crossable";
pub(crate) const E0502: &str = "E0502: foreign_with_do";
pub(crate) const E0503: &str = "E0503: foreign_misplaced";
pub(crate) const E0504: &str = "E0504: foreign_symbol_clash";
pub(crate) const E0505: &str = "E0505: foreign_ensure_unchecked";
pub(crate) const E0506: &str = "E0506: trusted_outside_foreign";
pub(crate) const E0507: &str = "E0507: foreign_in_contract";
pub(crate) const E0508: &str = "E0508: foreign_symbol_invalid";
pub(crate) const E0509: &str = "E0509: foreign_handle_in_pure";
pub(crate) const E0510: &str = "E0510: foreign_handle_invalid";
pub(crate) const E0511: &str = "E0511: export_require_unchecked";

/// The types an exported routine takes and gives (G.9, X4): G-D4's scalars, `BYTES` and
/// `STRING`, both ways.
pub(crate) fn is_exportable_type(ty: &str) -> bool {
    matches!(
        strip_prelude_qual(ty),
        "NAT" | "U64" | "I64" | "F64" | "BOOL" | "CHAR" | "BYTES" | "STRING"
    )
}

/// Each C symbol of the build, for `E0504`: `(module, routine, (parameter types, result))`.
type Symbols = BTreeMap<String, (String, String, (Vec<String>, String))>;

/// The handle types of a build (§11.7, G.6): module name to release symbol.
pub(crate) type Handles = HashMap<String, String>;

/// The handle types among `modules`.
pub(crate) fn handle_types<'m>(modules: impl IntoIterator<Item = &'m ModuleDecl>) -> Handles {
    modules
        .into_iter()
        .filter_map(|m| m.foreign_handle.as_ref().map(|h| (m.name.clone(), h.symbol.clone())))
        .collect()
}

/// Whether `ty` is one of `handles`.
pub(crate) fn is_handle(ty: &str, handles: &Handles) -> bool {
    handles.contains_key(strip_prelude_qual(ty))
}

/// Whether a parameter or the result value of `r` is a handle.
fn mentions_handle(r: &RoutineDecl, handles: &Handles) -> bool {
    let payload = unwrap_io_type(&r.ret_type).unwrap_or(&r.ret_type);
    let value = unwrap_result_io_error(payload).unwrap_or(payload);
    r.params.iter().any(|(_, t)| is_handle(t, handles)) || is_handle(value, handles)
}

/// Ghost (`specify`) routine information used to decide whether a foreign `ensure`
/// clause can be compiled to a C runtime check (shared between G.1 and G.3).
pub(crate) struct SpecifyInfo {
    /// `module_name -> set of specify routine names`
    pub(crate) by_module: HashMap<String, HashSet<String>>,
    /// Method names that appear only in `specify` sections (never in `feature`/`create`).
    pub(crate) ghost_only_methods: HashSet<String>,
}

/// Collects ghost (`specify`) routine names across all units and (optionally) the prelude.
pub(crate) fn collect_specify_info(units: &[SourceUnit], prelude_mode: bool) -> SpecifyInfo {
    let mut by_module: HashMap<String, HashSet<String>> = HashMap::new();
    let mut all_specify: HashSet<String> = HashSet::new();
    let mut all_exec: HashSet<String> = HashSet::new();

    let mut visit_mod = |m: &ModuleDecl| {
        let entry = by_module.entry(m.name.clone()).or_default();
        for (_, r) in &m.specify_routines {
            entry.insert(r.name.clone());
            all_specify.insert(r.name.clone());
        }
        for (_, r) in m.create_routines.iter().chain(&m.feature_routines) {
            all_exec.insert(r.name.clone());
        }
    };

    if prelude_mode {
        for m in &standard_prelude().modules {
            visit_mod(m);
        }
    }
    for u in units {
        for m in &u.ast.modules {
            visit_mod(m);
        }
    }

    let ghost_only_methods = all_specify.difference(&all_exec).cloned().collect();
    SpecifyInfo { by_module, ghost_only_methods }
}

/// Returns true when `expr` can be lowered to a runtime C check with no ghost symbols.
/// Shared between the G.1 static checker (`E0505`) and the G.3 C backend.
pub(crate) fn is_compilable_ensure(expr: &Expr, current_mod: &str, info: &SpecifyInfo) -> bool {
    match expr {
        Expr::Int(_)
        | Expr::Float(_)
        | Expr::Char(_)
        | Expr::Unit
        | Expr::Bool(_)
        | Expr::Str(_) => true,
        Expr::Var(name) => !info
            .by_module
            .get(current_mod)
            .is_some_and(|s| s.contains(name)),
        Expr::UnaryNot(e) => is_compilable_ensure(e, current_mod, info),
        // Contract arithmetic is over unbounded integers (and reals), while a C check
        // computes in 64-bit machine arithmetic: `+ - * / %`, negation and shifts can
        // overflow, wrap or trap there and give a different truth value. Such a clause
        // must be `trusted` until G.3 evaluates them exactly. The wrapping operators
        // (`+% -% *%`) and `& | ^` mean the same thing on both sides.
        Expr::UnaryNeg(e) => matches!(**e, Expr::Int(_) | Expr::Float(_)),
        Expr::BinOp(op, _, _) if is_inexact_c_op(op) => false,
        Expr::BinOp(_, l, r) => {
            is_compilable_ensure(l, current_mod, info)
                && is_compilable_ensure(r, current_mod, info)
        }
        Expr::Call(name, args) => {
            if info
                .by_module
                .get(current_mod)
                .is_some_and(|s| s.contains(name))
            {
                return false;
            }
            args.iter().all(|a| is_compilable_ensure(a, current_mod, info))
        }
        Expr::MethodCall(recv, name, args) => {
            if let Expr::Var(target_mod) = &**recv {
                if info
                    .by_module
                    .get(target_mod)
                    .is_some_and(|s| s.contains(name))
                {
                    return false;
                }
            }
            if info.ghost_only_methods.contains(name) {
                return false;
            }
            is_compilable_ensure(recv, current_mod, info)
                && args.iter().all(|a| is_compilable_ensure(a, current_mod, info))
        }
        Expr::If(cond, ts, tb, es, eb) => {
            is_compilable_ensure(cond, current_mod, info)
                && stmts_compilable(ts, current_mod, info)
                && is_compilable_ensure(tb, current_mod, info)
                && stmts_compilable(es, current_mod, info)
                && is_compilable_ensure(eb, current_mod, info)
        }
        Expr::Match(scrut, cases) => {
            is_compilable_ensure(scrut, current_mod, info)
                && cases.iter().all(|c| {
                    stmts_compilable(&c.stmts, current_mod, info)
                        && is_compilable_ensure(&c.body, current_mod, info)
                })
        }
        Expr::RecordLit(fields) => fields
            .iter()
            .all(|(_, e)| is_compilable_ensure(e, current_mod, info)),
        Expr::RecordUpdate(base, fields) => {
            is_compilable_ensure(base, current_mod, info)
                && fields
                    .iter()
                    .all(|(_, e)| is_compilable_ensure(e, current_mod, info))
        }
        Expr::TupleLit(items) => items.iter().all(|e| is_compilable_ensure(e, current_mod, info)),
        Expr::Lambda(_, _, stmts, body) => {
            stmts_compilable(stmts, current_mod, info)
                && is_compilable_ensure(body, current_mod, info)
        }
        Expr::Forall(..) | Expr::Exists(..) | Expr::WithIo(..) => false,
    }
}

/// Operators whose contract meaning (unbounded) differs from a 64-bit C evaluation.
fn is_inexact_c_op(op: &str) -> bool {
    matches!(op, "+" | "-" | "*" | "/" | "%" | "<<" | ">>")
}

fn stmts_compilable(stmts: &[Stmt], current_mod: &str, info: &SpecifyInfo) -> bool {
    stmts.iter().all(|s| match s {
        Stmt::Let(_, e) => is_compilable_ensure(e, current_mod, info),
        Stmt::LetType(_, _) => true,
        Stmt::Check(..) | Stmt::Assume(..) | Stmt::Reveal(_) => false,
    })
}

/// Strips an optional `GARDEL::` prelude qualifier from a type spelling.
fn strip_prelude_qual(ty: &str) -> &str {
    let t = ty.trim();
    t.strip_prefix("GARDEL::").unwrap_or(t)
}

/// If `ty` is `IO[A]` (or `GARDEL::IO[A]`), returns `Some(A)`.
pub(crate) fn unwrap_io_type(ty: &str) -> Option<&str> {
    let t = strip_prelude_qual(ty);
    let inner = t.strip_prefix("IO[")?.strip_suffix(']')?;
    Some(inner.trim())
}

/// If `ty` is `RESULT[IO_ERROR, A]`, returns `Some(A)`.
pub(crate) fn unwrap_result_io_error(ty: &str) -> Option<&str> {
    let t = strip_prelude_qual(ty);
    let inner = t.strip_prefix("RESULT[")?.strip_suffix(']')?;
    let (err_ty, ok_ty) = split_two_type_args(inner)?;
    if strip_prelude_qual(err_ty) == "IO_ERROR" {
        Some(ok_ty.trim())
    } else {
        None
    }
}

fn split_two_type_args(inner: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    let mut split_at = None;
    for (idx, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                if split_at.is_some() {
                    return None;
                }
                split_at = Some(idx);
            }
            _ => {}
        }
    }
    let idx = split_at?;
    Some((inner[..idx].trim(), inner[idx + 1..].trim()))
}

/// Whether `ty` is a crossable C-ABI parameter type (G-D4, N7); a handle crosses too, which
/// `E0509` confines to effectful routines.
pub(crate) fn is_crossable_param_type(ty: &str, handles: &Handles) -> bool {
    matches!(
        strip_prelude_qual(ty),
        "NAT" | "U64" | "I64" | "F64" | "BOOL" | "CHAR" | "BYTES" | "STRING"
    ) || is_handle(ty, handles)
}

/// A result's value type: the parameter types but `STRING` (N7), plus `UNIT`, which
/// crosses as a C `void` result, or as a status alone in `RESULT[IO_ERROR, UNIT]`.
fn is_crossable_value_result(ty: &str, handles: &Handles) -> bool {
    matches!(
        strip_prelude_qual(ty),
        "NAT" | "U64" | "I64" | "F64" | "BOOL" | "CHAR" | "BYTES" | "UNIT"
    ) || is_handle(ty, handles)
}

/// Whether `ty` is a crossable C-ABI return type (G-D4, N6, N7), allowing an outer `IO[...]`.
pub(crate) fn is_crossable_result_type(ty: &str, handles: &Handles) -> bool {
    let payload = unwrap_io_type(ty).unwrap_or(ty);
    if is_crossable_value_result(payload, handles) {
        return true;
    }
    if let Some(ok_ty) = unwrap_result_io_error(payload) {
        return is_crossable_value_result(ok_ty, handles);
    }
    false
}

/// Whether `sym` is a valid, non-reserved C identifier for `foreign "C"` (`E0508`).
pub(crate) fn is_valid_c_symbol(sym: &str) -> bool {
    crate::manifest::is_valid_c_symbol(sym)
}

/// Why `sym` is reserved, if it is.
fn reserved_c_name(sym: &str) -> Option<&'static str> {
    crate::manifest::reserved_c_name(sym)
}

fn canonical_type(ty: &str) -> String {
    let t = strip_prelude_qual(ty);
    if let Some(inner) = unwrap_io_type(t) {
        return format!("IO[{}]", canonical_type(inner));
    }
    if let Some(ok_ty) = unwrap_result_io_error(t) {
        return format!("RESULT[IO_ERROR, {}]", canonical_type(ok_ty));
    }
    t.to_string()
}

fn make_diag(
    rule: &'static str,
    module_name: &str,
    routine: &str,
    tag: &str,
    message: String,
    u: &SourceUnit,
    line_override: Option<usize>,
) -> Diagnostic {
    let mut d = Diagnostic::basic("error", rule, routine.to_string(), tag.to_string(), message);
    d.module_name = module_name.to_string();
    d.span = Some(match line_override {
        Some(line) if line > 0 => Span {
            file: u.path.clone(),
            line,
            column: 1,
            end_line: line,
            end_column: 1,
        },
        _ => locate_span(&u.src, &u.path, tag, routine),
    });
    d
}

/// The part of `build/gardel_ffi.h` before the project's prototypes (§11.7). `ffi_header`
/// puts the two parts around them; `gardelc ffi-header` prints the header with none.
const GARDEL_FFI_H_HEAD: &str = r#"/* gardel_ffi.h — C ABI header for Gardel foreign routines (§11.7).
 *
 * Obligations of a C shim called from Gardel:
 *  1. Pure routines (return type not IO[...]):
 *       Must be deterministic, total, stateless, and thread-safe. Pure
 *       routines may be invoked concurrently from OpenMP worker threads.
 *  2. Effectful routines (return type IO[...]):
 *       Must return normally (no exit, abort, longjmp, or C++ exceptions).
 *  3. Memory ownership:
 *       Return BYTES only through buffers allocated by gardel_ffi_bytes_new(len).
 *       Returning one gives it to Gardel, which frees it: return a fresh buffer
 *       each time, never one kept from an earlier call or returned twice.
 *       Do not call gardel_ffi_bytes_new from threads spawned by the shim.
 *  4. Borrowed arguments:
 *       STRING and BYTES parameters arrive as (const uint8_t *ptr, size_t len),
 *       borrowed for the duration of the call. Keep no pointer after returning.
 *  5. RESULT[IO_ERROR, A]:
 *       Return GARDEL_FFI_OK (0) and write *out on success (no out pointer for
 *       UNIT). On error, return a non-zero int32_t status, leave *out unset,
 *       and allocate nothing.
 *  6. Value ranges (checked at run time; violation exits with code 70):
 *       BOOL results cross as uint8_t and must be 0 or 1.
 *       CHAR results cross as uint32_t and must be Unicode scalar values
 *       (<= 0x10FFFF and outside 0xD800..0xDFFF).
 *  7. Signatures:
 *       The build writes the prototype of every foreign routine of the project
 *       below and includes this header in every C file it compiles, so a shim
 *       whose definition does not match its Gardel declaration does not compile.
 */
#ifndef GARDEL_FFI_H
#define GARDEL_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define GARDEL_FFI_OK 0

typedef struct gardel_bytes {
    uint8_t *data;
    size_t len;
    void *owner;
} gardel_bytes;

gardel_bytes gardel_ffi_bytes_new(size_t len);
"#;

/// The part of `build/gardel_ffi.h` after the project's prototypes.
const GARDEL_FFI_H_TAIL: &str = r#"
#ifdef __cplusplus
}
#endif

#endif /* GARDEL_FFI_H */
"#;

/// `gardel_ffi.h` with `prototypes` (each `ret symbol(params)`, as
/// `c11_typed::foreign_c_prototype` gives it) declared between its two parts.
pub(crate) fn ffi_header(prototypes: &[String]) -> String {
    let mut s = GARDEL_FFI_H_HEAD.to_string();
    if !prototypes.is_empty() {
        s.push_str("
/* The foreign routines of this project: each shim definition must match. */
");
        for p in prototypes {
            s.push_str(&format!("{p};
"));
        }
    }
    s.push_str(GARDEL_FFI_H_TAIL);
    s
}

/// C prototype for a native service declared in `[native.services]` (Phase G.6b, §11.6).
pub(crate) fn service_c_prototype(symbol: &str) -> String {
    format!("extern int32_t {symbol}(const uint8_t *request, size_t len, gardel_bytes *reply);")
}

/// Checks for `E0504` symbol clashes between `foreign "C"` routines and declared native services.
pub(crate) fn check_foreign_service_clashes(
    units: &[SourceUnit],
    services: &[(String, String)],
) -> Vec<Diagnostic> {
    if services.is_empty() {
        return Vec::new();
    }
    let service_by_sym: HashMap<&str, &str> = services
        .iter()
        .map(|(svc, sym)| (sym.as_str(), svc.as_str()))
        .collect();
    let mut diags = Vec::new();
    for u in units {
        for m in &u.ast.modules {
            for (_, r) in &m.feature_routines {
                let Some(f) = &r.foreign else {
                    continue;
                };
                if let Some(svc) = service_by_sym.get(f.symbol.as_str()) {
                    diags.push(make_diag(
                        "Phase G (Foreign)",
                        &m.name,
                        &r.name,
                        E0504,
                        format!(
                            "{E0504}: foreign routine `{}.{}` uses C symbol `{}` which is already declared as native service `{svc}` in `[native.services]`",
                            m.name, r.name, f.symbol
                        ),
                        u,
                        Some(f.span),
                    ));
                }
            }
        }
    }
    diags
}

/// The prototypes of every foreign routine in `modules` and every declared native service,
/// each symbol once, sorted so the header's text (and its time, through `write_if_changed`)
/// changes only when they do.
pub(crate) fn project_ffi_prototypes<'m>(
    modules: impl Iterator<Item = &'m ModuleDecl>,
    services: &[(String, String)],
) -> Vec<String> {
    let mut seen = BTreeMap::new();
    let modules: Vec<&ModuleDecl> = modules.collect();
    let handles = handle_types(modules.iter().copied());
    for m in &modules {
        for (_, r) in m.feature_routines.iter() {
            if let Some(f) = &r.foreign {
                if let Ok(p) = crate::c11_typed::foreign_c_prototype(r, &f.symbol, &handles) {
                    seen.entry(f.symbol.clone()).or_insert(p);
                }
            }
        }
    }
    // A handle's release symbol (§11.7, Handles).
    for sym in handles.values() {
        seen.entry(sym.clone()).or_insert_with(|| format!("void {sym}(void*)"));
    }
    for (_, sym) in services {
        seen.entry(sym.clone())
            .or_insert_with(|| service_c_prototype(sym));
    }
    seen.into_values().collect()
}

/// Runs all Phase G.1 static checks (`E0501`–`E0508`) across every module in `units`.
pub(crate) fn check_foreign(units: &[SourceUnit], prelude_mode: bool) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let specify_info = collect_specify_info(units, prelude_mode);

    // Track symbol -> (module, routine, canonical_sig) for E0504.
    let mut symbols: Symbols = BTreeMap::new();
    // Track all foreign routines (module_name, routine_name) for E0507.
    let mut foreign_routines: HashSet<(String, String)> = HashSet::new();
    // The effectful (`IO[A]`) ones among them, for the §11.1 call check.
    let mut effectful_foreign: HashSet<(String, String)> = HashSet::new();
    let handles = handle_types(units.iter().flat_map(|u| &u.ast.modules));

    for u in units {
        for m in &u.ast.modules {
            if let Some(h) = &m.foreign_handle {
                check_handle_decl(u, m, h, &mut symbols, &mut diags);
            }
            let sections: [(&str, &[(crate::Visibility, RoutineDecl)]); 3] = [
                ("create", &m.create_routines),
                ("feature", &m.feature_routines),
                ("specify", &m.specify_routines),
            ];
            for (sec_name, routines) in sections {
                for (_, r) in routines {
                    if r.export.is_none() {
                        for label in &r.trusted_requires {
                            diags.push(make_diag(
                                E0506,
                                &m.name,
                                &r.name,
                                label,
                                format!(
                                    "{E0506}: `trusted` on `require` clause `{}.{}.{}` is only permitted on a routine marked `export \"C\"` (§11.7, Export)",
                                    m.name, r.name, label
                                ),
                                u,
                                None,
                            ));
                        }
                    }
                    let Some(fd) = &r.foreign else {
                        // E0506: trusted outside a foreign routine.
                        for label in &r.trusted {
                            diags.push(make_diag(
                                E0506,
                                &m.name,
                                &r.name,
                                label,
                                format!(
                                    "{E0506}: `trusted` on `{}.{}.{}` is only permitted in the `ensure` block of a `foreign` routine (§11.7)",
                                    m.name, r.name, label
                                ),
                                u,
                                None,
                            ));
                        }
                        continue;
                    };

                    foreign_routines.insert((m.name.clone(), r.name.clone()));
                    if unwrap_io_type(&r.ret_type).is_some() {
                        effectful_foreign.insert((m.name.clone(), r.name.clone()));
                    }

                    // E0502: foreign with do, variant, or stmts.
                    if fd.has_do || !r.variant.is_empty() || !r.stmts.is_empty() {
                        diags.push(make_diag(
                            E0502,
                            &m.name,
                            &r.name,
                            "foreign_with_do",
                            format!(
                                "{E0502}: foreign routine `{}.{}` cannot have a `do` body, local statements, or a `variant` (§11.7)",
                                m.name, r.name
                            ),
                            u,
                            Some(fd.span),
                        ));
                    }

                    // E0503: foreign misplaced (not in functions module, generic, or non-feature).
                    if m.kind != ModuleKind::Functions
                        || !r.type_params.is_empty()
                        || !m.type_params.is_empty()
                        || sec_name != "feature"
                    {
                        let reason = if m.kind == ModuleKind::ReactiveProgram {
                            "in a `reactive program`"
                        } else if m.kind != ModuleKind::Functions {
                            "outside a `functions` module"
                        } else if !r.type_params.is_empty() || !m.type_params.is_empty() {
                            "with type parameters"
                        } else {
                            "outside a `feature` section"
                        };
                        diags.push(make_diag(
                            E0503,
                            &m.name,
                            &r.name,
                            "foreign_misplaced",
                            format!(
                                "{E0503}: foreign routine `{}.{}` is declared {reason}; foreign routines may only be declared in a `feature` section of a `functions` module with no type parameters (§11.7)",
                                m.name, r.name
                            ),
                            u,
                            Some(fd.span),
                        ));
                    }

                    // E0508: invalid ABI or C symbol.
                    if fd.abi != "C" {
                        diags.push(make_diag(
                            E0508,
                            &m.name,
                            &r.name,
                            "foreign_symbol_invalid",
                            format!(
                                "{E0508}: foreign routine `{}.{}` uses unsupported ABI {:?}; only \"C\" is supported (§11.7)",
                                m.name, r.name, fd.abi
                            ),
                            u,
                            Some(fd.span),
                        ));
                    } else if !is_valid_c_symbol(&fd.symbol) {
                        let detail = if fd.symbol.starts_with("gardel_") {
                            "starts with reserved prefix `gardel_`"
                        } else if let Some(why) = reserved_c_name(&fd.symbol) {
                            why
                        } else {
                            "is not a valid C identifier `[A-Za-z_][A-Za-z0-9_]*`"
                        };
                        diags.push(make_diag(
                            E0508,
                            &m.name,
                            &r.name,
                            "foreign_symbol_invalid",
                            format!(
                                "{E0508}: foreign symbol {:?} in `{}.{}` {detail} (§11.7)",
                                fd.symbol, m.name, r.name
                            ),
                            u,
                            Some(fd.span),
                        ));
                    }

                    // E0509: a handle crosses only in an effectful routine.
                    if unwrap_io_type(&r.ret_type).is_none() && mentions_handle(r, &handles) {
                        diags.push(make_diag(
                            E0509,
                            &m.name,
                            &r.name,
                            "foreign_handle_in_pure",
                            format!(
                                "{E0509}: pure foreign routine `{}.{}` takes or gives a handle; a call through a handle is never deterministic, so the routine must return `IO[...]` (§11.7, Handles)",
                                m.name, r.name
                            ),
                            u,
                            Some(fd.span),
                        ));
                    }

                    // E0501: parameter and return types must be crossable.
                    for (pname, pty) in &r.params {
                        if !is_crossable_param_type(pty, &handles) {
                            diags.push(make_diag(
                                E0501,
                                &m.name,
                                &r.name,
                                pname,
                                format!(
                                    "{E0501}: parameter `{pname}: {pty}` of foreign routine `{}.{}` cannot cross the C ABI (§11.7)",
                                    m.name, r.name
                                ),
                                u,
                                Some(fd.span),
                            ));
                        }
                    }
                    if !is_crossable_result_type(&r.ret_type, &handles) {
                        diags.push(make_diag(
                            E0501,
                            &m.name,
                            &r.name,
                            "return_type",
                            format!(
                                "{E0501}: return type `{}` of foreign routine `{}.{}` cannot cross the C ABI (§11.7)",
                                r.ret_type, m.name, r.name
                            ),
                            u,
                            Some(fd.span),
                        ));
                    }

                    // E0504: symbol clash across the build.
                    if fd.abi == "C" && is_valid_c_symbol(&fd.symbol) {
                        let sig = (
                            r.params.iter().map(|(_, t)| canonical_type(t)).collect::<Vec<_>>(),
                            canonical_type(&r.ret_type),
                        );
                        if let Some((prev_mod, prev_r, prev_sig)) = symbols.get(&fd.symbol) {
                            if *prev_sig != sig {
                                diags.push(make_diag(
                                    E0504,
                                    &m.name,
                                    &r.name,
                                    "foreign_symbol_clash",
                                    format!(
                                        "{E0504}: foreign symbol {:?} in `{}.{}` clashes with `{}.{}` (different signatures) (§11.7)",
                                        fd.symbol, m.name, r.name, prev_mod, prev_r
                                    ),
                                    u,
                                    Some(fd.span),
                                ));
                            }
                        } else {
                            symbols.insert(fd.symbol.clone(), (m.name.clone(), r.name.clone(), sig));
                        }
                    }

                    // E0505: uncompilable ensure without `trusted`.
                    for (label, expr) in &r.ensures {
                        if !r.trusted.iter().any(|t| t == label)
                            && !is_compilable_ensure(expr, &m.name, &specify_info)
                        {
                            diags.push(make_diag(
                                E0505,
                                &m.name,
                                &r.name,
                                label,
                                format!(
                                    "{E0505}: `ensure` clause `{label}` on foreign routine `{}.{}` cannot be compiled to a runtime C check (it uses ghost symbols, a quantifier, or `+ - * / % << >>` or negation, whose unbounded meaning 64-bit C does not compute); rewrite it or mark it `trusted {label}: ...` (§11.7)",
                                    m.name, r.name
                                ),
                                u,
                                None,
                            ));
                        }
                    }
                }
            }
        }
    }

    check_exports(units, &specify_info, &symbols, &mut diags);

    // E0507: foreign routine called inside any contract or ghost code.
    if !foreign_routines.is_empty() {
        for u in units {
            for m in &u.ast.modules {
                check_module_ghost_uses(u, m, &foreign_routines, &mut diags);
            }
        }
    }

    // §11.1 for N2: an effectful (`IO[A]`) foreign routine may be declared in a
    // `functions` module, so, unlike other `IO` routines, other modules can name it.
    // A call is permitted only where an `IO` action may run: in an `IO` position of a
    // `program` routine that returns `IO`.
    if !effectful_foreign.is_empty() {
        for u in units {
            for m in &u.ast.modules {
                check_module_effectful_calls(u, m, &effectful_foreign, &mut diags);
            }
        }
    }

    diags
}

/// The checks of `export "C" "<symbol>"` (G.9, X1, X4, X7): an exported routine is in a
/// `feature` section of a `functions` module with no type parameters, has a body and no `IO`,
/// takes and gives types that cross, has a C symbol used nowhere else in the build, and each
/// of its `require` clauses compiles to a C check or is `trusted`.
fn check_exports(units: &[SourceUnit], info: &SpecifyInfo, foreign: &Symbols, diags: &mut Vec<Diagnostic>) {
    let mut seen: BTreeMap<String, (String, String)> = BTreeMap::new();
    for u in units {
        for m in &u.ast.modules {
            let sections: [(&str, &[(crate::Visibility, RoutineDecl)]); 3] =
                [("create", &m.create_routines), ("feature", &m.feature_routines), ("specify", &m.specify_routines)];
            for (sec_name, routines) in sections {
                for (_, r) in routines {
                    let Some(ex) = &r.export else { continue };
                    // Located by the word: the main build's parser has no line numbers.
                    let diag = |rule: &'static str, tag: &str, message: String| {
                        make_diag(rule, &m.name, &r.name, tag, message, u, None)
                    };
                    let place = if m.kind != ModuleKind::Functions {
                        Some("outside a `functions` module")
                    } else if sec_name != "feature" {
                        Some("outside a `feature` section")
                    } else if !r.type_params.is_empty() || !m.type_params.is_empty() {
                        Some("with type parameters")
                    } else if r.foreign.is_some() {
                        Some("on a `foreign` routine, which has no Gardel body to export")
                    } else if unwrap_io_type(&r.ret_type).is_some() {
                        Some("on a routine of `IO`, which needs the event loop a library does not have")
                    } else {
                        None
                    };
                    if let Some(why) = place {
                        diags.push(diag(
                            E0503,
                            "export",
                            format!(
                                "{E0503}: `export \"C\"` on `{}.{}` is {why}; only a routine of a `feature` section of a `functions` module, with no type parameters and no `IO`, can be exported (§11.7, Export)",
                                m.name, r.name
                            ),
                        ));
                    }
                    if ex.abi != "C" {
                        diags.push(diag(
                            E0508,
                            "export",
                            format!("{E0508}: `{}.{}` is exported with ABI {:?}; only \"C\" is supported (§11.7, Export)", m.name, r.name, ex.abi),
                        ));
                    } else if !is_valid_c_symbol(&ex.symbol) {
                        let detail = if ex.symbol.starts_with("gardel_") {
                            "starts with reserved prefix `gardel_`"
                        } else if let Some(why) = reserved_c_name(&ex.symbol) {
                            why
                        } else {
                            "is not a valid C identifier `[A-Za-z_][A-Za-z0-9_]*`"
                        };
                        diags.push(diag(
                            E0508,
                            "export",
                            format!("{E0508}: exported symbol {:?} of `{}.{}` {detail} (§11.7, Export)", ex.symbol, m.name, r.name),
                        ));
                    } else if let Some((pm, pr, _)) = foreign.get(&ex.symbol) {
                        diags.push(diag(
                            E0504,
                            "export",
                            format!(
                                "{E0504}: exported symbol {:?} of `{}.{}` is also the foreign symbol of `{pm}.{pr}` (§11.7, Export)",
                                ex.symbol, m.name, r.name
                            ),
                        ));
                    } else if let Some((pm, pr)) = seen.get(&ex.symbol) {
                        diags.push(diag(
                            E0504,
                            "export",
                            format!(
                                "{E0504}: exported symbol {:?} of `{}.{}` is also exported by `{pm}.{pr}`; each export needs its own symbol (§11.7, Export)",
                                ex.symbol, m.name, r.name
                            ),
                        ));
                    } else {
                        seen.insert(ex.symbol.clone(), (m.name.clone(), r.name.clone()));
                    }
                    for (pname, pty) in &r.params {
                        if !is_exportable_type(pty) {
                            diags.push(diag(
                                E0501,
                                pname,
                                format!(
                                    "{E0501}: parameter `{pname}: {pty}` of exported routine `{}.{}` cannot cross the C ABI; an export takes NAT, U64, I64, F64, BOOL, CHAR, BYTES or STRING: encode anything else as BYTES (§11.7, Export)",
                                    m.name, r.name
                                ),
                            ));
                        }
                    }
                    if unwrap_io_type(&r.ret_type).is_none() && !is_exportable_type(&r.ret_type) {
                        diags.push(diag(
                            E0501,
                            "return_type",
                            format!(
                                "{E0501}: result `{}` of exported routine `{}.{}` cannot cross the C ABI; an export gives NAT, U64, I64, F64, BOOL, CHAR, BYTES or STRING: encode anything else as BYTES (§11.7, Export)",
                                r.ret_type, m.name, r.name
                            ),
                        ));
                    }
                    for (label, expr) in &r.requires {
                        if !r.trusted_requires.iter().any(|t| t == label) && !is_compilable_ensure(expr, &m.name, info) {
                            diags.push(make_diag(
                                E0511,
                                &m.name,
                                &r.name,
                                label,
                                format!(
                                    "{E0511}: `require` clause `{label}` of exported routine `{}.{}` cannot be compiled to a check at entry (it uses ghost symbols, a quantifier, or `+ - * / % << >>` or negation, whose unbounded meaning 64-bit C does not compute); rewrite it or mark it `trusted {label}: ...`, which makes it the caller's duty (§11.7, Export)",
                                    m.name, r.name
                                ),
                                u,
                                None,
                            ));
                        }
                    }
                }
            }
        }
    }
}

/// `E0510`, `E0508` and `E0504` for a `foreign handle` declaration (§11.7, Handles).
fn check_handle_decl(
    u: &SourceUnit,
    m: &ModuleDecl,
    h: &crate::ForeignDecl,
    symbols: &mut Symbols,
    diags: &mut Vec<Diagnostic>,
) {
    let has_fields = match &m.repr {
        crate::ReprKind::Product(fs) => !fs.is_empty(),
        crate::ReprKind::Sum(_) => true,
    };
    let problem = if m.repr_vis != crate::Visibility::None {
        Some("its representation must be `{NONE}`")
    } else if has_fields {
        Some("the module may have no fields or variants")
    } else if m.satisfies.is_some() {
        Some("a handle satisfies no concept: two handles cannot be compared")
    } else if !m.type_params.is_empty() {
        Some("a handle type has no type parameters")
    } else {
        None
    };
    if let Some(why) = problem {
        diags.push(make_diag(
            E0510,
            &m.name,
            &m.name,
            "foreign_handle_invalid",
            format!("{E0510}: `foreign handle` in `{}`: {why} (§11.7, Handles)", m.name),
            u,
            Some(h.span),
        ));
    }
    if !is_valid_c_symbol(&h.symbol) {
        let detail = reserved_c_name(&h.symbol).unwrap_or("is not a valid C identifier `[A-Za-z_][A-Za-z0-9_]*`");
        diags.push(make_diag(
            E0508,
            &m.name,
            &m.name,
            "foreign_symbol_invalid",
            format!("{E0508}: release symbol {:?} of handle `{}` {detail} (§11.7)", h.symbol, m.name),
            u,
            Some(h.span),
        ));
        return;
    }
    // A release symbol is `void sym(void *)`: two handles may share one, nothing else may.
    let sig = (vec!["void*".to_string()], "release".to_string());
    match symbols.get(&h.symbol) {
        Some((prev_mod, prev_r, prev_sig)) if *prev_sig != sig => diags.push(make_diag(
            E0504,
            &m.name,
            &m.name,
            "foreign_symbol_clash",
            format!(
                "{E0504}: release symbol {:?} of handle `{}` clashes with `{prev_mod}.{prev_r}` (different signatures) (§11.7)",
                h.symbol, m.name
            ),
            u,
            Some(h.span),
        )),
        Some(_) => {}
        None => {
            symbols.insert(h.symbol.clone(), (m.name.clone(), "release".to_string(), sig));
        }
    }
}

pub(crate) const IO_BOUNDARY: &str = "Phase 4 (IO Boundary Violation)";

fn check_module_effectful_calls(
    u: &SourceUnit,
    m: &ModuleDecl,
    effectful: &HashSet<(String, String)>,
    diags: &mut Vec<Diagnostic>,
) {
    for (_, r) in m.create_routines.iter().chain(&m.feature_routines) {
        if r.foreign.is_some() {
            continue;
        }
        let allowed = m.kind == ModuleKind::Program
            && (unwrap_io_type(&r.ret_type).is_some()
                || strip_prelude_qual(&r.ret_type) == "IO");
        let mut hits: Vec<(String, String)> = Vec::new();
        for s in &r.stmts {
            if let Stmt::Let(_, e) = s {
                find_effectful_calls(e, false, &m.name, effectful, &mut hits);
            }
        }
        find_effectful_calls(&r.body, allowed, &m.name, effectful, &mut hits);
        for (fmod, fname) in hits {
            let message = if !allowed {
                format!(
                    "{IO_BOUNDARY}: routine `{}.{}` calls the effectful foreign routine `{fmod}.{fname}`; an `IO` foreign routine may be called only inside `with IO` in a `program` routine that returns `IO` (§11.1, §11.7)",
                    m.name, r.name
                )
            } else {
                format!(
                    "{IO_BOUNDARY}: the effectful foreign routine `{fmod}.{fname}` is called inside an expression in `{}.{}`; sequence it inside `with IO`, as `x <- {fmod}.{fname}(...)` or as an action of its own (§11.2, §11.7)",
                    m.name, r.name
                )
            };
            diags.push(make_diag(
                IO_BOUNDARY,
                &m.name,
                &r.name,
                "foreign_io_call",
                message,
                u,
                None,
            ));
        }
    }
}

/// Collects calls of effectful foreign routines that are not in an `IO` position.
/// `io_pos` is true where an `IO` action may stand: a `with IO` statement or result,
/// and the branches of an `if` or `match` in such a position. A routine that may not
/// perform `IO` at all is walked with `io_pos` false, so every call in it is a hit.
fn find_effectful_calls(
    expr: &Expr,
    io_pos: bool,
    current_mod: &str,
    effectful: &HashSet<(String, String)>,
    hits: &mut Vec<(String, String)>,
) {
    let rec = |e: &Expr, pos: bool, hits: &mut Vec<(String, String)>| {
        find_effectful_calls(e, pos, current_mod, effectful, hits);
    };
    let stmts = |ss: &[Stmt], hits: &mut Vec<(String, String)>| {
        for s in ss {
            if let Stmt::Let(_, e) = s {
                find_effectful_calls(e, false, current_mod, effectful, hits);
            }
        }
    };
    let callee: Option<(String, String)> = match expr {
        Expr::Var(name) | Expr::Call(name, _) => Some((current_mod.to_string(), name.clone())),
        Expr::MethodCall(recv, name, _) => match &**recv {
            Expr::Var(target) => Some((target.clone(), name.clone())),
            _ => None,
        },
        _ => None,
    };
    if let Some(key) = callee {
        if !io_pos && effectful.contains(&key) {
            hits.push(key);
        }
    }
    match expr {
        Expr::Int(_)
        | Expr::Float(_)
        | Expr::Char(_)
        | Expr::Unit
        | Expr::Bool(_)
        | Expr::Str(_)
        | Expr::Var(_) => {}
        // Quantifiers are ghost code, covered by `E0507`.
        Expr::Forall(..) | Expr::Exists(..) => {}
        Expr::UnaryNot(e) | Expr::UnaryNeg(e) => rec(e, false, hits),
        Expr::BinOp(_, l, r) => {
            rec(l, false, hits);
            rec(r, false, hits);
        }
        Expr::Call(_, args) => {
            for a in args {
                rec(a, false, hits);
            }
        }
        Expr::MethodCall(recv, _, args) => {
            rec(recv, false, hits);
            for a in args {
                rec(a, false, hits);
            }
        }
        Expr::If(c, ts, tb, es, eb) => {
            rec(c, false, hits);
            stmts(ts, hits);
            rec(tb, io_pos, hits);
            stmts(es, hits);
            rec(eb, io_pos, hits);
        }
        Expr::Match(s, cases) => {
            rec(s, false, hits);
            for c in cases {
                stmts(&c.stmts, hits);
                rec(&c.body, io_pos, hits);
            }
        }
        Expr::RecordLit(fs) => {
            for (_, e) in fs {
                rec(e, false, hits);
            }
        }
        Expr::RecordUpdate(base, fs) => {
            rec(base, false, hits);
            for (_, e) in fs {
                rec(e, false, hits);
            }
        }
        Expr::TupleLit(es) => {
            for e in es {
                rec(e, false, hits);
            }
        }
        Expr::WithIo(io_stmts, tail) => {
            for st in io_stmts {
                match st {
                    IoStmt::Bind(_, e) | IoStmt::Action(e) => rec(e, io_pos, hits),
                }
            }
            rec(tail, io_pos, hits);
        }
        Expr::Lambda(_, _, ss, body) => {
            stmts(ss, hits);
            rec(body, false, hits);
        }
    }
}

fn check_module_ghost_uses(
    u: &SourceUnit,
    m: &ModuleDecl,
    foreign_routines: &HashSet<(String, String)>,
    diags: &mut Vec<Diagnostic>,
) {
    let mut check_ghost_expr = |routine: &str, tag: &str, expr: &Expr| {
        let mut hits = Vec::new();
        find_foreign_calls(expr, &m.name, foreign_routines, &mut hits);
        for (fmod, fname) in hits {
            diags.push(make_diag(
                E0507,
                &m.name,
                routine,
                tag,
                format!(
                    "{E0507}: foreign routine `{fmod}.{fname}` cannot be called in contract or ghost code (`{}.{routine}`) (§11.7)",
                    m.name
                ),
                u,
                None,
            ));
        }
    };

    for (tag, inv) in &m.invariants {
        check_ghost_expr("invariant", tag, inv);
    }

    for (_, r) in m.create_routines.iter().chain(&m.feature_routines) {
        for (tag, e) in &r.requires {
            check_ghost_expr(&r.name, tag, e);
        }
        for (tag, e) in &r.ensures {
            check_ghost_expr(&r.name, tag, e);
        }
        for e in &r.variant {
            check_ghost_expr(&r.name, "variant", e);
        }
        check_exec_stmts_for_ghost_calls(&r.stmts, &r.name, &mut check_ghost_expr);
        check_exec_expr_for_ghost_calls(&r.body, &r.name, &mut check_ghost_expr);
    }

    for (_, r) in &m.specify_routines {
        for (tag, e) in &r.requires {
            check_ghost_expr(&r.name, tag, e);
        }
        for (tag, e) in &r.ensures {
            check_ghost_expr(&r.name, tag, e);
        }
        for e in &r.variant {
            check_ghost_expr(&r.name, "variant", e);
        }
        for s in &r.stmts {
            if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = s {
                check_ghost_expr(&r.name, "specify", e);
            }
        }
        check_ghost_expr(&r.name, "specify", &r.body);
    }

    for (_, law) in &m.specify_laws {
        for (tag, e) in &law.requires {
            check_ghost_expr(&law.name, tag, e);
        }
        for (tag, e) in &law.ensures {
            check_ghost_expr(&law.name, tag, e);
        }
        for e in &law.triggers {
            check_ghost_expr(&law.name, "trigger", e);
        }
        for e in &law.variant {
            check_ghost_expr(&law.name, "variant", e);
        }
        for s in &law.stmts {
            if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = s {
                check_ghost_expr(&law.name, "law", e);
            }
        }
        if let Some(body) = &law.body {
            check_ghost_expr(&law.name, "law", body);
        }
    }
}

fn check_exec_stmts_for_ghost_calls<F: FnMut(&str, &str, &Expr)>(
    stmts: &[Stmt],
    routine: &str,
    check_ghost: &mut F,
) {
    for s in stmts {
        match s {
            Stmt::Check(tag, e) | Stmt::Assume(tag, e) => check_ghost(routine, tag, e),
            Stmt::Let(_, e) => check_exec_expr_for_ghost_calls(e, routine, check_ghost),
            Stmt::Reveal(_) | Stmt::LetType(_, _) => {}
        }
    }
}

fn check_exec_expr_for_ghost_calls<F: FnMut(&str, &str, &Expr)>(
    expr: &Expr,
    routine: &str,
    check_ghost: &mut F,
) {
    match expr {
        Expr::Int(_)
        | Expr::Float(_)
        | Expr::Char(_)
        | Expr::Unit
        | Expr::Bool(_)
        | Expr::Str(_)
        | Expr::Var(_) => {}
        Expr::UnaryNot(e) | Expr::UnaryNeg(e) => {
            check_exec_expr_for_ghost_calls(e, routine, check_ghost);
        }
        Expr::BinOp(_, l, r) => {
            check_exec_expr_for_ghost_calls(l, routine, check_ghost);
            check_exec_expr_for_ghost_calls(r, routine, check_ghost);
        }
        Expr::Call(_, args) => {
            for a in args {
                check_exec_expr_for_ghost_calls(a, routine, check_ghost);
            }
        }
        Expr::MethodCall(recv, _, args) => {
            check_exec_expr_for_ghost_calls(recv, routine, check_ghost);
            for a in args {
                check_exec_expr_for_ghost_calls(a, routine, check_ghost);
            }
        }
        Expr::If(c, ts, tb, es, eb) => {
            check_exec_expr_for_ghost_calls(c, routine, check_ghost);
            check_exec_stmts_for_ghost_calls(ts, routine, check_ghost);
            check_exec_expr_for_ghost_calls(tb, routine, check_ghost);
            check_exec_stmts_for_ghost_calls(es, routine, check_ghost);
            check_exec_expr_for_ghost_calls(eb, routine, check_ghost);
        }
        Expr::Match(s, cases) => {
            check_exec_expr_for_ghost_calls(s, routine, check_ghost);
            for c in cases {
                check_exec_stmts_for_ghost_calls(&c.stmts, routine, check_ghost);
                check_exec_expr_for_ghost_calls(&c.body, routine, check_ghost);
            }
        }
        Expr::RecordLit(fs) => {
            for (_, e) in fs {
                check_exec_expr_for_ghost_calls(e, routine, check_ghost);
            }
        }
        Expr::RecordUpdate(base, fs) => {
            check_exec_expr_for_ghost_calls(base, routine, check_ghost);
            for (_, e) in fs {
                check_exec_expr_for_ghost_calls(e, routine, check_ghost);
            }
        }
        Expr::TupleLit(es) => {
            for e in es {
                check_exec_expr_for_ghost_calls(e, routine, check_ghost);
            }
        }
        Expr::Forall(_, _, body) | Expr::Exists(_, _, body) => {
            check_ghost(routine, "quantifier", body);
        }
        Expr::WithIo(stmts, tail) => {
            for st in stmts {
                match st {
                    IoStmt::Bind(_, e) | IoStmt::Action(e) => {
                        check_exec_expr_for_ghost_calls(e, routine, check_ghost);
                    }
                }
            }
            check_exec_expr_for_ghost_calls(tail, routine, check_ghost);
        }
        Expr::Lambda(_, _, stmts, body) => {
            check_exec_stmts_for_ghost_calls(stmts, routine, check_ghost);
            check_exec_expr_for_ghost_calls(body, routine, check_ghost);
        }
    }
}

fn find_foreign_calls(
    expr: &Expr,
    current_mod: &str,
    foreign_routines: &HashSet<(String, String)>,
    hits: &mut Vec<(String, String)>,
) {
    match expr {
        Expr::Int(_)
        | Expr::Float(_)
        | Expr::Char(_)
        | Expr::Unit
        | Expr::Bool(_)
        | Expr::Str(_) => {}
        Expr::Var(name) => {
            if foreign_routines.contains(&(current_mod.to_string(), name.clone())) {
                hits.push((current_mod.to_string(), name.clone()));
            }
        }
        Expr::UnaryNot(e) | Expr::UnaryNeg(e) => {
            find_foreign_calls(e, current_mod, foreign_routines, hits);
        }
        Expr::BinOp(_, l, r) => {
            find_foreign_calls(l, current_mod, foreign_routines, hits);
            find_foreign_calls(r, current_mod, foreign_routines, hits);
        }
        Expr::Call(name, args) => {
            if foreign_routines.contains(&(current_mod.to_string(), name.clone())) {
                hits.push((current_mod.to_string(), name.clone()));
            }
            for a in args {
                find_foreign_calls(a, current_mod, foreign_routines, hits);
            }
        }
        Expr::MethodCall(recv, name, args) => {
            if let Expr::Var(target_mod) = &**recv {
                if foreign_routines.contains(&(target_mod.clone(), name.clone())) {
                    hits.push((target_mod.clone(), name.clone()));
                }
            }
            find_foreign_calls(recv, current_mod, foreign_routines, hits);
            for a in args {
                find_foreign_calls(a, current_mod, foreign_routines, hits);
            }
        }
        Expr::If(c, ts, tb, es, eb) => {
            find_foreign_calls(c, current_mod, foreign_routines, hits);
            for s in ts {
                if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = s {
                    find_foreign_calls(e, current_mod, foreign_routines, hits);
                }
            }
            find_foreign_calls(tb, current_mod, foreign_routines, hits);
            for s in es {
                if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = s {
                    find_foreign_calls(e, current_mod, foreign_routines, hits);
                }
            }
            find_foreign_calls(eb, current_mod, foreign_routines, hits);
        }
        Expr::Match(s, cases) => {
            find_foreign_calls(s, current_mod, foreign_routines, hits);
            for c in cases {
                for st in &c.stmts {
                    if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = st {
                        find_foreign_calls(e, current_mod, foreign_routines, hits);
                    }
                }
                find_foreign_calls(&c.body, current_mod, foreign_routines, hits);
            }
        }
        Expr::RecordLit(fs) => {
            for (_, e) in fs {
                find_foreign_calls(e, current_mod, foreign_routines, hits);
            }
        }
        Expr::RecordUpdate(base, fs) => {
            find_foreign_calls(base, current_mod, foreign_routines, hits);
            for (_, e) in fs {
                find_foreign_calls(e, current_mod, foreign_routines, hits);
            }
        }
        Expr::TupleLit(es) => {
            for e in es {
                find_foreign_calls(e, current_mod, foreign_routines, hits);
            }
        }
        Expr::Forall(_, _, body) | Expr::Exists(_, _, body) => {
            find_foreign_calls(body, current_mod, foreign_routines, hits);
        }
        Expr::WithIo(stmts, tail) => {
            for st in stmts {
                match st {
                    IoStmt::Bind(_, e) | IoStmt::Action(e) => {
                        find_foreign_calls(e, current_mod, foreign_routines, hits);
                    }
                }
            }
            find_foreign_calls(tail, current_mod, foreign_routines, hits);
        }
        Expr::Lambda(_, _, stmts, body) => {
            for st in stmts {
                if let Stmt::Let(_, e) | Stmt::Check(_, e) | Stmt::Assume(_, e) = st {
                    find_foreign_calls(e, current_mod, foreign_routines, hits);
                }
            }
            find_foreign_calls(body, current_mod, foreign_routines, hits);
        }
    }
}

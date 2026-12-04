//! Name resolution, before any Boogie is generated (spec §4.2).
//!
//! Every name in a run must mean something: a module, a type, a routine, a constructor or a
//! variable. Without this pass an undefined name reaches Boogie, which reports it against a
//! temporary file. A private member of another module is refused here too (`E0113`), since
//! the visibility rules of `check_visibility_and_semantics` see one module at a time.
//!
//! A receiver's type is followed through parameters, `let`s, routine results with their type
//! arguments, `if`, `match`, pattern bindings and constructor calls. A member on a receiver of
//! unknown type is refused only when every module declaring it hides it from here. Otherwise
//! the verifier, which knows the target, refuses a private one, and a failure there is reported
//! by the `E0199` backstop in `parse_boogie_output`.

use super::*;

pub(crate) const BUILTIN_TYPES: &[&str] = &[
    "U64", "NAT", "I64", "INT", "F64", "BOOL", "CHAR", "UNIT", "EXIT_CODE", "MATH_INT", "LIST",
    "TUPLE", "IO",
];

static ANY_VISIBILITY: Visibility = Visibility::Any;

/// The integer types, among which a value may pass where its range allows (§3). `EXIT_CODE` is
/// an alias of `U64`.
const NUMBER_TYPES: &[&str] = &["U64", "NAT", "I64", "INT", "MATH_INT", "EXIT_CODE"];

/// The type `arg_type` gives an integer literal, which no source can spell.
const LITERAL_NUMBER: &str = "#number";

/// The fields of a product representation, by name, each with its type where it is settled.
type FieldTypes = Vec<(String, Option<String>)>;

struct Member<'a> {
    vis: &'a Visibility,
    /// Declared parameters, or `None` when the count does not decide a call: a field, a name
    /// declared twice, or a routine returning a function.
    arity: Option<usize>,
    /// The declared parameters of a routine declared once, for typing its arguments.
    params: Option<&'a [(String, String)]>,
    ret: Option<&'a str>,
    /// The routine's own type parameters, which a receiver's type says nothing about.
    type_params: &'a [String],
    /// Laws state facts, and may be invoked as lemmas from anywhere.
    is_law: bool,
    /// A routine whose verified form takes a receiver `Current`: a `feature` of a `module`,
    /// or a `specify` routine of one with a representation. It cannot be called as `M.f(..)`.
    needs_instance: bool,
}

struct Universe<'a> {
    modules: HashMap<&'a str, &'a ModuleDecl>,
    members: HashMap<&'a str, HashMap<&'a str, Member<'a>>>,
    concepts: &'a HashMap<String, ConceptDecl>,
    /// Constructor name -> user modules declaring it.
    user_ctors: HashMap<&'a str, Vec<&'a str>>,
    prelude_ctors: HashSet<&'a str>,
}

fn all_caps(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn starts_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn ctor_names(m: &ModuleDecl) -> Vec<&str> {
    match &m.repr {
        ReprKind::Sum(variants) => variants.iter().map(|v| v.name.as_str()).collect(),
        ReprKind::Product(_) => Vec::new(),
    }
}

/// A module's type parameters mapped to the arguments of a use of its type.
fn type_arg_map(params: &[String], args: &[&str]) -> HashMap<String, String> {
    params.iter().cloned().zip(args.iter().map(ToString::to_string)).collect()
}

fn add_member<'a>(table: &mut HashMap<&'a str, Member<'a>>, name: &'a str, member: Member<'a>) {
    table
        .entry(name)
        .and_modify(|old| {
            if old.arity != member.arity {
                old.arity = None;
            }
            old.params = None;
            old.needs_instance = false;
        })
        .or_insert(member);
}

fn routine_member<'a>(vis: &'a Visibility, r: &'a RoutineDecl) -> Member<'a> {
    let returns_function = r.ret_type.contains("->");
    Member {
        vis,
        arity: (!returns_function).then_some(r.params.len()),
        params: (!returns_function).then_some(r.params.as_slice()),
        ret: Some(&r.ret_type),
        type_params: &r.type_params,
        is_law: false,
        needs_instance: false,
    }
}

fn add_concept_members<'a>(
    table: &mut HashMap<&'a str, Member<'a>>,
    name: &str,
    concepts: &'a HashMap<String, ConceptDecl>,
    seen: &mut HashSet<String>,
) {
    if !seen.insert(name.to_string()) {
        return;
    }
    let Some(c) = concepts.get(name) else { return };
    for s in &c.signatures {
        table.entry(&s.name).or_insert(Member {
            vis: &ANY_VISIBILITY,
            arity: None,
            params: None,
            ret: Some(&s.ret_type),
            type_params: &[],
            is_law: false,
            needs_instance: false,
        });
    }
    for r in &c.default_routines {
        table.entry(&r.name).or_insert(Member {
            vis: &ANY_VISIBILITY,
            arity: None,
            params: None,
            ret: Some(&r.ret_type),
            type_params: &r.type_params,
            is_law: false,
            needs_instance: false,
        });
    }
    for l in &c.laws {
        table.entry(&l.name).or_insert(Member {
            vis: &ANY_VISIBILITY,
            arity: None,
            params: None,
            ret: None,
            type_params: &[],
            is_law: true,
            needs_instance: false,
        });
    }
    for parent in &c.refines {
        add_concept_members(table, parent, concepts, seen);
    }
}

fn members_of<'a>(
    m: &'a ModuleDecl,
    concepts: &'a HashMap<String, ConceptDecl>,
) -> HashMap<&'a str, Member<'a>> {
    let mut table = HashMap::new();
    if let ReprKind::Product(fields) = &m.repr {
        for (f, t) in fields {
            add_member(
                &mut table,
                f,
                Member { vis: &m.repr_vis, arity: None, params: None, ret: Some(t), type_params: &[], is_law: false, needs_instance: false },
            );
        }
    }
    let is_module = m.kind == ModuleKind::Module;
    let specify_current = is_module && !matches!(&m.repr, ReprKind::Product(fields) if fields.is_empty());
    let sections = [(&m.create_routines, false), (&m.feature_routines, is_module), (&m.specify_routines, specify_current)];
    for (routines, needs_instance) in sections {
        for (vis, r) in routines {
            add_member(&mut table, &r.name, Member { needs_instance, ..routine_member(vis, r) });
        }
    }
    for (vis, l) in &m.specify_laws {
        add_member(
            &mut table,
            &l.name,
            Member { vis, arity: Some(l.params.len()), params: None, ret: None, type_params: &[], is_law: true, needs_instance: false },
        );
    }
    if let Some(sat) = &m.satisfies {
        let mut seen = HashSet::new();
        for c in &sat.concepts {
            add_concept_members(&mut table, c, concepts, &mut seen);
        }
    }
    table
}

impl<'a> Universe<'a> {
    fn new(
        user: &'a [SourceUnit],
        prelude: &'a [ModuleDecl],
        concepts: &'a HashMap<String, ConceptDecl>,
    ) -> Self {
        let mut u = Universe {
            modules: HashMap::new(),
            members: HashMap::new(),
            concepts,
            user_ctors: HashMap::new(),
            prelude_ctors: HashSet::new(),
        };
        for m in prelude {
            u.modules.insert(&m.name, m);
            u.members.insert(&m.name, members_of(m, concepts));
            u.prelude_ctors.extend(ctor_names(m));
        }
        for m in user.iter().flat_map(|unit| &unit.ast.modules) {
            u.modules.insert(&m.name, m);
            u.members.insert(&m.name, members_of(m, concepts));
            for c in ctor_names(m) {
                u.user_ctors.entry(c).or_default().push(&m.name);
            }
        }
        u
    }

    fn knows_type(&self, name: &str) -> bool {
        BUILTIN_TYPES.contains(&name)
            || self.modules.contains_key(name)
            || self.concepts.contains_key(name)
    }

    fn member(&self, module: &str, name: &str) -> Option<&Member<'a>> {
        self.members.get(module)?.get(name)
    }
}

struct Walker<'a, 'u> {
    universe: &'u Universe<'a>,
    module: &'a ModuleDecl,
    unit: &'a SourceUnit,
    routine: String,
    type_params: Vec<String>,
    /// Names in scope, innermost last, with their type when it is known.
    scope: Vec<(String, Option<String>)>,
    /// The declared type of the `let` that comes next.
    let_type: Option<String>,
    /// The routine's result type, while the walk is at a value the routine returns: its body,
    /// or a branch of an `if` or `match` there.
    result_want: Option<String>,
    diags: &'u mut Vec<Diagnostic>,
    reported: &'u mut HashSet<(&'static str, String, String)>,
}

impl<'a> Walker<'a, '_> {
    fn report(&mut self, rule: &'static str, name: &str, message: String) {
        if !self.reported.insert((rule, name.to_string(), self.routine.clone())) {
            return;
        }
        let tag = rule.split_once(": ").map_or(rule, |(_, t)| t).to_string();
        let span = self.span_of(name);
        self.diags.push(
            Diagnostic::basic("error", rule, self.routine.clone(), tag, format!("{rule}: {message}"))
                .with_module(&self.module.name)
                .with_ai_context(span, Vec::new(), BTreeMap::new(), Vec::new()),
        );
    }

    /// Where `name` is first used in the current routine, not in the file.
    fn span_of(&self, name: &str) -> Span {
        let name = resolve::source_spelling(name);
        let lines: Vec<&str> = self.unit.src.lines().collect();
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let header = lines.iter().position(|l| {
            l.trim_start()
                .strip_prefix(self.routine.as_str())
                .is_some_and(|rest| rest.starts_with(['(', ':', '[']))
        });
        for (idx, line) in lines.iter().enumerate().skip(header.unwrap_or(0)) {
            for (col, _) in line.match_indices(name) {
                let before = line[..col].chars().next_back();
                let after = line[col + name.len()..].chars().next();
                if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
                    return Span {
                        file: self.unit.path.clone(),
                        line: idx + 1,
                        column: col + 1,
                        end_line: idx + 1,
                        end_column: col + name.len(),
                    };
                }
            }
        }
        locate_span(&self.unit.src, &self.unit.path, name, &self.routine)
    }

    fn in_scope(&self, name: &str) -> bool {
        self.scope.iter().any(|(n, _)| n == name)
    }

    fn check_type(&mut self, ty: &str) {
        for tok in type_tokens(ty) {
            if !all_caps(tok)
                || self.type_params.iter().any(|t| t == tok)
                || self.universe.knows_type(tok)
            {
                continue;
            }
            self.report(
                "E0107: unknown_type",
                tok,
                format!("type `{tok}` is not declared in this run, the prelude or `{}`", self.module.name),
            );
        }
    }

    fn check_ctor(&mut self, name: &str) {
        if ctor_names(self.module).contains(&name) {
            return;
        }
        let owners = self.universe.user_ctors.get(name).cloned().unwrap_or_default();
        if owners.len() > 1 {
            self.report(
                "E0112: ambiguous_constructor",
                name,
                format!(
                    "constructor `{name}` is declared in `{}`, and `{}` cannot tell them apart. Constructors resolve by name alone, so rename one of them",
                    owners.join("`, `"),
                    self.module.name
                ),
            );
        } else if owners.is_empty() && !self.universe.prelude_ctors.contains(name) {
            self.report(
                "E0109: unknown_constructor",
                name,
                format!("constructor `{name}` is not declared by any module in this run or the prelude"),
            );
        } else if let Some(owner) = self.ctor_owner(name, &owners) {
            // Building or matching one would open a representation, and with it the invariant.
            if self.is_hidden(&owner.repr_vis) {
                self.report(
                    "E0113: hidden_member",
                    name,
                    format!(
                        "the representation of `{}` is not exported to `{}`, so `{name}` cannot be built or matched here",
                        owner.name, self.module.name
                    ),
                );
            }
        }
    }

    fn ctor_owner(&self, name: &str, user_owners: &[&str]) -> Option<&'a ModuleDecl> {
        if let Some(owner) = user_owners.first() {
            return self.universe.modules.get(owner).copied();
        }
        self.universe.modules.values().copied().find(|m| ctor_names(m).contains(&name))
    }

    fn check_pattern(&mut self, p: &Pattern) {
        match p {
            Pattern::Variant(c, subs) => {
                self.check_ctor(c);
                for s in subs {
                    self.check_pattern(s);
                }
            }
            Pattern::Tuple(subs) => {
                for s in subs {
                    self.check_pattern(s);
                }
            }
            Pattern::Wildcard | Pattern::Bind(_) | Pattern::Lit(_) => {}
        }
    }

    /// `let v: declared = e`. A literal has no type of its own, so it is checked against the
    /// declared one. A type that cannot be told here is left to the back ends, which build
    /// the value at the declared type or fail.
    fn check_let_type(&mut self, v: &str, declared: &str, e: &Expr) {
        let fits = |n: u128| match declared {
            "U64" => n <= u128::from(u64::MAX),
            "I64" => n <= i64::MAX.unsigned_abs().into(),
            _ => matches!(declared, "NAT" | "F64"),
        };
        let found = match e {
            Expr::Int(n) if fits(*n) => return,
            Expr::UnaryNeg(x) if declared == "I64" && matches!(**x, Expr::Int(_)) => return,
            Expr::Int(_) | Expr::UnaryNeg(_) => "this number".to_string(),
            Expr::Bool(_) => "BOOL".to_string(),
            Expr::Char(_) => "CHAR".to_string(),
            other => match self.type_of(other) {
                Some(t) => t,
                None => return,
            },
        };
        let plain = |t: &str| t.split_whitespace().collect::<String>();
        if plain(&found) != plain(declared) {
            self.report(
                "E0116: let_type_mismatch",
                v,
                format!("`{v}` is declared `{declared}`, and its value is `{found}`"),
            );
        }
    }

    /// The type of `e` when parameters, `let`s and routine results can tell it.
    fn type_of(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Var(v) if v == "Current" && !self.in_scope("Current") => {
                Some(module_self_type(self.module))
            }
            // A constructor of no fields, such as `None` or `Fine`.
            Expr::Var(v) if !self.in_scope(v) && starts_upper(v) && !all_caps(v) => self.ctor_type(v, &[]),
            Expr::Var(v) => self.scope.iter().rev().find(|(n, _)| n == v).and_then(|(_, t)| t.clone()),
            Expr::Str(_) => Some("STRING".to_string()),
            Expr::Call(f, args) if !self.in_scope(f) && starts_upper(f) => self.ctor_type(f, args),
            Expr::Call(f, _) if !self.in_scope(f) => {
                self.result_type(&module_self_type(self.module), f)
            }
            Expr::MethodCall(recv, name, args) => {
                let owner = match &**recv {
                    Expr::Var(v) if self.is_static_receiver(v) => v.clone(),
                    other => self.type_of(other)?,
                };
                if name == "show" && args.is_empty() && builtin_show_routine(&owner).is_some() {
                    return Some("STRING".to_string());
                }
                self.result_type(&owner, name)
            }
            Expr::If(_, _, then_e, _, else_e) => {
                self.type_of(then_e).or_else(|| self.type_of(else_e))
            }
            Expr::Match(_, cases) => cases.iter().find_map(|c| self.type_of(&c.body)),
            _ => None,
        }
    }

    /// The type of member `name` on a receiver of type `recv`, or `None` when `recv` leaves
    /// a type parameter of the result open.
    fn result_type(&self, recv: &str, name: &str) -> Option<String> {
        let (owner, args) = split_type_app(recv);
        if owner == "LIST" {
            return match name {
                "head" => args.first().map(ToString::to_string),
                "tail" | "append" | "prepend" => Some(recv.to_string()),
                _ => None,
            };
        }
        let member = self.universe.member(owner, name)?;
        let ret = member.ret?;
        if ret == "Current" {
            return Some(recv.to_string());
        }
        let params = &self.universe.modules.get(owner)?.type_params;
        let map = type_arg_map(params, &args);
        let open = |t: &str| {
            member.type_params.iter().any(|p| p == t)
                || params.iter().any(|p| p == t && !map.contains_key(t))
        };
        (!type_tokens(ret).into_iter().any(open)).then(|| subst_type_idents(ret, &map))
    }

    /// The type a constructor call builds, when its arguments settle the type parameters.
    fn ctor_type(&self, name: &str, args: &[Expr]) -> Option<String> {
        let owners = self.universe.user_ctors.get(name).cloned().unwrap_or_default();
        let owner = if ctor_names(self.module).contains(&name) {
            self.module
        } else if owners.len() > 1 {
            // `E0112` already: it is no one's.
            return None;
        } else {
            self.ctor_owner(name, &owners)?
        };
        let ReprKind::Sum(variants) = &owner.repr else { return None };
        let variant = variants.iter().find(|v| v.name == name)?;
        let mut map = HashMap::new();
        for ((_, field), arg) in variant.fields.iter().zip(args) {
            // An integer literal does not settle which number type it is.
            let actual = match arg {
                Expr::Int(_) | Expr::UnaryNeg(_) => None,
                other => self.arg_type(other),
            };
            if let Some(actual) = actual {
                unify_type(field, &actual, &owner.type_params, &mut map);
            }
        }
        let args: Option<Vec<&str>> =
            owner.type_params.iter().map(|p| map.get(p).map(String::as_str)).collect();
        match args?.join(", ") {
            joined if joined.is_empty() => Some(owner.name.clone()),
            joined => Some(format!("{}[{joined}]", owner.name)),
        }
    }

    /// The types of constructor `name`'s fields on a value of type `ty`, or, with `ty`
    /// unknown, those that do not depend on it.
    fn variant_field_types(&self, name: &str, ty: Option<&str>) -> Vec<Option<String>> {
        let owner = match ty {
            Some(t) => self.universe.modules.get(type_head(t)).copied(),
            None => {
                let owners = self.universe.user_ctors.get(name).cloned().unwrap_or_default();
                self.ctor_owner(name, &owners)
            }
        };
        let Some(owner) = owner else { return Vec::new() };
        let ReprKind::Sum(variants) = &owner.repr else { return Vec::new() };
        let Some(variant) = variants.iter().find(|v| v.name == name) else { return Vec::new() };
        let args = ty.map_or_else(Vec::new, |t| split_type_app(t).1);
        let map = type_arg_map(&owner.type_params, &args);
        let open = |t: &str| owner.type_params.iter().any(|p| p == t && !map.contains_key(t));
        variant
            .fields
            .iter()
            .map(|(_, f)| {
                (!type_tokens(f).into_iter().any(open)).then(|| subst_type_idents(f, &map))
            })
            .collect()
    }

    /// The names `p` binds on a value of type `ty`, with their types where those are known.
    fn bind_pattern(&mut self, p: &Pattern, ty: Option<&str>) {
        match p {
            Pattern::Bind(name) => self.scope.push((name.clone(), ty.map(ToString::to_string))),
            Pattern::Variant(c, subs) => {
                let fields = self.variant_field_types(c, ty);
                for (i, sub) in subs.iter().enumerate() {
                    self.bind_pattern(sub, fields.get(i).and_then(Option::as_deref));
                }
            }
            Pattern::Tuple(subs) => {
                let args = ty.map_or_else(Vec::new, |t| split_type_app(t).1);
                for (i, sub) in subs.iter().enumerate() {
                    self.bind_pattern(sub, args.get(i).copied());
                }
            }
            Pattern::Wildcard | Pattern::Lit(_) => {}
        }
    }

    /// Pattern `p` against the type `ty` of the value it matches, where that is known: a
    /// constructor of another type, a constructor given another number of fields, or a tuple
    /// of another length cannot match.
    fn check_pattern_type(&mut self, p: &Pattern, ty: Option<&str>) {
        let ty = ty.filter(|t| self.concrete(t));
        match p {
            Pattern::Variant(c, subs) => {
                let bare = c.rsplit(['.', ':']).next().unwrap_or(c);
                let head = ty.map(type_head);
                let in_ty = head
                    .and_then(|h| self.universe.modules.get(h))
                    .is_some_and(|m| matches!(&m.repr, ReprKind::Sum(vs) if vs.iter().any(|v| v.name == bare)));
                if let (Some(t), false) = (ty, in_ty) {
                    let owners = self.universe.user_ctors.get(bare).cloned().unwrap_or_default();
                    if let Some(owner) = self.ctor_owner(bare, &owners).filter(|_| owners.len() <= 1) {
                        self.report(
                            "E0120: pattern_type_mismatch",
                            c,
                            format!("`{bare}` is a constructor of `{}`, and the value matched is `{t}`", owner.name),
                        );
                    }
                    return;
                }
                let fields = self.variant_field_types(bare, ty);
                let want = self.variant_owner(bare, ty).and_then(|owner| match &owner.repr {
                    ReprKind::Sum(vs) => vs.iter().find(|v| v.name == bare).map(|v| v.fields.len()),
                    ReprKind::Product(_) => None,
                });
                if let Some(n) = want.filter(|&n| !subs.is_empty() && n != subs.len()) {
                    self.report(
                        "E0120: pattern_type_mismatch",
                        c,
                        format!(
                            "`{bare}` has {n} field{}, and this pattern gives {}",
                            if n == 1 { "" } else { "s" },
                            subs.len()
                        ),
                    );
                    return;
                }
                for (i, sub) in subs.iter().enumerate() {
                    self.check_pattern_type(sub, fields.get(i).and_then(Option::as_deref));
                }
            }
            Pattern::Tuple(subs) => {
                let Some(t) = ty else {
                    for sub in subs {
                        self.check_pattern_type(sub, None);
                    }
                    return;
                };
                let (head, args) = split_type_app(t);
                if head != "TUPLE" || args.len() != subs.len() {
                    let needle = self.routine.clone();
                    self.report(
                        "E0120: pattern_type_mismatch",
                        &needle,
                        format!("a tuple pattern of {} values cannot match a `{t}`", subs.len()),
                    );
                    return;
                }
                let args: Vec<String> = args.iter().map(ToString::to_string).collect();
                for (sub, a) in subs.iter().zip(&args) {
                    self.check_pattern_type(sub, Some(a));
                }
            }
            // A literal never reaches here: `patterns::desugar_patterns` makes it an `=` test,
            // which `check_compare_types` checks.
            Pattern::Lit(_) | Pattern::Wildcard | Pattern::Bind(_) => {}
        }
    }

    /// The module whose sum type declares constructor `name`, for a value of type `ty` or,
    /// with `ty` unknown, by the name alone.
    fn variant_owner(&self, name: &str, ty: Option<&str>) -> Option<&'a ModuleDecl> {
        if let Some(t) = ty {
            return self.universe.modules.get(type_head(t)).copied();
        }
        let owners = self.universe.user_ctors.get(name).cloned().unwrap_or_default();
        if owners.len() > 1 {
            return None;
        }
        self.ctor_owner(name, &owners)
    }

    /// The fields of a record of type `ty`, a module with a product representation, each with
    /// its type where the type's arguments settle it, after the module's name.
    fn record_fields(&self, ty: &str) -> Option<(String, FieldTypes)> {
        let (head, args) = split_type_app(ty);
        let owner = self.universe.modules.get(head).copied()?;
        let ReprKind::Product(fields) = &owner.repr else { return None };
        let map = type_arg_map(&owner.type_params, &args);
        let open = |t: &str| owner.type_params.iter().any(|p| p == t && !map.contains_key(t));
        let fields = fields
            .iter()
            .map(|(n, f)| (n.clone(), (!type_tokens(f).into_iter().any(open)).then(|| subst_type_idents(f, &map))))
            .collect();
        Some((owner.name.clone(), fields))
    }

    /// The values of a record literal or update of type `ty` against its fields' types.
    fn check_record_fields(&mut self, ty: &str, given: &[(String, Expr)]) {
        let Some((owner, fields)) = self.record_fields(ty) else { return };
        for (name, value) in given {
            let Some((_, Some(want))) = fields.iter().find(|(n, _)| n == name) else { continue };
            let Some(found) = self.arg_type(value) else { continue };
            if !self.may_fit(&found, want) {
                let found = if found == LITERAL_NUMBER { "a number".to_string() } else { format!("`{found}`") };
                self.report(
                    "E0121: field_type_mismatch",
                    name,
                    format!("field `{name}` of `{owner}` is `{want}`, and this record gives it {found}"),
                );
            }
        }
    }

    /// `l = r` of two types no value shares. A literal `case` pattern is compiled to this test
    /// (`patterns::desugar_patterns`), so it is checked here too.
    fn check_compare_types(&mut self, op: &str, l: &Expr, r: &Expr) {
        let (Some(lt), Some(rt)) = (self.arg_type(l), self.arg_type(r)) else { return };
        if self.may_fit(&lt, &rt) && self.may_fit(&rt, &lt) {
            return;
        }
        let shown = |t: &str| if t == LITERAL_NUMBER { "a number".to_string() } else { format!("`{t}`") };
        let needle = [r, l]
            .iter()
            .find_map(|e| match e {
                Expr::Str(s) => Some(format!("\"{s}\"")),
                Expr::Bool(b) => Some(if *b { "True" } else { "False" }.to_string()),
                Expr::Int(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| self.routine.clone());
        self.report(
            "E0122: compare_type_mismatch",
            &needle,
            format!(
                "`{op}` compares {} with {}, and no value is both. A literal `case` pattern is compared with its value the same way",
                shown(&lt),
                shown(&rt)
            ),
        );
    }

    fn is_static_receiver(&self, v: &str) -> bool {
        all_caps(v) && !self.in_scope(v)
    }

    /// `owner.name(args)`, where `owner` is a module, from the current module.
    fn check_member(&mut self, owner: &str, name: &str, argc: Option<usize>) {
        if !self.universe.modules.contains_key(owner) {
            return;
        }
        let Some(member) = self.universe.member(owner, name) else {
            self.report(
                "E0108: unknown_routine",
                name,
                format!("`{owner}` has no routine or field `{name}`"),
            );
            return;
        };
        let (vis, arity, is_law) = (member.vis, member.arity, member.is_law);
        if owner != self.module.name && !is_law && self.is_hidden(vis) {
            self.report(
                "E0113: hidden_member",
                name,
                format!(
                    "`{owner}.{name}` is not exported to `{}`. Use a routine `{owner}` exports",
                    self.module.name
                ),
            );
        }
        if let (Some(want), Some(got)) = (arity, argc) {
            if want != got {
                self.report(
                    "E0111: wrong_argument_count",
                    name,
                    format!("`{owner}.{name}` takes {want} argument(s), and this call has {got}"),
                );
            }
        }
    }

    /// `owner.name(..)` with `owner` a module, of a routine that takes a receiver.
    fn check_needs_instance(&mut self, owner: &str, name: &str) {
        let Some(member) = self.universe.member(owner, name).filter(|m| m.needs_instance) else { return };
        let call = if member.arity == Some(0) { format!("x.{name}") } else { format!("x.{name}(..)") };
        self.report(
            "E0119: needs_an_instance",
            name,
            format!(
                "`{owner}.{name}` works on an `{owner}` value, its `Current`, so it is called on one, as `{call}`, not on `{owner}` itself. A routine that needs no `{owner}` value belongs in `create`"
            ),
        );
    }

    /// The type of an argument as far as it can be told, a literal included. `#number` is an
    /// integer literal, which fits any number type it is in range of.
    fn arg_type(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Int(_) => Some(LITERAL_NUMBER.to_string()),
            Expr::UnaryNeg(x) if matches!(**x, Expr::Int(_)) => Some(LITERAL_NUMBER.to_string()),
            Expr::Bool(_) => Some("BOOL".to_string()),
            Expr::Char(_) => Some("CHAR".to_string()),
            Expr::Float(_) => Some("F64".to_string()),
            other => self.type_of(other),
        }
    }

    /// Whether `t` names a concrete type here, so that a difference in it is a real one: no
    /// type parameter, concept, function type or `Current` in it.
    fn concrete(&self, t: &str) -> bool {
        !t.contains("->")
            && !t.contains('(')
            && type_tokens(t).into_iter().all(|tok| {
                tok != "Current"
                    && !self.type_params.iter().any(|p| p == tok)
                    && !self.universe.concepts.contains_key(tok)
                    && (BUILTIN_TYPES.contains(&tok) || self.universe.modules.contains_key(tok))
            })
    }

    /// `false` only when `found` cannot be a value of `wanted`. The number types are one family
    /// here: a value out of range for its parameter is the verifier's to refuse, as a range
    /// violation. A type that cannot be told is taken to fit.
    fn may_fit(&self, found: &str, wanted: &str) -> bool {
        let plain = |t: &str| t.split_whitespace().collect::<String>();
        if found == LITERAL_NUMBER {
            return !self.concrete(wanted) || NUMBER_TYPES.contains(&plain(wanted).as_str()) || plain(wanted) == "F64";
        }
        if !self.concrete(found) || !self.concrete(wanted) || plain(found) == plain(wanted) {
            return true;
        }
        let (fh, fa) = split_type_app(found);
        let (wh, wa) = split_type_app(wanted);
        if NUMBER_TYPES.contains(&fh) && NUMBER_TYPES.contains(&wh) {
            return true;
        }
        fh == wh && (fa.len() != wa.len() || fa.iter().zip(&wa).all(|(f, w)| self.may_fit(f, w)))
    }

    /// The parameter types of `name` called on a value of type `owner`, each `None` where the
    /// owner's type arguments leave it open.
    fn param_types(&self, owner: &str, name: &str) -> Option<Vec<Option<String>>> {
        let (head, args) = split_type_app(owner);
        if head == "LIST" {
            let elem = args.first().map(ToString::to_string);
            return match name {
                "prepend" | "has" => Some(vec![elem]),
                "append" => Some(vec![elem.map(|e| format!("LIST[{e}]"))]),
                _ => None,
            };
        }
        let member = self.universe.member(head, name)?;
        let params = member.params?;
        let tps = &self.universe.modules.get(head)?.type_params;
        let map = type_arg_map(tps, &args);
        let open = |t: &str| {
            t == "Current"
                || member.type_params.iter().any(|p| p == t)
                || tps.iter().any(|p| p == t && !map.contains_key(t))
        };
        Some(
            params
                .iter()
                .map(|(_, t)| (!type_tokens(t).into_iter().any(open)).then(|| subst_type_idents(t, &map)))
                .collect(),
        )
    }

    /// Each argument of a call of `name` on a value of type `owner` against its parameter.
    fn check_arg_types(&mut self, owner: &str, name: &str, args: &[Expr]) {
        let Some(wanted) = self.param_types(owner, name) else { return };
        if wanted.len() != args.len() {
            return;
        }
        for (i, (w, a)) in wanted.iter().zip(args).enumerate() {
            let (Some(w), Some(found)) = (w, self.arg_type(a)) else { continue };
            if !self.may_fit(&found, w) {
                let found = if found == LITERAL_NUMBER { "a number".to_string() } else { format!("`{found}`") };
                let owner = type_head(owner);
                self.report(
                    "E0117: argument_type_mismatch",
                    name,
                    format!("argument {} of `{owner}.{name}` is `{w}`, and this call gives it {found}", i + 1),
                );
            }
        }
    }

    fn is_hidden(&self, vis: &Visibility) -> bool {
        match vis {
            Visibility::Any => false,
            Visibility::None => true,
            // `specify {EQ}` names a concept, not a client.
            Visibility::Modules(names) => {
                !names.iter().any(|n| n == &self.module.name)
                    && !names.iter().any(|n| self.universe.concepts.contains_key(n))
            }
        }
    }

    fn block(&mut self, stmts: &[Stmt], body: &Expr) {
        self.block_returning(stmts, body, None);
    }

    /// A block whose value is the routine's result when `want` is its type.
    fn block_returning(&mut self, stmts: &[Stmt], body: &Expr, want: Option<String>) {
        let mark = self.scope.len();
        for st in stmts {
            self.stmt(st);
        }
        self.result_want = want;
        self.expr(body);
        self.scope.truncate(mark);
    }

    /// A value the routine returns, against its declared result type `want`.
    fn check_result_type(&mut self, e: &Expr, want: &str) {
        let Some(found) = self.arg_type(e) else { return };
        if self.may_fit(&found, want) {
            return;
        }
        let needle = match e {
            Expr::Var(v) => v.clone(),
            Expr::Call(f, _) => f.clone(),
            Expr::MethodCall(_, n, _) => n.clone(),
            Expr::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            _ => self.routine.clone(),
        };
        let found = if found == LITERAL_NUMBER { "a number".to_string() } else { format!("`{found}`") };
        self.report(
            "E0118: result_type_mismatch",
            &needle,
            format!("`{}` returns `{want}`, and this value is {found}", self.routine),
        );
    }

    fn stmt(&mut self, st: &Stmt) {
        match st {
            Stmt::Let(v, e) => {
                self.expr(e);
                let declared = self.let_type.take();
                if let Some(t) = &declared {
                    self.check_let_type(v, t, e);
                }
                let ty = declared.or_else(|| self.type_of(e));
                self.scope.push((v.clone(), ty));
            }
            Stmt::Check(_, e) | Stmt::Assume(_, e) => self.expr(e),
            Stmt::LetType(_, t) => {
                self.check_type(t);
                let t = if t == "Current" { module_self_type(self.module) } else { t.clone() };
                self.let_type = Some(t);
            }
            Stmt::Reveal(target) => {
                let known = self.universe.members.values().any(|t| t.contains_key(target.as_str()));
                if !known {
                    self.report(
                        "E0108: unknown_routine",
                        target,
                        format!("`reveal {target}` names no routine of this run"),
                    );
                }
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        // Only the value itself is returned, not the parts it is made of.
        let want = self.result_want.take();
        if let Some(w) = &want {
            if !matches!(e, Expr::If(..) | Expr::Match(..) | Expr::WithIo(..)) {
                self.check_result_type(e, w);
            }
        }
        match e {
            Expr::Int(_) | Expr::Float(_) | Expr::Char(_) | Expr::Unit | Expr::Bool(_) | Expr::Str(_) => {}
            Expr::Var(v) => self.var(v),
            Expr::UnaryNot(x) | Expr::UnaryNeg(x) => self.expr(x),
            Expr::BinOp(op, l, r) => {
                self.expr(l);
                self.expr(r);
                if matches!(op.as_str(), "=" | "!=" | "/=") {
                    self.check_compare_types(op, l, r);
                }
            }
            Expr::Call(f, args) => {
                for a in args {
                    self.expr(a);
                }
                self.call(f, args);
            }
            Expr::MethodCall(recv, name, args) => {
                for a in args {
                    self.expr(a);
                }
                self.method(recv, name, args);
            }
            Expr::If(c, ts, te, es, ee) => {
                self.expr(c);
                self.block_returning(ts, te, want.clone());
                self.block_returning(es, ee, want);
            }
            Expr::Match(scrut, cases) => {
                self.expr(scrut);
                let ty = self.type_of(scrut);
                for c in cases {
                    self.check_pattern(&c.pattern);
                    self.check_pattern_type(&c.pattern, ty.as_deref());
                    let mark = self.scope.len();
                    self.bind_pattern(&c.pattern, ty.as_deref());
                    self.block_returning(&c.stmts, &c.body, want.clone());
                    self.scope.truncate(mark);
                }
            }
            Expr::RecordLit(fields) => {
                for (_, v) in fields {
                    self.expr(v);
                }
                // A record literal builds a value of its own module (§5.1).
                self.check_record_fields(&module_self_type(self.module), fields);
            }
            Expr::RecordUpdate(base, fields) => {
                self.expr(base);
                for (_, v) in fields {
                    self.expr(v);
                }
                let ty = self.type_of(base).unwrap_or_else(|| module_self_type(self.module));
                self.check_record_fields(&ty, fields);
            }
            Expr::TupleLit(items) => {
                for i in items {
                    self.expr(i);
                }
            }
            Expr::Forall(v, ty, body) | Expr::Exists(v, ty, body) => {
                self.check_type(ty);
                self.scope.push((v.clone(), Some(ty.clone())));
                self.expr(body);
                self.scope.pop();
            }
            Expr::WithIo(io_stmts, final_e) => {
                let mark = self.scope.len();
                for st in io_stmts {
                    match st {
                        IoStmt::Bind(v, x) => {
                            self.expr(x);
                            self.scope.push((v.clone(), None));
                        }
                        IoStmt::Action(x) => self.expr(x),
                    }
                }
                self.expr(final_e);
                self.scope.truncate(mark);
            }
            Expr::Lambda(params, ret, stmts, body) => {
                self.check_type(ret);
                let mark = self.scope.len();
                for (p, t) in params {
                    self.check_type(t);
                    self.scope.push((p.clone(), Some(t.clone())));
                }
                self.block(stmts, body);
                self.scope.truncate(mark);
            }
        }
    }

    fn var(&mut self, v: &str) {
        if self.in_scope(v) || v == "Current" || v == "Result" {
            return;
        }
        if all_caps(v) {
            if !self.universe.knows_type(v) && !self.type_params.iter().any(|t| t == v) {
                self.report(
                    "E0106: unknown_module",
                    v,
                    format!("`{v}` is not a module of this run or the prelude"),
                );
            }
        } else if starts_upper(v) {
            self.check_ctor(v);
        } else if self.universe.member(&self.module.name, v).is_none() {
            self.report(
                "E0110: unknown_variable",
                v,
                format!("`{v}` is not a parameter, local, field or routine visible here"),
            );
        }
    }

    fn call(&mut self, f: &str, args: &[Expr]) {
        let argc = args.len();
        if self.in_scope(f) {
            return;
        }
        if starts_upper(f) {
            self.check_ctor(f);
            self.check_ctor_arg_types(f, args);
        } else if self.universe.member(&self.module.name, f).is_none() {
            self.report(
                "E0108: unknown_routine",
                f,
                format!("`{}` has no routine `{f}`", self.module.name),
            );
        } else {
            self.check_member(&self.module.name.clone(), f, Some(argc));
            self.check_arg_types(&module_self_type(self.module), f, args);
        }
    }

    /// The arguments of constructor `name` against those of its fields that do not depend on
    /// its type's parameters.
    fn check_ctor_arg_types(&mut self, name: &str, args: &[Expr]) {
        // A name declared twice is `E0112` already, and its fields are no one's.
        let own = ctor_names(self.module).contains(&name);
        if !own && self.universe.user_ctors.get(name).is_some_and(|o| o.len() > 1) {
            return;
        }
        let fields = self.variant_field_types(name, None);
        if fields.len() != args.len() {
            return;
        }
        for (i, (w, a)) in fields.iter().zip(args).enumerate() {
            let (Some(w), Some(found)) = (w, self.arg_type(a)) else { continue };
            if !self.may_fit(&found, w) {
                let found = if found == LITERAL_NUMBER { "a number".to_string() } else { format!("`{found}`") };
                self.report(
                    "E0117: argument_type_mismatch",
                    name,
                    format!("field {} of `{name}` is `{w}`, and this call gives it {found}", i + 1),
                );
            }
        }
    }

    fn method(&mut self, recv: &Expr, name: &str, args: &[Expr]) {
        let argc = args.len();
        if let Expr::Var(v) = recv {
            if self.is_static_receiver(v) {
                if self.universe.modules.contains_key(v.as_str()) {
                    self.check_member(v, name, Some(argc));
                    self.check_needs_instance(v, name);
                    self.check_arg_types(v, name, args);
                } else if !self.universe.knows_type(v) && !self.type_params.iter().any(|t| t == v) {
                    self.report(
                        "E0106: unknown_module",
                        v,
                        format!("`{v}` is not a module of this run or the prelude"),
                    );
                }
                return;
            }
        }
        self.expr(recv);
        if let Some(t) = self.type_of(recv) {
            let owner = type_head(&t).to_string();
            if self.type_params.contains(&owner) {
                return;
            }
            // `show` of a built-in type belongs to the prelude's instance (Task H.6b).
            if name == "show" && argc == 0 && builtin_show_routine(&t).is_some() {
                return;
            }
            let argc = self.universe.member(&owner, name).and_then(|m| m.arity).map(|_| argc);
            self.check_member(&owner, name, argc);
            self.check_arg_types(&t, name, args);
        } else {
            self.check_untyped_member(name);
        }
    }

    /// `name` on a receiver of unknown type. If every module declaring it hides it from here,
    /// no target is left, whatever the receiver is. Built-in members exist on values no module
    /// declares, so they say nothing.
    fn check_untyped_member(&mut self, name: &str) {
        if BOOGIE_BUILTIN_METHODS.contains(&name) {
            return;
        }
        let mut owners: Vec<&str> = Vec::new();
        for (owner, members) in &self.universe.members {
            let Some(member) = members.get(name) else { continue };
            if *owner == self.module.name || member.is_law || !self.is_hidden(member.vis) {
                return;
            }
            owners.push(owner);
        }
        if owners.is_empty() {
            return;
        }
        owners.sort_unstable();
        let message = format!(
            "`{name}` is declared in `{}`, which does not export it to `{}`",
            owners.join("`, `"),
            self.module.name
        );
        self.report("E0113: hidden_member", name, message);
    }

    fn routine(&mut self, r: &RoutineDecl) {
        self.routine = r.name.clone();
        self.type_params = self.module.type_params.iter().chain(&r.type_params).cloned().collect();
        self.scope = r.params.iter().map(|(p, t)| (p.clone(), Some(t.clone()))).collect();
        let result_ty = if r.foreign.is_some() {
            crate::foreign::unwrap_io_type(&r.ret_type)
                .unwrap_or(r.ret_type.as_str())
                .to_string()
        } else {
            r.ret_type.clone()
        };
        self.scope.push(("Result".to_string(), Some(result_ty)));
        for (_, t) in &r.params {
            self.check_type(t);
        }
        self.check_type(&r.ret_type);
        for (_, e) in &r.requires {
            self.expr(e);
        }
        for e in &r.variant {
            self.expr(e);
        }
        let want = match r.ret_type.as_str() {
            "" => None,
            "Current" => Some(module_self_type(self.module)),
            t => Some(t.to_string()),
        };
        if r.foreign.is_none() {
            self.block_returning(&r.stmts, &r.body, want);
        }
        for (_, e) in &r.ensures {
            self.expr(e);
        }
    }

    fn law(&mut self, l: &LawDecl) {
        self.routine = l.name.clone();
        self.type_params = self.module.type_params.iter().chain(&l.type_params).cloned().collect();
        self.scope = l.params.iter().map(|(p, t)| (p.clone(), Some(t.clone()))).collect();
        for (_, t) in &l.params {
            self.check_type(t);
        }
        for (_, e) in l.requires.iter().chain(&l.ensures) {
            self.expr(e);
        }
        for e in l.triggers.iter().chain(&l.variant) {
            self.expr(e);
        }
        for st in &l.stmts {
            self.stmt(st);
        }
        if let Some(b) = &l.body {
            self.expr(b);
        }
    }

    fn module_decl(&mut self) {
        let m = self.module;
        self.routine = m.name.clone();
        self.type_params = m.type_params.clone();
        self.scope = Vec::new();
        match &m.repr {
            ReprKind::Product(fields) => {
                for (_, t) in fields {
                    self.check_type(t);
                }
            }
            ReprKind::Sum(variants) => {
                for (_, t) in variants.iter().flat_map(|v| &v.fields) {
                    self.check_type(t);
                }
            }
        }
        for (_, e) in &m.invariants {
            self.expr(e);
        }
        for (_, r) in m.create_routines.iter().chain(&m.feature_routines).chain(&m.specify_routines) {
            self.routine(r);
        }
        for (_, l) in &m.specify_laws {
            self.law(l);
        }
    }
}

/// Resolves every name of every user module of the run. Bootstrap runs of a partial library
/// (`--no-prelude` on a file) have no complete universe, so they are left to the verifier.
pub(crate) fn check_names(
    units: &[SourceUnit],
    prelude_mode: bool,
    concepts: &HashMap<String, ConceptDecl>,
) -> Vec<Diagnostic> {
    let has_core = units.iter().flat_map(|u| &u.ast.modules).any(|m| m.name == "OPTION");
    if !prelude_mode && !has_core {
        return Vec::new();
    }
    let prelude: &[ModuleDecl] = if prelude_mode { &standard_prelude().modules } else { &[] };
    let universe = Universe::new(units, prelude, concepts);
    let mut diags = Vec::new();
    let mut reported = HashSet::new();
    for unit in units {
        for module in &unit.ast.modules {
            Walker {
                universe: &universe,
                module,
                unit,
                routine: String::new(),
                type_params: Vec::new(),
                scope: Vec::new(),
                let_type: None,
                result_want: None,
                diags: &mut diags,
                reported: &mut reported,
            }
            .module_decl();
        }
    }
    diags
}

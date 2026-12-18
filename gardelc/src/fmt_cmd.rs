//! `gardelc fmt` (Task H.18, decision 11): one style, with no options.
//!
//! The formatter keeps every token and every line break of the source, so the formatted file
//! has the same tokens in the same order and parses to the same tree. It chooses what the
//! author did not: the indentation of each line, the spaces between tokens, the blank lines
//! (at most one in a row, none at the start or the end) and the column of comments after
//! code. Lines are not joined or split, so a long line stays long.
//!
//! The style is the one the standard library and the packages were written in:
//!
//! - Two spaces per level. A module's sections start at column 0, routines at 2, a routine's
//!   `require`, `do`, `ensure` and `end` at 4 and their contents at 6.
//! - A block inside `if`, `match`, `case`, `fn`, `with IO`, `check` or `assume` is one level
//!   deeper than the line that opened it, and its `else` or `end` is at that line's level. An
//!   `if` after `=` is one level deeper than its line, as `let x = if ...` reads.
//! - Brackets left open at the end of a line put the lines up to their closing one level
//!   deeper (two in a routine's header, below its clauses).
//! - A line that continues the one before it is one level deeper when that one ended with
//!   `=`, `:`, `->`, `<-`, `.` or `not`, or when it starts with an operator or `.`. After a
//!   line that ends with an operator such as `and`, the next is at the same level, as the
//!   steps of a proof are. In `require`, `ensure`, `invariant`, `check` and `assume`, every
//!   line that is not a `tag:` is one level deeper than the tags.
//! - Comments on their own line take the indentation of the code after them. Comments after
//!   code on lines in a row at one level start in one column, two spaces after the longest.
//! - A file keeps its line endings: CRLF if it has any, LF otherwise.

use std::fs;

use crate::Token;

/// The spaces of one level.
const IND: usize = 2;

const KEYWORDS: &[&str] = &[
    "module", "functions", "program", "reactive", "concept", "group", "representation", "create",
    "feature", "specify", "invariant", "require", "ensure", "variant", "trigger", "do", "end",
    "law", "if", "then", "else", "match", "case", "let", "fn", "with", "check", "assume", "reveal",
    "forall", "exists", "and", "or", "not", "implies", "satisfies", "refines", "where",
];

/// Binary operators, which a space separates from both sides.
const BINARY: &[&str] = &[
    "+", "-", "*", "/", "%", "+%", "-%", "*%", "&", "|", "^", "<<", ">>", "=", "!=", "<", "<=", ">",
    ">=", "and", "or", "implies", "->", "<-",
];

const SECTIONS: &[&str] = &["representation", "create", "feature", "specify", "invariant"];
const CLAUSES: &[&str] = &["export", "require", "variant", "trigger", "do", "foreign", "ensure"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A name, including one spelled as a keyword where it is not one (after `.`, or as a tag).
    Word,
    Keyword,
    Literal,
    Punct,
}

#[derive(Debug)]
struct Tok {
    text: String,
    kind: Kind,
    line: usize,
}

impl Tok {
    fn is(&self, text: &str) -> bool {
        self.text == text
    }

    fn is_kw(&self, text: &str) -> bool {
        self.kind == Kind::Keyword && self.text == text
    }

    /// An operator that starts a continued line one level deeper.
    fn is_leading_operator(&self) -> bool {
        matches!(self.kind, Kind::Punct | Kind::Keyword) && BINARY.contains(&self.text.as_str()) && !self.is("-") && !self.is("|")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Representation,
    Routines,
    Invariant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Clause {
    Header,
    Require,
    Variant,
    Trigger,
    Do,
    Foreign,
    Ensure,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FrameKind {
    Top,
    Unit,
    Concept,
    Section(Section),
    Routine(Clause),
    If,
    Match,
    Case,
    Fn,
    Io,
    Check,
    Bracket,
}

#[derive(Debug)]
struct Frame {
    kind: FrameKind,
    /// The indentation of the line that opened it, where its `end` goes.
    opener: usize,
    /// The indentation of its contents.
    body: usize,
    /// Whether the last line read in it continues on the next.
    open_line: bool,
}

impl Frame {
    fn new(kind: FrameKind, opener: usize, body: usize) -> Self {
        Self { kind, opener, body, open_line: false }
    }

    /// Whether its lines are `tag: predicate`, with what is not a tag one level deeper.
    fn holds_tags(&self) -> bool {
        matches!(
            self.kind,
            FrameKind::Routine(Clause::Require | Clause::Ensure) | FrameKind::Check | FrameKind::Section(Section::Invariant)
        )
    }
}

/// One line of the output.
#[derive(Debug)]
enum Out {
    Blank,
    Line { indent: usize, code: String, comment: Option<String> },
}

/// Formats a source text, or says why it cannot be: it does not lex or parse, or (which would
/// be a fault of the formatter) the result would not have the same tokens.
pub(crate) fn format_source(source: &str) -> Result<String, String> {
    let (bom, rest) = match source.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", source),
    };
    let crlf = rest.contains("\r\n");
    let text = rest.replace("\r\n", "\n");
    let before = crate::tokenize_with_spans(&text).map_err(|e| e.to_string())?;
    crate::Parser::new(before.tokens.clone()).parse_file().map_err(|e| e.to_string())?;
    let (toks, comments) = read(&text, &before);
    let formatted = layout(&toks, &comments, text.split('\n').count());
    // The same tokens, with the same ones sharing a line.
    let after = crate::tokenize_with_spans(&formatted).map_err(|e| format!("the formatted text does not lex: {e}"))?;
    // Which tokens share a line with the one before, leaving out the end of the file.
    let breaks = |s: &crate::SpannedTokens| {
        s.lines[..s.lines.len() - 1].windows(2).map(|w| w[0] == w[1]).collect::<Vec<_>>()
    };
    if after.tokens != before.tokens || breaks(&after) != breaks(&before) {
        return Err("the formatter changed the tokens; the file is left as it was".to_string());
    }
    let formatted = if crlf { formatted.replace('\n', "\r\n") } else { formatted };
    Ok(format!("{bom}{formatted}"))
}

/// The tokens as written, and the comments by line.
fn read(text: &str, spanned: &crate::SpannedTokens) -> (Vec<Tok>, Vec<Option<String>>) {
    let chars: Vec<char> = text.chars().collect();
    let lines = text.split('\n').count();
    let mut comments = vec![None; lines + 2];
    let mut toks: Vec<Tok> = Vec::new();
    let real = spanned.tokens.len().saturating_sub(1); // the last is `Eof`
    let mut next = 0;
    let mut i = 0;
    let mut line = 1;
    while i < chars.len() {
        if next < real && spanned.spans[next].0 == i {
            let (a, b) = spanned.spans[next];
            let written: String = chars[a..b].iter().collect();
            let kind = match &spanned.tokens[next] {
                Token::Ident(s) => {
                    // `x.with(...)` is a call; `forall k: NAT. forall j: NAT. ...` two quantifiers.
                    let after_dot = toks.last().is_some_and(|t| t.is(".")) && a > 0 && chars[a - 1] == '.';
                    let tag = chars.get(b) == Some(&':') && chars.get(b + 1) != Some(&':');
                    let foreign_kw = (s == "foreign" || s == "export") && matches!(spanned.tokens.get(next + 1), Some(Token::Str(_)));
                    if (foreign_kw || KEYWORDS.contains(&s.as_str())) && !after_dot && !tag { Kind::Keyword } else { Kind::Word }
                }
                Token::Int(_) | Token::Float(_) | Token::Char(_) | Token::Str(_) => Kind::Literal,
                _ => Kind::Punct,
            };
            toks.push(Tok { text: written, kind, line });
            next += 1;
            i = b;
        } else if chars[i] == '\n' {
            line += 1;
            i += 1;
        } else if chars[i] == '-' && chars.get(i + 1) == Some(&'-') {
            let end = chars[i..].iter().position(|&c| c == '\n').map_or(chars.len(), |n| i + n);
            let comment: String = chars[i..end].iter().collect();
            comments[line] = Some(comment.trim_end().to_string());
            i = end;
        } else {
            i += 1;
        }
    }
    (toks, comments)
}

/// Whether the member whose first token is `toks[at]` has a body: the first line after its
/// header that starts outside brackets starts with a clause keyword.
fn routine_follows(toks: &[Tok], at: usize) -> bool {
    let mut depth = 0usize;
    let mut prev_line = toks[at].line;
    for t in &toks[at..] {
        if t.kind == Kind::Punct && matches!(t.text.as_str(), "(" | "[" | "{") {
            depth += 1;
        } else if t.kind == Kind::Punct && matches!(t.text.as_str(), ")" | "]" | "}") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && t.line > toks[at].line && t.line != prev_line {
            return t.kind == Kind::Keyword && CLAUSES.contains(&t.text.as_str());
        }
        prev_line = t.line;
    }
    false
}

fn layout(toks: &[Tok], comments: &[Option<String>], lines: usize) -> String {
    // The tokens of each line, as ranges of `toks`.
    let mut by_line: Vec<std::ops::Range<usize>> = vec![0..0; lines + 2];
    let mut start = 0;
    while start < toks.len() {
        let line = toks[start].line;
        let end = toks[start..].iter().position(|t| t.line != line).map_or(toks.len(), |n| start + n);
        by_line[line] = start..end;
        start = end;
    }
    let mut stack = vec![Frame::new(FrameKind::Top, 0, 0)];
    let mut out: Vec<Out> = Vec::new();
    let mut pending: Vec<(String, bool)> = Vec::new(); // comments waiting for the next line of code
    let mut blank = false;
    for (line, range) in by_line.iter().enumerate().take(lines + 1).skip(1) {
        let range = range.clone();
        let comment = comments.get(line).cloned().flatten();
        if range.is_empty() {
            if let Some(c) = comment {
                pending.push((c, blank));
                blank = false;
            } else if !out.is_empty() || !pending.is_empty() {
                blank = true;
            }
            continue;
        }
        let lt = &toks[range.clone()];
        let indent = indent_of(&stack, lt);
        for (c, blank_before) in pending.drain(..) {
            if blank_before && !out.is_empty() {
                out.push(Out::Blank);
            }
            out.push(Out::Line { indent, code: String::new(), comment: Some(c) });
        }
        if blank && !out.is_empty() {
            out.push(Out::Blank);
        }
        blank = false;
        out.push(Out::Line { indent, code: spaced(lt), comment });
        step(&mut stack, toks, range.start, lt, indent);
    }
    for (c, blank_before) in pending {
        if blank_before && !out.is_empty() {
            out.push(Out::Blank);
        }
        out.push(Out::Line { indent: 0, code: String::new(), comment: Some(c) });
    }
    render(out)
}

/// The indentation of a line whose tokens are `lt`, from the frames open before it.
fn indent_of(stack: &[Frame], lt: &[Tok]) -> usize {
    let f = &stack[stack.len() - 1];
    let parent = |n: usize| &stack[stack.len().saturating_sub(n + 1)];
    let first = &lt[0];
    let w = first.text.as_str();
    let closes = first.is_kw("end") || first.kind == Kind::Punct && matches!(w, ")" | "]" | "}");
    if closes {
        // The frame this closes; a section closes with its unit, an arm with its `match`.
        let mut g = f;
        if first.is_kw("end") && g.kind == FrameKind::Case {
            g = parent(1);
        }
        if first.is_kw("end") && matches!(g.kind, FrameKind::Section(_)) {
            g = parent(if f.kind == FrameKind::Case { 2 } else { 1 });
        }
        return match g.kind {
            FrameKind::Routine(_) => g.opener + IND,
            _ => g.opener,
        };
    }
    if first.kind == Kind::Keyword {
        match (w, f.kind) {
            ("else" | "then", FrameKind::If) => return f.opener,
            ("case", FrameKind::Match) => return f.body,
            ("case", FrameKind::Case) => return parent(1).body,
            (_, FrameKind::Unit | FrameKind::Section(_)) if SECTIONS.contains(&w) => return 0,
            (_, FrameKind::Routine(_)) if CLAUSES.contains(&w) => return f.opener + IND,
            (_, FrameKind::Fn) if CLAUSES.contains(&w) => return f.opener,
            _ => {}
        }
    }
    let tagged = (lt.len() > 1 && first.kind == Kind::Word && lt[1].is(":"))
        || (lt.len() > 2 && first.text == "trusted" && lt[1].kind == Kind::Word && lt[2].is(":"));
    let leading = first.is_leading_operator() || first.kind == Kind::Punct && first.is(".");
    if f.holds_tags() {
        f.body + if tagged { 0 } else { IND }
    } else if f.kind == FrameKind::Section(Section::Representation) {
        f.body
    } else if f.kind == FrameKind::Bracket {
        f.body + if first.is_leading_operator() { IND } else { 0 }
    } else {
        f.body + if f.open_line || leading { IND } else { 0 }
    }
}

/// Opens and closes the frames of a line whose tokens are `lt`, starting at `toks[at]`, set at
/// `indent`.
fn step(stack: &mut Vec<Frame>, toks: &[Tok], at: usize, lt: &[Tok], indent: usize) {
    for (k, t) in lt.iter().enumerate() {
        let w = t.text.as_str();
        let f = stack[stack.len() - 1].kind;
        let keyword = t.kind == Kind::Keyword;
        if keyword && matches!(w, "module" | "functions" | "program") && f == FrameKind::Top {
            stack.push(Frame::new(FrameKind::Unit, indent, indent));
        } else if keyword && w == "concept" && f == FrameKind::Top {
            stack.push(Frame::new(FrameKind::Concept, indent, indent + IND));
        } else if keyword && k == 0 && SECTIONS.contains(&w) && matches!(f, FrameKind::Unit | FrameKind::Section(_)) {
            if matches!(f, FrameKind::Section(_)) {
                stack.pop();
            }
            let section = match w {
                "representation" => Section::Representation,
                "invariant" => Section::Invariant,
                _ => Section::Routines,
            };
            stack.push(Frame::new(FrameKind::Section(section), 0, IND));
        } else if k == 0
            && matches!(f, FrameKind::Concept | FrameKind::Section(Section::Routines))
            && (t.is_kw("law") || routine_follows(toks, at) || lt.iter().any(|u| u.kind == Kind::Keyword && CLAUSES.contains(&u.text.as_str())))
        {
            stack.push(Frame::new(FrameKind::Routine(Clause::Header), indent, indent + 2 * IND));
        } else if keyword && k == 0 && CLAUSES.contains(&w) && matches!(f, FrameKind::Routine(_)) {
            let clause = match w {
                "require" => Clause::Require,
                "variant" => Clause::Variant,
                "trigger" => Clause::Trigger,
                "do" => Clause::Do,
                "foreign" | "export" => Clause::Foreign,
                _ => Clause::Ensure,
            };
            let top = stack.len() - 1;
            stack[top].kind = FrameKind::Routine(clause);
        } else if keyword && w == "if" {
            let opener = if k > 0 && lt[k - 1].is("=") { indent + IND } else { indent };
            stack.push(Frame::new(FrameKind::If, opener, opener + IND));
        } else if keyword && w == "match" {
            stack.push(Frame::new(FrameKind::Match, indent, indent + IND));
        } else if keyword && w == "case" && matches!(f, FrameKind::Match | FrameKind::Case) {
            if f == FrameKind::Case {
                stack.pop();
            }
            let arm = stack[stack.len() - 1].body;
            stack.push(Frame::new(FrameKind::Case, arm, arm + IND));
        } else if keyword && w == "fn" {
            stack.push(Frame::new(FrameKind::Fn, indent, indent + IND));
        } else if keyword && w == "with" && lt.get(k + 1).is_some_and(|n| n.is("IO")) {
            stack.push(Frame::new(FrameKind::Io, indent, indent + IND));
        } else if keyword && matches!(w, "check" | "assume") {
            stack.push(Frame::new(FrameKind::Check, indent, indent + IND));
        } else if t.kind == Kind::Punct && matches!(w, "(" | "[" | "{") {
            let deep = f == FrameKind::Routine(Clause::Header);
            stack.push(Frame::new(FrameKind::Bracket, indent, indent + if deep { 2 * IND } else { IND }));
        } else if t.kind == Kind::Punct && matches!(w, ")" | "]" | "}") {
            while stack.len() > 1 && stack[stack.len() - 1].kind != FrameKind::Bracket {
                stack.pop();
            }
            if stack.len() > 1 {
                stack.pop();
            }
        } else if keyword && w == "end" {
            if stack[stack.len() - 1].kind == FrameKind::Case {
                stack.pop();
            }
            if matches!(stack[stack.len() - 1].kind, FrameKind::Section(_)) {
                stack.pop();
            }
            if stack.len() > 1 {
                stack.pop();
            }
        }
    }
    let top = stack.len() - 1;
    let last = &lt[lt.len() - 1];
    let f = &stack[top];
    let open = matches!(last.text.as_str(), "=" | ":" | "." | "->" | "<-") && last.kind == Kind::Punct
        || last.is_kw("not")
        || last.is(",") && f.kind != FrameKind::Bracket;
    stack[top].open_line = open;
}

/// The tokens of a line with the spaces between them.
fn spaced(lt: &[Tok]) -> String {
    let mut out = String::new();
    let mut quantifiers = 0usize; // `forall` and `exists` whose `.` is still to come
    let mut braces: Vec<bool> = Vec::new(); // whether each open `{` is a list of names to export to
    let mut prev: Option<&Tok> = None;
    let mut prev_quant_dot = false;
    let mut prev_unary = false;
    for t in lt {
        let w = t.text.as_str();
        let punct = t.kind == Kind::Punct;
        let quant_dot = punct
            && w == "."
            && quantifiers > 0
            && prev.is_some_and(|p| p.is("]") || p.kind == Kind::Word && p.text.starts_with(|c: char| c.is_ascii_uppercase()));
        if let Some(p) = prev {
            let names = (punct && w == "}" || p.is("{")) && braces.last().copied().unwrap_or(false);
            let after = if names {
                After::Names
            } else if prev_quant_dot {
                After::QuantifierDot
            } else if prev_unary {
                After::Sign
            } else {
                After::Plain
            };
            if space_between(p, t, after) {
                out.push(' ');
            }
        }
        if t.is_kw("forall") || t.is_kw("exists") {
            quantifiers += 1;
        }
        if quant_dot {
            quantifiers -= 1;
        }
        if punct && w == "{" {
            braces.push(prev.is_some_and(|p| p.kind == Kind::Keyword && SECTIONS.contains(&p.text.as_str())));
        }
        if punct && w == "}" {
            braces.pop();
        }
        prev_unary = punct && w == "-" && is_unary(prev);
        prev_quant_dot = quant_dot;
        out.push_str(w);
        prev = Some(t);
    }
    out
}

/// Whether a `-` after `prev` is the sign of what follows it.
fn is_unary(prev: Option<&Tok>) -> bool {
    match prev {
        None => true,
        Some(p) => {
            p.kind == Kind::Keyword && !p.is("end")
                || p.kind == Kind::Punct && (BINARY.contains(&p.text.as_str()) || matches!(p.text.as_str(), "(" | "[" | "{" | "," | ":" | ";"))
        }
    }
}

/// What is known of two tokens that follow each other on a line, beyond their text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum After {
    Plain,
    /// A brace among them encloses the names a section exports to, as in `{ANY}`.
    Names,
    /// The first is the `.` that ends a quantifier's variable.
    QuantifierDot,
    /// The first is the sign `-` of the second.
    Sign,
}

/// Whether one space separates `a` and `b`, which follow each other on a line.
fn space_between(a: &Tok, b: &Tok, after: After) -> bool {
    let (t, u) = (a.text.as_str(), b.text.as_str());
    let (ap, bp) = (a.kind == Kind::Punct, b.kind == Kind::Punct);
    if bp && matches!(u, ")" | "]" | "," | ";") || ap && matches!(t, "(" | "[") {
        return false;
    }
    if ap && t == "{" || bp && u == "}" {
        return after != After::Names;
    }
    if ap && t == "." {
        return after == After::QuantifierDot;
    }
    if bp && matches!(u, "." | ":" | "::") || ap && t == "::" {
        return false;
    }
    if ap && t == ":" {
        return true;
    }
    if bp && u == "(" {
        return !(a.kind == Kind::Word || ap && matches!(t, ")" | "]") || a.is_kw("fn"));
    }
    if bp && u == "[" {
        return !(a.kind == Kind::Word || ap && t == "]");
    }
    !(ap && t == "-" && after == After::Sign)
}

fn render(mut out: Vec<Out>) -> String {
    while matches!(out.last(), Some(Out::Blank)) {
        out.pop();
    }
    // Comments after code on lines in a row at one level start in one column.
    let width = |s: &str| s.chars().count();
    let mut i = 0;
    while i < out.len() {
        let key = |o: &Out| match o {
            Out::Line { indent, code, comment: Some(_) } if !code.is_empty() => Some(*indent),
            _ => None,
        };
        let Some(level) = key(&out[i]) else {
            i += 1;
            continue;
        };
        let mut j = i;
        while j < out.len() && key(&out[j]) == Some(level) {
            j += 1;
        }
        let column = out[i..j]
            .iter()
            .map(|o| match o {
                Out::Line { code, .. } => width(code),
                Out::Blank => 0,
            })
            .max()
            .unwrap_or(0)
            + 2;
        for o in &mut out[i..j] {
            if let Out::Line { code, .. } = o {
                let pad = column - width(code);
                code.push_str(&" ".repeat(pad));
            }
        }
        i = j;
    }
    let mut text = String::new();
    for o in out {
        if let Out::Line { indent, code, comment } = o {
            text.push_str(&" ".repeat(indent));
            text.push_str(&code);
            text.push_str(comment.as_deref().unwrap_or(""));
        }
        text.push('\n');
    }
    text
}

fn usage(msg: &str) -> i32 {
    eprintln!("[ERROR] gardelc fmt: {msg}");
    eprintln!("Usage: gardelc fmt [PATH ...] [--check]");
    eprintln!("  each PATH is a .gdl file or a directory, whose .gdl files are searched recursively, skipping build/ and target/ (default `.`)");
    eprintln!("  --check  change nothing, list the files that are not formatted, and exit with 1 if there are any");
    2
}

/// Runs `gardelc fmt` and returns its exit status: 0 when every file is formatted (or with
/// `--check`, already was), 1 when a file could not be read or formatted or, with `--check`, is
/// not formatted, and 2 for a wrong command line.
pub(crate) fn run(args: &[String]) -> i32 {
    let mut check = false;
    let mut paths = Vec::new();
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            s if s.starts_with("--") => return usage(&format!("unknown flag `{s}`")),
            s => paths.push(s.to_string()),
        }
    }
    if paths.is_empty() {
        paths.push(".".to_string());
    }
    let mut files = Vec::new();
    for p in &paths {
        if std::path::Path::new(p).is_dir() {
            match crate::gdl_files_in_dir(p, None) {
                Ok(found) => files.extend(found),
                Err(e) => return usage(&e),
            }
        } else if std::path::Path::new(p).is_file() {
            files.push(p.clone());
        } else {
            return usage(&format!("`{p}` is neither a file nor a directory"));
        }
    }
    let (mut changed, mut failed) = (0usize, 0usize);
    for file in &files {
        let source = match fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[ERROR] {file}: {e}");
                failed += 1;
                continue;
            }
        };
        let formatted = match format_source(&source) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("[ERROR] {file}: not formatted: {e}");
                failed += 1;
                continue;
            }
        };
        if formatted == source {
            continue;
        }
        changed += 1;
        if check {
            println!("{file}");
        } else if let Err(e) = fs::write(file, formatted) {
            eprintln!("[ERROR] {file}: {e}");
            failed += 1;
        }
    }
    let n = files.len();
    if check {
        println!("{changed} of {n} files not formatted");
    } else {
        println!("{changed} of {n} files formatted");
    }
    i32::from(failed > 0 || check && changed > 0)
}

#[cfg(test)]
mod tests {
    use super::format_source;

    fn fmt(s: &str) -> String {
        format_source(s).expect("formats")
    }

    #[test]
    fn a_module_takes_the_style() {
        let messy = "module   M\n\n\n  create {ANY}\n make(x:NAT):M\n do\n { n=x }\n   ensure\nset: Result.n=x\n end\nrepresentation {ANY}\n n: NAT\nend\n\n";
        let want = "module M\n\ncreate {ANY}\n  make(x: NAT): M\n    do\n      { n = x }\n    ensure\n      set: Result.n = x\n    end\nrepresentation {ANY}\n  n: NAT\nend\n";
        assert_eq!(fmt(messy), want);
        assert_eq!(fmt(want), want);
    }

    #[test]
    fn blocks_go_one_level_deeper() {
        let src = "module M\ncreate {ANY}\nf(x: NAT): NAT\ndo\nif x = 0 then\n1\nelse if x = 1 then\nmatch Some(x)\ncase Some(y) then y\ncase None then\n0\nend\nelse\nlet z = if x > 9 then\n9\nelse\nx\nend\nz\nend end\nend\nend\n";
        let want = "module M\ncreate {ANY}\n  f(x: NAT): NAT\n    do\n      if x = 0 then\n        1\n      else if x = 1 then\n        match Some(x)\n          case Some(y) then y\n          case None then\n            0\n        end\n      else\n        let z = if x > 9 then\n            9\n          else\n            x\n          end\n        z\n      end end\n    end\nend\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    fn spaces_follow_the_tokens() {
        let src = "module M\nfeature {ANY}\nf ( xs : LIST [ NAT ] , g : NAT->NAT ) : BOOL\ndo\nforall k : NAT . k<xs.length implies g ( k ) = -1 + LIST_OPS.at ( xs , k )\nend\nend\n";
        let want = "module M\nfeature {ANY}\n  f(xs: LIST[NAT], g: NAT -> NAT): BOOL\n    do\n      forall k: NAT. k < xs.length implies g(k) = -1 + LIST_OPS.at(xs, k)\n    end\nend\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    fn comments_are_kept_and_line_up() {
        let src = "-- The module.\n\n\nmodule M\n   -- Makes one.\ncreate {ANY}\nf: NAT\ndo\n1 -- one\nend\ng: NAT\ndo\nif True then 1 -- a\nelse 22 end -- b\nend\nend\n-- after\n";
        let want = "-- The module.\n\nmodule M\n-- Makes one.\ncreate {ANY}\n  f: NAT\n    do\n      1  -- one\n    end\n  g: NAT\n    do\n      if True then 1  -- a\n      else 22 end     -- b\n    end\nend\n-- after\n";
        assert_eq!(fmt(src), want);
    }

    #[test]
    fn line_endings_are_kept() {
        assert_eq!(fmt("module M\r\nend\r\n"), "module M\r\nend\r\n");
        assert_eq!(fmt("module M\nend"), "module M\nend\n");
    }

    /// Every `.gdl` file of the repository: formatting it twice gives what formatting it once
    /// does, so does formatting it with every line's indentation and spaces taken away, and the
    /// formatted file parses to the same tree.
    #[test]
    fn every_file_formats_to_one_text_with_the_same_tree() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let files = crate::gdl_files_in_dir(&root.to_string_lossy(), None).expect("the repository");
        assert!(files.len() > 300, "{} files", files.len());
        let tree = |s: &str| {
            let tokens = crate::tokenize(s).expect("lexes");
            format!("{:?}", crate::Parser::new(tokens).parse_file().expect("parses"))
        };
        for file in &files {
            let source = std::fs::read_to_string(file).expect("readable").replace("\r\n", "\n");
            // A test's input that is meant not to parse.
            let parses = crate::tokenize(&source).is_ok_and(|t| crate::Parser::new(t).parse_file().is_ok());
            if !parses {
                assert!(format_source(&source).is_err(), "{file}");
                continue;
            }
            let once = fmt(&source);
            assert_eq!(fmt(&once), once, "{file}: a second run changes it");
            // Squeezed: no indentation, and runs of spaces outside literals and comments as one.
            let squeezed: String = once
                .lines()
                .map(|l| {
                    let t = l.trim_start();
                    if t.contains('"') || t.contains('\'') || t.contains("--") { t.to_string() } else { t.split_whitespace().collect::<Vec<_>>().join(" ") }
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(fmt(&squeezed), once, "{file}: the squeezed text formats otherwise");
            assert_eq!(tree(&once), tree(&source), "{file}: the tree changed");
        }
    }

    #[test]
    fn a_file_that_does_not_parse_is_refused() {
        assert!(format_source("module M\nfeature {ANY}\nf: NAT do 1\nend\n").is_err());
        assert!(format_source("module M \"open\nend\n").is_err());
    }
}

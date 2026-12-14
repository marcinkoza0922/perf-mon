//! The process filter query language.
//!
//! A query is a list of space-separated terms; a process must match every term.
//!
//! | Term              | Meaning                                              |
//! |-------------------|------------------------------------------------------|
//! | `fire`            | name or command line contains "fire" (any case)      |
//! | `1234`            | pid is 1234, or name/command contains "1234"         |
//! | `"two words"`     | quoted text, may contain spaces                      |
//! | `user:root`       | `name:`, `cmd:`, `user:`, `state:` substring match   |
//! | `pid:42` `ppid:1` | exact id match                                       |
//! | `under:1234`      | pid 1234 and everything it (transitively) forked     |
//! | `cpu>5`           | numeric compare: `> >= < <= =` on `cpu`, `mem`,      |
//! |                   | `threads`, `read`, `write`, `gpu`, `vram`, `pid`,    |
//! |                   | `ppid`                                               |
//! | `mem>1.5g`        | byte fields take `k`, `m`, `g` suffixes; bare = MiB  |
//! | `-name:kworker`   | a leading `-` or `!` negates any term                |
//! | `--verbose`       | a leading `--` is literal text (command-line flags)  |

use crate::sampler::ProcInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextField {
    Name,
    Cmd,
    User,
    State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumField {
    Pid,
    Ppid,
    Cpu,
    Mem,
    Threads,
    Read,
    Write,
    Gpu,
    GpuMem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl Op {
    fn apply(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Op::Eq => (lhs - rhs).abs() < f64::EPSILON.max(rhs.abs() * 1e-9),
            Op::Gt => lhs > rhs,
            Op::Ge => lhs >= rhs,
            Op::Lt => lhs < rhs,
            Op::Le => lhs <= rhs,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    /// Free text: name or command line contains it; a number also matches the pid.
    Text(String),
    Field(TextField, String),
    Num(NumField, Op, f64),
    /// The process and all of its descendants.
    Under(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clause {
    pub term: Term,
    pub negate: bool,
}

/// A parsed query. Terms that failed to parse are reported in `errors` and
/// otherwise ignored, so a half-typed query still filters by its valid part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub clauses: Vec<Clause>,
    pub errors: Vec<String>,
}

/// What a filter needs to know about the process tree.
pub trait Ancestry {
    /// True when `pid` is `ancestor` or descends from it.
    fn is_within(&self, pid: u32, ancestor: u32) -> bool;
}

impl Filter {
    pub fn parse(query: &str) -> Self {
        let mut filter = Filter::default();
        for token in tokenize(query) {
            match parse_clause(&token) {
                Ok(Some(clause)) => filter.clauses.push(clause),
                Ok(None) => {}
                Err(err) => filter.errors.push(err),
            }
        }
        filter
    }

    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    /// The pids named by `under:` terms, which need the process tree to evaluate.
    pub fn under_pids(&self) -> impl Iterator<Item = u32> + '_ {
        self.clauses.iter().filter_map(|c| match c.term {
            Term::Under(pid) => Some(pid),
            _ => None,
        })
    }

    /// `cpu_scale` converts the stored per-core CPU % to what the user sees
    /// (1.0 for per-core, 1/cores for whole-machine), so `cpu>5` means what
    /// the CPU column shows.
    pub fn matches(&self, p: &ProcInfo, cpu_scale: f32, tree: &dyn Ancestry) -> bool {
        self.clauses
            .iter()
            .all(|c| term_matches(&c.term, p, cpu_scale, tree) != c.negate)
    }
}

fn term_matches(term: &Term, p: &ProcInfo, cpu_scale: f32, tree: &dyn Ancestry) -> bool {
    match term {
        Term::Text(needle) => {
            contains_ci(&p.name, needle)
                || contains_ci(&p.cmd, needle)
                || needle.parse::<u32>().is_ok_and(|pid| pid == p.pid)
        }
        Term::Field(field, needle) => match field {
            TextField::Name => contains_ci(&p.name, needle),
            TextField::Cmd => contains_ci(&p.cmd, needle),
            TextField::User => contains_ci(&p.user, needle),
            TextField::State => contains_ci(p.state.label(), needle),
        },
        Term::Num(field, op, rhs) => {
            let lhs = match field {
                NumField::Pid => p.pid as f64,
                NumField::Ppid => match p.ppid {
                    Some(ppid) => ppid as f64,
                    None => return false,
                },
                NumField::Cpu => (p.cpu * cpu_scale) as f64,
                NumField::Mem => p.mem as f64,
                NumField::Threads => p.threads as f64,
                NumField::Read => p.disk_read as f64,
                NumField::Write => p.disk_write as f64,
                NumField::Gpu => p.gpu as f64,
                NumField::GpuMem => p.gpu_mem as f64,
            };
            op.apply(lhs, *rhs)
        }
        Term::Under(ancestor) => tree.is_within(p.pid, *ancestor),
    }
}

/// Case-insensitive substring test. `needle` is already lower-case.
fn contains_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h
            .windows(n.len())
            .any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
    }
    haystack.to_lowercase().contains(needle)
}

/// Splits on whitespace, keeping double-quoted runs together (quotes removed).
fn tokenize(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in query.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn parse_clause(token: &str) -> Result<Option<Clause>, String> {
    // `--flag` searches for a literal command-line flag rather than negating `-flag`.
    if token.starts_with("--") {
        return Ok(Some(Clause {
            term: Term::Text(token.to_lowercase()),
            negate: false,
        }));
    }
    let (negate, body) = match token.strip_prefix(['-', '!']) {
        Some(rest) if !rest.is_empty() => (true, rest),
        _ => (false, token),
    };
    // A lone "-" or "!" while typing is not an error, just nothing yet.
    if body.is_empty() || body == "-" || body == "!" {
        return Ok(None);
    }
    let term = parse_term(body)?;
    Ok(term.map(|term| Clause { term, negate }))
}

fn parse_term(body: &str) -> Result<Option<Term>, String> {
    // Comparison operators: find the first operator character.
    if let Some(pos) = body.find(['>', '<', '=']) {
        let (key, rest) = body.split_at(pos);
        if key.is_empty() {
            return Ok(Some(Term::Text(body.to_lowercase())));
        }
        let (op, value) = if let Some(v) = rest.strip_prefix(">=") {
            (Op::Ge, v)
        } else if let Some(v) = rest.strip_prefix("<=") {
            (Op::Le, v)
        } else if let Some(v) = rest.strip_prefix('>') {
            (Op::Gt, v)
        } else if let Some(v) = rest.strip_prefix('<') {
            (Op::Lt, v)
        } else {
            (Op::Eq, rest.trim_start_matches('='))
        };
        let Some(field) = num_field(key) else {
            return Err(format!("unknown numeric field \"{key}\""));
        };
        if value.is_empty() {
            return Ok(None);
        }
        let number = parse_number(field, value)
            .ok_or_else(|| format!("\"{value}\" is not a number"))?;
        return Ok(Some(Term::Num(field, op, number)));
    }

    if let Some((key, value)) = body.split_once(':') {
        let key_l = key.to_lowercase();
        if value.is_empty() {
            return Ok(None);
        }
        if matches!(key_l.as_str(), "under" | "tree" | "subtree") {
            let pid = value
                .parse::<u32>()
                .map_err(|_| format!("under: needs a pid, got \"{value}\""))?;
            return Ok(Some(Term::Under(pid)));
        }
        if let Some(field) = text_field(&key_l) {
            return Ok(Some(Term::Field(field, value.to_lowercase())));
        }
        if let Some(field) = num_field(&key_l) {
            let number = parse_number(field, value)
                .ok_or_else(|| format!("\"{value}\" is not a number"))?;
            return Ok(Some(Term::Num(field, Op::Eq, number)));
        }
        return Err(format!("unknown field \"{key}\""));
    }

    Ok(Some(Term::Text(body.to_lowercase())))
}

fn text_field(key: &str) -> Option<TextField> {
    Some(match key {
        "name" | "n" => TextField::Name,
        "cmd" | "command" | "c" => TextField::Cmd,
        "user" | "u" => TextField::User,
        "state" | "status" | "s" => TextField::State,
        _ => return None,
    })
}

fn num_field(key: &str) -> Option<NumField> {
    Some(match key.to_lowercase().as_str() {
        "pid" | "p" => NumField::Pid,
        "ppid" | "parent" => NumField::Ppid,
        "cpu" => NumField::Cpu,
        "mem" | "memory" | "rss" => NumField::Mem,
        "threads" | "thr" | "t" => NumField::Threads,
        "read" | "r" => NumField::Read,
        "write" | "w" => NumField::Write,
        "gpu" => NumField::Gpu,
        "vram" | "gpumem" | "gmem" => NumField::GpuMem,
        _ => return None,
    })
}

/// Parses a number with an optional unit. Byte fields accept `k`, `m`, `g`, `t`
/// (binary multiples, optional trailing `b`/`ib`); a bare number means MiB.
fn parse_number(field: NumField, raw: &str) -> Option<f64> {
    let s = raw.trim().trim_end_matches('%').to_lowercase();
    let is_bytes = matches!(
        field,
        NumField::Mem | NumField::Read | NumField::Write | NumField::GpuMem
    );
    if !is_bytes {
        return s.parse::<f64>().ok().filter(|v| v.is_finite());
    }
    let s = s
        .trim_end_matches("/s")
        .trim_end_matches("ib")
        .trim_end_matches('b');
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let value: f64 = num.parse().ok().filter(|v: &f64| v.is_finite())?;
    let mult = match unit {
        "" | "m" => 1024.0 * 1024.0,
        "k" => 1024.0,
        "g" => 1024.0 * 1024.0 * 1024.0,
        "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(value * mult)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::test_support::proc_info;

    struct NoTree;
    impl Ancestry for NoTree {
        fn is_within(&self, pid: u32, ancestor: u32) -> bool {
            pid == ancestor
        }
    }

    fn matches(query: &str, p: &ProcInfo) -> bool {
        let f = Filter::parse(query);
        assert!(f.errors.is_empty(), "unexpected errors for {query:?}: {:?}", f.errors);
        f.matches(p, 1.0, &NoTree)
    }

    #[test]
    fn empty_query_matches_everything() {
        let f = Filter::parse("   ");
        assert!(f.is_empty());
        assert!(f.matches(&proc_info(1, None, "x"), 1.0, &NoTree));
    }

    #[test]
    fn free_text_is_case_insensitive_over_name_and_cmd() {
        let p = proc_info(42, Some(1), "Firefox");
        assert!(matches("fire", &p));
        assert!(matches("FIREFOX", &p));
        assert!(matches("--flag", &p));
        assert!(!matches("chrome", &p));
    }

    #[test]
    fn numeric_text_matches_pid() {
        let p = proc_info(4242, Some(1), "worker");
        assert!(matches("4242", &p));
        assert!(!matches("4243", &p));
    }

    #[test]
    fn fields_and_negation() {
        let mut p = proc_info(7, Some(1), "sshd");
        p.user = "root".into();
        assert!(matches("user:ROOT", &p));
        assert!(matches("-user:tester", &p));
        assert!(matches("!name:bash", &p));
        assert!(!matches("-name:ssh", &p));
        assert!(matches("pid:7 ppid:1", &p));
        assert!(matches("state:sleep", &p));
    }

    #[test]
    fn numeric_comparisons_and_units() {
        let mut p = proc_info(9, Some(1), "db");
        p.cpu = 12.0;
        p.mem = 600 * 1024 * 1024;
        p.threads = 8;
        assert!(matches("cpu>5", &p));
        assert!(matches("cpu>=12", &p));
        assert!(!matches("cpu<12", &p));
        assert!(matches("mem>500", &p), "bare byte values are MiB");
        assert!(matches("mem<1g", &p));
        assert!(matches("mem>500mib", &p));
        assert!(matches("threads=8", &p));
        assert!(matches("cpu>5%", &p));
        p.gpu = 30.0;
        p.gpu_mem = 512 * 1024 * 1024;
        assert!(matches("gpu>20", &p));
        assert!(!matches("gpu>50", &p));
        assert!(matches("vram>=512m", &p));
        assert!(matches("vram<1g", &p));
    }

    #[test]
    fn cpu_scale_applies_to_comparisons() {
        let mut p = proc_info(9, Some(1), "db");
        p.cpu = 40.0; // 40% of one core
        let f = Filter::parse("cpu>20");
        assert!(f.matches(&p, 1.0, &NoTree));
        assert!(!f.matches(&p, 0.25, &NoTree), "10% of a 4-core machine");
    }

    #[test]
    fn quoted_terms_keep_spaces() {
        let p = proc_info(3, Some(1), "foo");
        assert!(matches("\"bin/foo --flag\"", &p));
        assert!(!matches("\"foo  --flag\"", &p));
    }

    #[test]
    fn invalid_terms_are_reported_and_ignored() {
        let f = Filter::parse("fire cpu>abc bogus:1 mem>3x");
        assert_eq!(f.clauses.len(), 1);
        assert_eq!(f.errors.len(), 3);
    }

    #[test]
    fn incomplete_terms_are_not_errors() {
        for q in ["cpu>", "user:", "-", "!"] {
            let f = Filter::parse(q);
            assert!(f.errors.is_empty(), "{q}: {:?}", f.errors);
            assert!(f.is_empty(), "{q}");
        }
    }

    #[test]
    fn under_terms_use_ancestry() {
        struct Tree;
        impl Ancestry for Tree {
            fn is_within(&self, pid: u32, ancestor: u32) -> bool {
                // 3 -> 2 -> 1
                matches!((pid, ancestor), (3, 2) | (3, 1) | (2, 1)) || pid == ancestor
            }
        }
        let f = Filter::parse("under:2");
        assert_eq!(f.under_pids().collect::<Vec<_>>(), vec![2]);
        assert!(f.matches(&proc_info(3, Some(2), "c"), 1.0, &Tree));
        assert!(f.matches(&proc_info(2, Some(1), "b"), 1.0, &Tree));
        assert!(!f.matches(&proc_info(1, None, "a"), 1.0, &Tree));
        assert!(!Filter::parse("under:x").errors.is_empty());
    }

    #[test]
    fn contains_ci_handles_unicode() {
        assert!(contains_ci("Ünïcode-Prozess", "prozess"));
        assert!(contains_ci("abc", ""));
        assert!(!contains_ci("ab", "abc"));
    }
}

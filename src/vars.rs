use std::collections::BTreeMap;
use std::str::FromStr;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::name::VarName;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Var {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<Date>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Vars(pub BTreeMap<VarName, Var>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    On(Date),
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Sh,
    Fish,
}

impl FromStr for Expiry {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        if s == "none" {
            return Ok(Expiry::Never);
        }
        // strptime, not parse(): ISO parse rejects "2026-1-5" and accepts "20260131"
        Date::strptime("%Y-%m-%d", s)
            .map(Expiry::On)
            .map_err(|_| format!("invalid expiry {s:?}: use YYYY-MM-DD or none").into())
    }
}

/// None keeps the field; an empty comment and `Expiry::Never` clear it.
fn apply_meta(var: &mut Var, comment: Option<String>, expires: Option<Expiry>) {
    if let Some(c) = comment {
        var.comment = Some(c).filter(|c| !c.is_empty());
    }
    if let Some(e) = expires {
        var.expires = match e {
            Expiry::On(d) => Some(d),
            Expiry::Never => None,
        };
    }
}

fn check_nul(name: &VarName, value: &str) -> Result<()> {
    if value.contains('\0') {
        return Err(format!("value of {name} contains a NUL byte").into());
    }
    Ok(())
}

impl Vars {
    /// The variable `name`, or an error that names it.
    pub fn get(&self, name: &VarName) -> Result<&Var> {
        let var = self.0.get(name);
        var.ok_or_else(|| format!("variable {name} does not exist").into())
    }

    pub fn set(
        &mut self,
        name: VarName,
        value: Option<String>,
        comment: Option<String>,
        expires: Option<Expiry>,
    ) -> Result<()> {
        let mut var = match value {
            Some(value) => {
                check_nul(&name, &value)?;
                Var {
                    value,
                    ..self.0.get(&name).cloned().unwrap_or_default()
                }
            }
            None => self.get(&name)?.clone(),
        };
        apply_meta(&mut var, comment, expires);
        self.0.insert(name, var);
        Ok(())
    }

    pub fn unset(&mut self, names: &[VarName]) -> Result<()> {
        names.iter().try_for_each(|n| self.get(n).map(|_| ()))?;
        names.iter().for_each(|n| {
            self.0.remove(n);
        });
        Ok(())
    }

    pub fn merge(&mut self, pairs: Vec<(VarName, String)>) -> Result<()> {
        pairs.iter().try_for_each(|(n, v)| check_nul(n, v))?;
        for (name, value) in pairs {
            self.0.entry(name).or_default().value = value;
        }
        Ok(())
    }
}

fn parse_line(line: &str) -> Result<Option<(VarName, String)>> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, value) = line.split_once('=').ok_or("missing '='".to_string())?;
    // Do not echo the text: in a malformed file it can be a piece of a secret.
    let name: VarName = name
        .parse()
        .map_err(|_| "invalid variable name, use [A-Za-z_][A-Za-z0-9_]*".to_string())?;
    check_nul(&name, value)?;
    Ok(Some((name, value.to_string())))
}

pub fn parse_dotenv(text: &str) -> Result<Vec<(VarName, String)>> {
    let lines = text.lines().enumerate();
    let parsed = lines.filter_map(|(i, l)| {
        parse_line(l)
            .map_err(|e| Error::from(format!("line {}: {e}", i + 1)))
            .transpose()
    });
    parsed.collect()
}

pub fn to_dotenv(vars: &Vars, only: &[VarName]) -> Result<String> {
    only.iter().try_for_each(|n| vars.get(n).map(|_| ()))?;
    let mut out = String::new();
    for (name, var) in vars
        .0
        .iter()
        .filter(|(n, _)| only.is_empty() || only.contains(n))
    {
        // shortcut: raw format cannot hold CR/LF, upgrade = quoted dotenv
        if var.value.contains(['\n', '\r']) {
            return Err(
                format!("value of {name} contains a line break, dotenv cannot hold it").into(),
            );
        }
        out.push_str(&format!("{name}={}\n", var.value));
    }
    Ok(out)
}

/// A terminal acts on control characters (title, screen, cursor), so raw dotenv text with one
/// must not reach it. Line feed and tab are layout only.
pub fn check_terminal_safe(text: &str) -> Result<()> {
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("refusing to print control characters to a terminal; \
                    send the output to a pipe or a file, or use list --reveal"
            .to_string()
            .into());
    }
    Ok(())
}

/// Quote and backslash go outside the single quotes, as \' and \\: sh, bash, zsh and fish then
/// read the same value (fish treats \' and \\ inside single quotes as escapes), so the output of
/// either dialect stays data in every shell that evaluates it.
fn quote(value: &str) -> String {
    let outside = |c: char| match c {
        '\'' | '\\' => format!("'\\{c}'"),
        c => c.to_string(),
    };
    format!("'{}'", value.chars().map(outside).collect::<String>())
}

/// bash 5.3 and zsh 5.9 evaluate the text of these parameters as arithmetic, when it is assigned
/// or when zsh reads it as a number (before a prompt, in the line editor, after a command, on
/// pushd), and a subscript in it runs command substitution, whatever the quoting.
const SHELL_NUMBERS: &[&str] = &[
    "BAUD",
    "COLUMNS",
    "DIRSTACKSIZE",
    "EGID",
    "ERRNO",
    "EUID",
    "FUNCNEST",
    "GID",
    "HISTCMD",
    "HISTSIZE",
    "KEYTIMEOUT",
    "LINES",
    "LISTMAX",
    "LOGCHECK",
    "MAILCHECK",
    "OPTIND",
    "PERIOD",
    "RANDOM",
    "REPORTMEMORY",
    "REPORTTIME",
    "SAVEHIST",
    "SECONDS",
    "SHLVL",
    "SRANDOM",
    "TMOUT",
    "TRY_BLOCK_ERROR",
    "TRY_BLOCK_INTERRUPT",
    "UID",
    "ZFTP_TMOUT",
    "ZLE_RPROMPT_INDENT",
];

/// Digits with an optional sign: no subscript fits. No leading zero (octal in bash) and no
/// fraction: bash stops the whole `eval` at `08` or `0.5`. Only zsh reads REPORTTIME, and it
/// takes `0.5` there.
fn plain_number(name: &str, v: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let whole = |s: &str| digits(s) && (s == "0" || !s.starts_with('0'));
    let v = v.strip_prefix('-').unwrap_or(v);
    match v.split_once('.') {
        Some((w, fraction)) => name == "REPORTTIME" && whole(w) && digits(fraction),
        None => whole(v),
    }
}

/// Shell code for `eval`. sh output refuses a shell number parameter that holds more than a number.
pub fn exports(vars: &Vars, shell: Shell) -> Result<String> {
    let unsafe_number = |(n, v): &(&VarName, &Var)| {
        SHELL_NUMBERS.contains(&n.as_ref()) && !plain_number(n.as_ref(), &v.value)
    };
    if let (Shell::Sh, Some((n, _))) = (shell, vars.0.iter().find(unsafe_number)) {
        return Err(format!(
            "{n} is a number in bash or zsh: its value must be a plain number, such as 60"
        )
        .into());
    }
    let line = |(n, v): (&VarName, &Var)| match shell {
        Shell::Sh => format!("export {n}={}\n", quote(&v.value)),
        Shell::Fish => format!("set -gx {n} {}\n", quote(&v.value)),
    };
    Ok(vars.0.iter().map(line).collect())
}

pub fn unsets(vars: &Vars, shell: Shell) -> String {
    let prefix = match shell {
        Shell::Sh => "unset",
        Shell::Fish => "set -e",
    };
    vars.0.keys().map(|n| format!("{prefix} {n}\n")).collect()
}

pub fn expired(vars: &Vars, today: Date) -> Vec<(&VarName, Date)> {
    let dated = vars.0.iter().filter_map(|(n, v)| Some((n, v.expires?)));
    dated.filter(|(_, d)| *d < today).collect()
}

/// Control characters as Rust escapes, for text that reaches a terminal.
pub fn escape(s: &str) -> String {
    let one = |c: char| match c {
        '\n' | '\r' | '\t' => c.escape_default().to_string(),
        c if c.is_control() => c.escape_unicode().to_string(),
        c => c.to_string(),
    };
    s.chars().map(one).collect()
}

fn expires_cell(var: &Var, today: Date) -> String {
    match var.expires {
        Some(d) if d < today => format!("{d} (expired)"),
        Some(d) => d.to_string(),
        None => String::new(),
    }
}

fn row(name: &VarName, var: &Var, reveal: bool, today: Date, cols: (bool, bool)) -> Vec<String> {
    let value = if reveal {
        escape(&var.value)
    } else {
        "********".into()
    };
    let mut row = vec![name.to_string(), value];
    if cols.0 {
        row.push(expires_cell(var, today));
    }
    if cols.1 {
        row.push(escape(var.comment.as_deref().unwrap_or("")));
    }
    row
}

fn format_rows(rows: &[Vec<String>]) -> String {
    let width = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..rows[0].len()).map(width).collect();
    let mut out = String::new();
    for r in rows {
        let cells: Vec<String> = r
            .iter()
            .zip(&widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect();
        out.push_str(cells.join("  ").trim_end());
        out.push('\n');
    }
    out
}

pub fn render_table(vars: &Vars, reveal: bool, today: Date) -> String {
    let cols = (
        vars.0.values().any(|v| v.expires.is_some()),
        vars.0.values().any(|v| v.comment.is_some()),
    );
    let mut header = vec!["NAME".to_string(), "VALUE".into()];
    if cols.0 {
        header.push("EXPIRES".into());
    }
    if cols.1 {
        header.push("COMMENT".into());
    }
    let mut rows = vec![header];
    rows.extend(vars.0.iter().map(|(n, v)| row(n, v, reveal, today, cols)));
    format_rows(&rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> VarName {
        s.parse().unwrap()
    }

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn vars(pairs: &[(&str, &str)]) -> Vars {
        let mut v = Vars::default();
        for (k, val) in pairs {
            v.set(n(k), Some(val.to_string()), None, None).unwrap();
        }
        v
    }

    fn err<T: std::fmt::Debug>(r: Result<T>) -> String {
        r.unwrap_err().to_string()
    }

    // ---- Expiry
    #[test]
    fn expiry_parses_date_and_none() {
        assert_eq!(
            "2026-01-31".parse::<Expiry>().unwrap(),
            Expiry::On(d("2026-01-31"))
        );
        assert_eq!("none".parse::<Expiry>().unwrap(), Expiry::Never);
        let msg = err("tomorrow".parse::<Expiry>());
        assert!(
            msg.contains("tomorrow") && msg.contains("YYYY-MM-DD"),
            "{msg}"
        );
    }

    #[test]
    fn expiry_accepts_unpadded_and_rejects_other_forms() {
        assert_eq!(
            "2026-1-5".parse::<Expiry>().unwrap(),
            Expiry::On(d("2026-01-05"))
        );
        assert_eq!(
            "2024-02-29".parse::<Expiry>().unwrap(),
            Expiry::On(d("2024-02-29"))
        );
        for bad in [
            "2026-02-29",
            "2026-13-01",
            "20260131",
            "2026-01-31T00:00",
            "2026/01/31",
            "",
        ] {
            assert!(bad.parse::<Expiry>().is_err(), "{bad:?} accepted");
        }
    }

    // ---- serde
    #[test]
    fn payload_json_omits_none_and_round_trips() {
        let mut v = vars(&[("A", "1")]);
        v.set(
            n("B"),
            Some("2".into()),
            Some("note".into()),
            Some(Expiry::On(d("2030-05-06"))),
        )
        .unwrap();
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(
            json,
            r#"{"A":{"value":"1"},"B":{"value":"2","comment":"note","expires":"2030-05-06"}}"#
        );
        assert_eq!(serde_json::from_str::<Vars>(&json).unwrap(), v);
        assert!(serde_json::from_str::<Vars>(r#"{"bad name":{"value":"x"}}"#).is_err());
    }

    // ---- set
    #[test]
    fn set_creates_and_overwrites_keeping_meta() {
        let mut v = Vars::default();
        v.set(
            n("A"),
            Some("1".into()),
            Some("c".into()),
            Some(Expiry::On(d("2030-01-01"))),
        )
        .unwrap();
        v.set(n("A"), Some("2".into()), None, None).unwrap();
        let a = &v.0[&n("A")];
        assert_eq!(a.value, "2");
        assert_eq!(a.comment.as_deref(), Some("c"));
        assert_eq!(a.expires, Some(d("2030-01-01")));
    }

    #[test]
    fn set_comment_empty_clears_and_never_clears_expiry() {
        let mut v = Vars::default();
        v.set(
            n("A"),
            Some("1".into()),
            Some("c".into()),
            Some(Expiry::On(d("2030-01-01"))),
        )
        .unwrap();
        v.set(
            n("A"),
            Some("1".into()),
            Some(String::new()),
            Some(Expiry::Never),
        )
        .unwrap();
        let a = &v.0[&n("A")];
        assert_eq!((a.comment.clone(), a.expires), (None, None));
    }

    #[test]
    fn set_keep_value_changes_only_meta_and_needs_existing() {
        let mut v = vars(&[("A", "1")]);
        v.set(n("A"), None, Some("c".into()), None).unwrap();
        assert_eq!(v.0[&n("A")].value, "1");
        assert_eq!(v.0[&n("A")].comment.as_deref(), Some("c"));
        let before = v.clone();
        let msg = err(v.set(n("NOPE"), None, Some("c".into()), None));
        assert!(msg.contains("NOPE"), "{msg}");
        assert_eq!(v, before);
    }

    #[test]
    fn set_rejects_nul_naming_var_not_value() {
        let mut v = Vars::default();
        let msg = err(v.set(n("A"), Some("sec\0ret".into()), None, None));
        assert!(
            msg.contains('A') && msg.contains("NUL") && !msg.contains("sec"),
            "{msg}"
        );
        assert!(v.0.is_empty());
    }

    // ---- unset
    #[test]
    fn unset_removes_all_named() {
        let mut v = vars(&[("A", "1"), ("B", "2"), ("C", "3")]);
        v.unset(&[n("A"), n("C")]).unwrap();
        assert_eq!(v, vars(&[("B", "2")]));
    }

    #[test]
    fn unset_is_all_or_nothing() {
        let mut v = vars(&[("A", "1")]);
        let msg = err(v.unset(&[n("A"), n("MISSING")]));
        assert!(msg.contains("MISSING"), "{msg}");
        assert_eq!(v, vars(&[("A", "1")]));
    }

    // ---- merge
    #[test]
    fn merge_upserts_values_and_keeps_meta() {
        let mut v = Vars::default();
        v.set(n("A"), Some("1".into()), Some("c".into()), None)
            .unwrap();
        v.merge(vec![(n("A"), "9".into()), (n("B"), "2".into())])
            .unwrap();
        assert_eq!(v.0[&n("A")].value, "9");
        assert_eq!(v.0[&n("A")].comment.as_deref(), Some("c"));
        assert_eq!(v.0[&n("B")].value, "2");
    }

    #[test]
    fn merge_rejects_nul_and_changes_nothing() {
        let mut v = vars(&[("A", "1")]);
        let msg = err(v.merge(vec![(n("A"), "9".into()), (n("B"), "x\0y".into())]));
        assert!(msg.contains('B') && !msg.contains('x'), "{msg}");
        assert_eq!(v, vars(&[("A", "1")]));
    }

    // ---- dotenv
    #[test]
    fn dotenv_parse_rules() {
        let text = "# c\n\n  # indented\nA=1\nexport B=two words\nC=\nD=a=b\nE='q'\n  F=x";
        let got: Vec<(String, String)> = parse_dotenv(text)
            .unwrap()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let want: Vec<(String, String)> = [
            ("A", "1"),
            ("B", "two words"),
            ("C", ""),
            ("D", "a=b"),
            ("E", "'q'"),
            ("F", "x"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn dotenv_parse_strips_crlf() {
        let got = parse_dotenv("A=1\r\nB=2\r\n").unwrap();
        assert_eq!(got, vec![(n("A"), "1".into()), (n("B"), "2".into())]);
    }

    #[test]
    fn dotenv_parse_errors_have_line_numbers_and_no_values() {
        let msg = err(parse_dotenv("A=1\nnoequals"));
        assert!(msg.contains("line 2") && msg.contains('='), "{msg}");
        let msg = err(parse_dotenv("A=1\n\n1BAD=secret"));
        assert!(
            msg.contains("line 3")
                && msg.contains("invalid variable name")
                && !msg.contains("secret"),
            "{msg}"
        );
        // A base64 continuation line of a multi-line secret must not be echoed.
        let msg = err(parse_dotenv("A=1\nab+cd/ef=="));
        assert!(msg.contains("line 2") && !msg.contains("ab+cd"), "{msg}");
        let msg = err(parse_dotenv("A=se\0cret"));
        assert!(
            msg.contains("line 1") && msg.contains("NUL") && !msg.contains("se"),
            "{msg}"
        );
    }

    #[test]
    fn dotenv_to_dotenv_all_or_selected() {
        let v = vars(&[("B", "2"), ("A", "1")]);
        assert_eq!(to_dotenv(&v, &[]).unwrap(), "A=1\nB=2\n");
        assert_eq!(to_dotenv(&v, &[n("B")]).unwrap(), "B=2\n");
        let msg = err(to_dotenv(&v, &[n("ZZ")]));
        assert!(msg.contains("ZZ"), "{msg}");
    }

    #[test]
    fn dotenv_export_rejects_newline_naming_var() {
        for bad in ["x\ny", "x\r"] {
            let v = vars(&[("A", bad)]);
            let msg = err(to_dotenv(&v, &[]));
            assert!(msg.contains('A') && !msg.contains('x'), "{msg}");
        }
    }

    #[test]
    fn terminal_text_refuses_control_chars_except_newline_and_tab() {
        assert!(check_terminal_safe("A=1\tx\nB=é\n").is_ok());
        for bad in ["\u{1b}]0;T\u{7}", "\u{9b}2J", "\u{7f}", "a\rb"] {
            let msg = err(check_terminal_safe(bad));
            assert!(
                msg.ends_with("send the output to a pipe or a file, or use list --reveal")
                    && !msg.contains(bad),
                "{bad:?}: {msg}"
            );
        }
    }

    #[test]
    fn dotenv_round_trip_is_exact() {
        let v = vars(&[
            ("A", ""),
            ("B", "a=b"),
            ("C", "'q' \"d\" \\ $(x) #h"),
            ("D", " lead and trail "),
            ("E", "tab\t"),
        ]);
        let text = to_dotenv(&v, &[]).unwrap();
        let mut back = Vars::default();
        back.merge(parse_dotenv(&text).unwrap()).unwrap();
        assert_eq!(back, v);
    }

    // ---- shell
    #[test]
    fn sh_quoting() {
        let v = vars(&[
            ("A", "it's"),
            ("B", "a\\b"),
            ("C", "l1\nl2"),
            ("D", "$(x) `y` $Z"),
        ]);
        assert_eq!(
            exports(&v, Shell::Sh).unwrap(),
            "export A='it'\\''s'\nexport B='a'\\\\'b'\nexport C='l1\nl2'\nexport D='$(x) `y` $Z'\n"
        );
    }

    #[test]
    fn fish_quoting() {
        let v = vars(&[("A", "it's"), ("B", "a\\b"), ("C", "l1\nl2"), ("D", "$(x)")]);
        assert_eq!(
            exports(&v, Shell::Fish).unwrap(),
            "set -gx A 'it'\\''s'\nset -gx B 'a'\\\\'b'\nset -gx C 'l1\nl2'\nset -gx D '$(x)'\n"
        );
    }

    #[test]
    fn sh_integer_names_take_only_plain_numbers() {
        for ok in ["0", "42", "-5000"] {
            let v = vars(&[("SHLVL", ok), ("PLAIN", "x[$(y)]")]);
            assert!(exports(&v, Shell::Sh).is_ok(), "{ok}");
        }
        for ok in ["5", "0.5", "10.25"] {
            assert!(exports(&vars(&[("REPORTTIME", ok)]), Shell::Sh).is_ok());
        }
        for bad in ["08", "00.5", "1.", "1.2.3", "1.[$(x)]"] {
            assert!(exports(&vars(&[("REPORTTIME", bad)]), Shell::Sh).is_err());
        }
        for bad in [
            "0.5",
            "08",
            "-08",
            "",
            "-",
            "5a",
            "+5",
            "1 ",
            "1.",
            ".5",
            "1.2.3",
            "PPID[$(x)1]",
        ] {
            let v = vars(&[("SHLVL", bad)]);
            let msg = err(exports(&v, Shell::Sh));
            assert!(msg.contains("SHLVL"), "{bad:?}: {msg}");
            assert!(exports(&v, Shell::Fish).is_ok(), "{bad:?}");
        }
    }

    #[test]
    fn unset_code() {
        let v = vars(&[("B", "2"), ("A", "1")]);
        assert_eq!(unsets(&v, Shell::Sh), "unset A\nunset B\n");
        assert_eq!(unsets(&v, Shell::Fish), "set -e A\nset -e B\n");
    }

    // ---- expired
    #[test]
    fn expired_is_strictly_before_today() {
        let mut v = Vars::default();
        for (k, date) in [
            ("OLD", "2025-01-01"),
            ("TODAY", "2026-06-01"),
            ("LATER", "2027-01-01"),
        ] {
            v.set(n(k), Some("x".into()), None, Some(Expiry::On(d(date))))
                .unwrap();
        }
        v.set(n("NONE"), Some("x".into()), None, None).unwrap();
        let got = expired(&v, d("2026-06-01"));
        assert_eq!(got, vec![(&n("OLD"), d("2025-01-01"))]);
    }

    // ---- table
    #[test]
    fn table_header_only_when_empty() {
        assert_eq!(
            render_table(&Vars::default(), false, d("2026-01-01")),
            "NAME  VALUE\n"
        );
    }

    #[test]
    fn table_masks_and_aligns() {
        let v = vars(&[("A", "1"), ("LONGER", "2")]);
        assert_eq!(
            render_table(&v, false, d("2026-01-01")),
            "NAME    VALUE\nA       ********\nLONGER  ********\n"
        );
        assert_eq!(
            render_table(&v, true, d("2026-01-01")),
            "NAME    VALUE\nA       1\nLONGER  2\n"
        );
    }

    #[test]
    fn table_optional_columns_and_expired_marker() {
        let mut v = Vars::default();
        v.set(
            n("A"),
            Some("1".into()),
            Some("hello".into()),
            Some(Expiry::On(d("2025-01-01"))),
        )
        .unwrap();
        v.set(
            n("B"),
            Some("2".into()),
            None,
            Some(Expiry::On(d("2030-01-01"))),
        )
        .unwrap();
        v.set(n("C"), Some("3".into()), None, None).unwrap();
        assert_eq!(
            render_table(&v, true, d("2026-01-01")),
            "NAME  VALUE  EXPIRES               COMMENT\n\
             A     1      2025-01-01 (expired)  hello\n\
             B     2      2030-01-01\n\
             C     3\n"
        );
    }

    #[test]
    fn table_only_comment_column() {
        let mut v = Vars::default();
        v.set(n("A"), Some("1".into()), Some("hi".into()), None)
            .unwrap();
        assert_eq!(
            render_table(&v, false, d("2026-01-01")),
            "NAME  VALUE     COMMENT\nA     ********  hi\n"
        );
    }

    #[test]
    fn table_escapes_control_chars() {
        let mut v = Vars::default();
        v.set(
            n("A"),
            Some("x\ny\u{1b}[31m".into()),
            Some("c\rd\te".into()),
            None,
        )
        .unwrap();
        let out = render_table(&v, true, d("2026-01-01"));
        assert!(
            out.contains("x\\ny\\u{1b}[31m") && out.contains("c\\rd\\te"),
            "{out}"
        );
        assert_eq!(out.lines().count(), 2);
        assert!(!out.contains('\u{1b}'));
    }
}

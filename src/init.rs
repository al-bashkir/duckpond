//! `duckpond init SHELL`: shell code for `eval`. One raw string per shell, no templating.

use std::ffi::{OsStr, OsString};
use std::io::Write;

use clap::ValueEnum;
use clap_complete::env::{Bash, EnvCompleter, Fish, Shells, Zsh};

use crate::error::Result;

#[derive(Clone, Copy, ValueEnum)]
pub enum InitShell {
    Bash,
    Zsh,
    Fish,
}

/// `load`/`unload` output is evaluated; with -h/--help the usage text must reach the terminal instead.
const BASH_ZSH_WRAPPER: &str = r#"duckpond() {
  case "$1" in
    load|unload)
      local __a __dp
      for __a in "$@"; do
        case "$__a" in -h|--help) command duckpond "$@"; return ;; esac
      done
      __dp="$(command duckpond "$@")" || return
      eval "$__dp" ;;
    *) command duckpond "$@" ;;
  esac
}
"#;

/// Needs compinit to have run: without `compdef` the completion code is skipped.
const ZSH_COMPDEF_OPEN: &str = "if (( $+functions[compdef] )); then\n";
const ZSH_COMPDEF_CLOSE: &str = "fi\n";

/// clap_complete's zsh script lets zsh escape spaces with backslashes.
const ZSH_ADD_VALUES: &str = "        [[ -n $other ]] && _describe -V 'values' other\n";
/// A value with a space goes in double quotes instead, if the word has no quote or backslash
/// yet (zsh matches a `-Q` value against the word as typed) and all the value's characters
/// are literal in double quotes (a file name may hold `$` or a backtick). ASCII ranges, not
/// `[:alnum:]`: zsh reads the value in the user's locale, and a GBK or Big5 letter can end in
/// the byte of a backtick.
const ZSH_ADD_VALUES_QUOTED: &str = r#"        local -a quoted=() plain=()
        for completion in $other; do
            value="${completion%%:*}"
            if [[ -z $compstate[quote] && $PREFIX != *\\* && $value == *' '* &&
                $value != *[^A-Za-z0-9\ ._@+/-]* ]]; then
                quoted+=("$completion")
            else
                plain+=("$completion")
            fi
        done
        [[ -n $plain ]] && _describe -V 'values' plain
        [[ -n $quoted ]] && _describe -V 'values' quoted -Q -P '"' -S '" '
"#;

const FISH: &str = r#"function duckpond
    switch "$argv[1]"
        case load unload
            if contains -- -h $argv; or contains -- --help $argv
                command duckpond $argv
            else
                command duckpond $argv --shell fish | source
            end
        case '*'
            command duckpond $argv
    end
end
"#;

/// The command name, also the program the completion scripts call. Not `argv[0]`: bash puts the
/// completer inside double quotes, so a path from `argv[0]` would be expanded at every TAB.
pub const NAME: &str = "duckpond";

/// The variable that asks the binary for completions.
pub const VAR: &str = "COMPLETE";

/// clap_complete also has PowerShell and Elvish adapters; `script` patches none of them.
pub const SHELLS: Shells<'static> = Shells(&[&Fresh(&Bash), &Fresh(&Fish), &Fresh(&Zsh)]);

/// A shell adapter whose menu leaves out the flags already on the line. Hiding them in the
/// command is not enough: the engine shows hidden candidates again when no other is left
/// (`create --gpg --help`), so they are taken out of the adapter's output.
struct Fresh(&'static dyn EnvCompleter);

impl EnvCompleter for Fresh {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn is(&self, name: &str) -> bool {
        self.0.is(name)
    }

    fn write_registration(
        &self,
        var: &str,
        name: &str,
        bin: &str,
        completer: &str,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        self.0.write_registration(var, name, bin, completer, buf)
    }

    fn write_complete(
        &self,
        cmd: &mut clap::Command,
        args: Vec<OsString>,
        current_dir: Option<&std::path::Path>,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        let given = given_flags(cmd, &args);
        let mut out = Vec::new();
        self.0.write_complete(cmd, args, current_dir, &mut out)?;
        // Items: bash and zsh split on _CLAP_IFS, fish on lines. After the value comes
        // ":help" (zsh) or "\thelp" (fish); a flag has no ':' of its own.
        let sep = match self.0.name() {
            "fish" => "\n".to_string(),
            _ => std::env::var("_CLAP_IFS").unwrap_or_else(|_| "\n".into()),
        };
        let out = String::from_utf8_lossy(&out);
        let value = |item: &str| item.split([':', '\t']).next().unwrap_or(item).to_string();
        let kept: Vec<_> = out
            .split(sep.as_str())
            .filter(|item| !given.contains(&value(item)))
            .collect();
        buf.write_all(kept.join(&sep).as_bytes())
    }
}

/// clap answers `COMPLETE=SHELL duckpond` with its own registration when no word follows the
/// first `--`. That script lacks the quoting that `script` adds (bash `-o filenames`, zsh
/// double quotes), so only `init` registers.
pub fn registration_request(complete: Option<&OsStr>, args: &[OsString]) -> bool {
    let asked = complete.is_some_and(|v| !v.is_empty() && v != "0");
    asked
        && args
            .iter()
            .skip(1)
            .skip_while(|a| *a != "--")
            .nth(1)
            .is_none()
}

/// The flags on the line, as the menu writes them (`--long`, `-s`). `args` starts with the
/// program name. Only the words are read: a line in completion is often not a valid command
/// yet (`--help`, an unknown flag, a bad value), and clap's parser stops at the first of them.
/// The word under the cursor does not count, and while it is typed a flag that takes more
/// values stays, so `--g` still completes a second `--gpg KEY`.
fn given_flags(cmd: &clap::Command, args: &[OsString]) -> Vec<String> {
    // bash and zsh pass the cursor's index; fish completes the last word
    let cursor = std::env::var("_CLAP_COMPLETE_INDEX")
        .ok()
        .and_then(|i| i.parse().ok())
        .unwrap_or(args.len().saturating_sub(1));
    let typing = args.get(cursor).is_some_and(|w| !w.is_empty());
    let mut words = (1..args.len())
        .filter(|&i| i != cursor)
        .filter_map(|i| args[i].to_str());
    let Some(sub) = words.find_map(|w| cmd.find_subcommand(w)) else {
        return Vec::new();
    };
    let words: Vec<_> = words.take_while(|w| *w != "--").collect();
    let repeats = |a: &clap::Arg| matches!(a.get_action(), clap::ArgAction::Append);
    sub.get_arguments()
        .filter(|a| named(a, &words) && !(typing && repeats(a)))
        .flat_map(|a| {
            let longs = a.get_long_and_visible_aliases().unwrap_or_default();
            let shorts = a.get_short_and_visible_aliases().unwrap_or_default();
            let longs = longs.into_iter().map(|l| format!("--{l}"));
            longs.chain(shorts.into_iter().map(|s| format!("-{s}")))
        })
        .collect()
}

/// Whether a word names flag `a`: `--long`, `--long=VALUE`, `-s` or `-sVALUE`.
// shortcut: in a cluster such as `-hx` only the first flag counts; read each letter if duckpond
// gets short flags that take no value besides -h.
fn named(a: &clap::Arg, words: &[&str]) -> bool {
    let long = |w: &str| {
        let name = w.split('=').next().unwrap_or(w);
        a.get_long_and_visible_aliases()
            .is_some_and(|l| l.contains(&name))
    };
    let short = |c: char| {
        a.get_short_and_visible_aliases()
            .is_some_and(|s| s.contains(&c))
    };
    words.iter().any(|w| match w.strip_prefix("--") {
        Some(w) => long(w),
        None => w
            .strip_prefix('-')
            .and_then(|w| w.chars().next())
            .is_some_and(short),
    })
}

fn registration(shell: &dyn EnvCompleter) -> Result<String> {
    let mut buf = Vec::new();
    shell.write_registration(VAR, NAME, NAME, NAME, &mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub fn script(shell: InitShell) -> Result<String> {
    Ok(match shell {
        // clap_complete's bash registration inserts candidates as is; -o filenames makes bash quote them.
        InitShell::Bash => format!(
            "{BASH_ZSH_WRAPPER}{}",
            registration(&Fresh(&Bash))?.replace("complete -o ", "complete -o filenames -o ")
        ),
        InitShell::Zsh => format!(
            "{BASH_ZSH_WRAPPER}{ZSH_COMPDEF_OPEN}{}{ZSH_COMPDEF_CLOSE}",
            registration(&Fresh(&Zsh))?.replace(ZSH_ADD_VALUES, ZSH_ADD_VALUES_QUOTED)
        ),
        InitShell::Fish => format!("{FISH}{}", registration(&Fresh(&Fish))?),
    })
}

pub fn run(shell: InitShell) -> Result<()> {
    Ok(std::io::stdout()
        .lock()
        .write_all(script(shell)?.as_bytes())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn registration_request_matches_clap() {
        let bash = Some(OsStr::new("bash"));
        for line in [
            "duckpond",
            "duckpond --",
            "duckpond load x",
            "duckpond load -- ",
        ] {
            assert!(registration_request(bash, &args(line)), "{line}");
        }
        // A completion call from an `init` script: words after `--`.
        assert!(!registration_request(
            bash,
            &args("duckpond -- duckpond lis")
        ));
        // clap ignores an unset, empty or "0" variable: a normal run.
        for off in [None, Some(OsStr::new("")), Some(OsStr::new("0"))] {
            assert!(
                !registration_request(off, &args("duckpond list")),
                "{off:?}"
            );
        }
    }
}

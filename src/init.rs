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
pub const SHELLS: Shells<'static> = Shells(&[&Bash, &Fish, &Zsh]);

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

/// The completion command for `args`: a flag already on the line is hidden, so the menu leaves
/// it out, but a typed prefix still completes it (a second `--gpg KEY`). clap's own parser
/// decides what is on the line; a line it cannot read hides nothing.
pub fn hide_given(cmd: clap::Command, args: &[OsString]) -> clap::Command {
    use clap::parser::ValueSource;
    let words = args.iter().skip_while(|a| *a != "--").skip(1);
    let Ok(matches) = cmd.clone().ignore_errors(true).try_get_matches_from(words) else {
        return cmd;
    };
    let Some((name, m)) = matches.subcommand() else {
        return cmd;
    };
    let given = |a: &clap::Arg| {
        !a.is_positional() && m.value_source(a.get_id().as_str()) == Some(ValueSource::CommandLine)
    };
    cmd.mut_subcommand(name, |sub| {
        sub.mut_args(|a| if given(&a) { a.hide(true) } else { a })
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
            registration(&Bash)?.replace("complete -o ", "complete -o filenames -o ")
        ),
        InitShell::Zsh => format!(
            "{BASH_ZSH_WRAPPER}{ZSH_COMPDEF_OPEN}{}{ZSH_COMPDEF_CLOSE}",
            registration(&Zsh)?.replace(ZSH_ADD_VALUES, ZSH_ADD_VALUES_QUOTED)
        ),
        InitShell::Fish => format!("{FISH}{}", registration(&Fish)?),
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

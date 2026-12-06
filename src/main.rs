mod cli;
mod commands;
mod crypto;
mod error;
mod init;
mod input;
mod name;
mod pick;
mod profile;
mod store;
mod vars;

use clap::FromArgMatches;
use clap_complete::CompleteEnv;

use cli::{Cli, Command};
use error::Result;
use store::Store;

fn run(command: Command) -> Result<()> {
    let store = Store::from_env; // opened per arm: `init` must work without a store
    match command {
        Command::List { profile, reveal } => commands::list(&store()?, profile, reveal),
        Command::Create { profile, gpg } => commands::create(&store()?, profile, gpg),
        Command::Set {
            profile,
            names,
            comment,
            expires,
            keep_value,
        } => commands::set(&store()?, profile, names, comment, expires, keep_value),
        Command::Unset { profile, names } => commands::unset(&store()?, profile, names),
        Command::Get { profile, name } => commands::get(&store()?, profile, name),
        Command::Delete { profile, yes } => commands::delete(&store()?, profile, yes),
        Command::Import { profile, file } => commands::import(&store()?, profile, &file),
        Command::Export {
            profile,
            names,
            output,
            force,
        } => commands::export(&store()?, profile, names, output, force),
        Command::Load { profile, shell } => commands::load(&store()?, profile, shell.into()),
        Command::Unload { profile, shell } => commands::unload(&store()?, profile, shell.into()),
        Command::Launch { profile, command } => commands::launch(&store()?, profile, command),
        Command::Init { shell } => init::run(shell),
    }
}

/// clap quotes command-line words in its errors as they are, and a glob can pass a crafted
/// file name: escape them like the errors of `run`. The usage text is our own and keeps its style.
fn escaped(mut e: clap::Error) -> clap::Error {
    use clap::error::ContextValue as V;
    let words: Vec<_> = e.context().map(|(k, v)| (k, v.clone())).collect();
    for (kind, value) in words {
        let value = match value {
            V::String(s) => V::String(vars::escape(&s)),
            V::Strings(l) => V::Strings(l.iter().map(|s| vars::escape(s)).collect()),
            // tips such as "to pass 'WORD' as a value" quote the word
            V::StyledStrs(l) => V::StyledStrs(
                l.iter()
                    .map(|s| vars::escape(&s.to_string()).into())
                    .collect(),
            ),
            v => v,
        };
        e.insert(kind, value);
    }
    e
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    if init::registration_request(std::env::var_os(init::VAR).as_deref(), &args) {
        eprintln!("duckpond: error: set up completion with `duckpond init SHELL`");
        std::process::exit(2);
    }
    CompleteEnv::with_factory(|| init::hide_given(cli::command(), &args))
        .var(init::VAR)
        .shells(init::SHELLS)
        .completer(init::NAME)
        .complete();
    let matches = cli::command()
        .try_get_matches()
        .unwrap_or_else(|e| escaped(e).exit());
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| escaped(e).exit());
    if let Err(e) = run(cli.command) {
        // Errors quote file names, program names and gpg or age text: one line, escaped, here.
        let line = e.to_string().replace('\n', "; ");
        eprintln!("duckpond: error: {}", vars::escape(&line));
        std::process::exit(1);
    }
}

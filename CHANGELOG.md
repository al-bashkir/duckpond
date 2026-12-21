# Changelog

All notable changes to duckpond are in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.3] - 2026-12-21

### Security

- macOS: `export -o` and the store also refuse a directory inside another user's directory.
  Your own directory there takes the inheritable ACL entries of the outer one, so that user
  could read the exported secrets. On all systems a symlink in the path is now resolved once,
  so it cannot change between the owner check and the write.
- `serde_json` 1.0.157 (RUSTSEC-2026-0649, -0650, -0659) and `p521` 0.14.1
  (RUSTSEC-2026-0662). duckpond was not affected: it does not use the faulty functions.

### Fixed

- `load` refuses a leading zero or a fraction in a variable that bash or zsh reads as a
  number (`OPTIND=0.5`, `MAILCHECK=08`). bash stopped there and set only a part of the
  profile. `REPORTTIME`, which only zsh reads, still takes a fraction.

## [0.2.2] - 2026-12-06

### Fixed

- Tab completion leaves out a flag that is already on the line in all cases. In 0.2.1,
  flags came back after `--help`, an unknown flag or a bad value, and when every flag of
  the command was given (`create --gpg --help` offered `--gpg` and `--help` again).
  `--help` itself is now left out once given.

## [0.2.1] - 2026-12-06

### Security

- `load` also refuses a non-number in zsh settings that zsh reads as numbers later:
  `PERIOD`, `TMOUT`, `BAUD`, `REPORTTIME`, `REPORTMEMORY`, `DIRSTACKSIZE`, `LOGCHECK`
  and `ZFTP_TMOUT`. zsh evaluated such an imported value as arithmetic before the next
  prompt, and that could run commands. A plain decimal such as `REPORTTIME=0.5` still loads.
- `load --shell fish` quotes values the same way as the default output. Before, a value
  with `\'` ran as code when bash or zsh evaluated the fish output, for example
  `duckpond load P --shell fish` typed in bash with the `init` wrapper.
- Only `duckpond init SHELL` sets up completion. `COMPLETE=bash duckpond` (the generic
  clap way) printed a script without the quoting that `init` adds, so TAB inserted a file
  name such as `out.env;cmd` as code. It now fails with a hint. Completion for PowerShell
  and Elvish, which `init` never supported, is off.
- zsh: TAB puts a name in double quotes only if it is plain ASCII. In a GBK or Big5
  locale, a CJK letter can end in the byte of a backtick, so a crafted file name went into
  double quotes with a live command substitution.
- Usage errors (an unknown argument, an invalid name) show control characters escaped,
  like the other error messages. Before, `duckpond import P *.env` with a crafted second
  file name sent its escape sequences to the terminal.
- The GPG key menu of `create --gpg` shows control characters in key user IDs escaped.
  gpg quotes only ASCII controls, so a C1 control (such as U+009B) in an imported key's
  user ID reached the terminal.
- `export -o` and the store refuse to write in a directory that belongs to another user
  (root is fine). On macOS a new file takes the inheritable ACL entries of its directory,
  and mode 0600 does not limit them, so that user could read the exported secrets.
- age 0.13, with `curve25519-dalek` 5.1 (RUSTSEC-2026-0620) and `crypto-bigint` 0.7
  (RUSTSEC-2026-0387). duckpond was not affected: the faulty code is built only on nightly
  Rust or serves age key types that duckpond does not use. Profiles written before still
  open, and older versions open new profiles.

### Fixed

- Tab completion no longer offers a flag that is already on the line, such as a second
  `--reveal` or `--force`. For one more `--gpg KEY`, type `--g` and press Tab.

## [0.2.0] - 2026-11-28

### Added

- `get [PROFILE] [NAME]` prints the value of one variable as it is: no quotes and no
  newline, so a pipe (a clipboard, `tmux load-buffer`) gets the exact bytes. Without
  PROFILE or NAME it opens the picker, and a passphrase profile asks once.

### Changed

- When `export` refuses to print control characters to a terminal, the hint now says
  "send the output to a pipe or a file". It no longer names only `-o`.

## [0.1.3] - 2026-11-23

### Changed

- Dates use `jiff` in place of `chrono`, which is unmaintained (RUSTSEC-2026-0543).
  `--expires` accepts the same dates as before, and stored expiry dates do not change.

## [0.1.2] - 2026-11-23

### Added

- Release binary for Linux arm64 (static, musl).

### Changed

- zsh: TAB completes a profile name with spaces in double quotes, `"Addons Mozilla"`,
  not `Addons\ Mozilla`. A word you began with a backslash keeps backslashes, and so
  does a file name with characters that are not literal in double quotes.

### Fixed

- Tab completion of a profile name with spaces now works in a quoted or escaped word, in
  bash, zsh and fish: `duckpond load "Fresh D` or `duckpond load Fresh\ D`. Before, TAB
  found nothing after it had written the common part of two names.

## [0.1.1] - 2026-11-23

### Changed

- The pickers (profile and GPG key) filter like fzf: the letters you type must come in
  that order, with any text between them, and the best match is at the top. `vadc1`
  finds `Vault DC1`.

## [0.1.0] - 2026-11-22

First release.

### Added

- Encrypted profiles of environment variables, one file per profile. A profile is locked
  with GPG (to one or more keys) or with an age passphrase.
- Commands: `list`, `create`, `set`, `unset`, `delete`, `import`, `export`, `load`,
  `unload`, `launch` and `init`.
- `create --gpg` without a key opens a menu of your GPG secret keys that can encrypt.
- A comment and an expiry date for each variable.
- `load` and `unload` for bash, zsh and fish. `launch` runs a command with a profile.
- `init` for bash, zsh and fish: `load` and `unload` that change the current shell,
  a profile picker, and Tab completion of commands, flags and profile names.
- Dotenv import and export (Docker `--env-file` rules).
- Release binaries for Linux x86_64 (static, musl) and macOS arm64, with `SHA256SUMS`.

### Security

- Values never come from command-line arguments. Prompts use `/dev/tty`, and stdout
  carries only data.
- `list` masks values unless you give `--reveal`. `list` and error messages show control
  characters escaped. `export` refuses to print a value with control characters to a
  terminal.
- `load` refuses a non-number in a variable that bash or zsh keeps as an integer.
- `launch` removes `DUCKPOND_PASSPHRASE` from the child's environment.
- Store directory mode 0700, profile files mode 0600, atomic writes.

[Unreleased]: https://github.com/al-bashkir/duckpond/compare/v0.2.3...HEAD
[0.2.3]: https://github.com/al-bashkir/duckpond/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/al-bashkir/duckpond/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/al-bashkir/duckpond/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/al-bashkir/duckpond/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/al-bashkir/duckpond/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/al-bashkir/duckpond/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/al-bashkir/duckpond/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/al-bashkir/duckpond/releases/tag/v0.1.0

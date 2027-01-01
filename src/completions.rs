//! Shell completion.
//!
//! `iroh-toolbox setup completion SHELL` prints a script that the shell's profile
//! loads. On each Tab the script runs this executable again with [`VAR`] set,
//! and [`answer`] prints the candidates: they follow the installed version and
//! include the paired machines, which a generated script could not know.
//!
//! Completion only reads local files. It opens no socket, creates nothing and
//! reports no error over the line being typed.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::Path,
};

use anyhow::{Context, Result};
use clap::{Command, CommandFactory, ValueEnum};
use clap_complete::{
    CompleteEnv,
    engine::{ArgValueCompleter, CompletionCandidate},
    env::{Bash, EnvCompleter, Fish, Powershell, Shells, Zsh},
};

use crate::{cli::Cli, peers::PeerBook};

/// Set to the shell's name by the scripts when they ask for candidates.
const VAR: &str = "IROH_TOOLBOX_COMPLETE";
const BIN: &str = "iroh-toolbox";

/// A shell with a completion script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

impl Shell {
    fn clap(self) -> &'static dyn EnvCompleter {
        match self {
            Self::Bash => &Bash,
            Self::Zsh => &Zsh,
            Self::Fish => &Fish,
            Self::Powershell => &Powershell,
        }
    }
}

/// Answers a script asking for candidates, then exits; returns at once
/// otherwise. Call it before starting any thread: it clears [`VAR`].
pub fn answer() {
    CompleteEnv::with_factory(Cli::command)
        .var(VAR)
        .shells(Shells(&[
            &Shell::Bash,
            &Shell::Zsh,
            &Shell::Fish,
            &Shell::Powershell,
        ]))
        .complete();
}

/// Prints the completion script of `shell` on stdout.
pub fn print(shell: Shell) -> Result<()> {
    let program = std::env::args_os().next().unwrap_or_else(|| BIN.into());
    let current_dir = std::env::current_dir().ok();
    let script = script(shell, &program, current_dir.as_deref())?;
    io::stdout()
        .write_all(&script)
        .context("cannot write the completion script")
}

/// The script runs `program` the way it was run to print it: through PATH when
/// it was found there, or by its path, made absolute.
fn script(shell: Shell, program: &OsStr, current_dir: Option<&Path>) -> io::Result<Vec<u8>> {
    let mut program = Path::new(program).to_path_buf();
    if program.components().count() > 1
        && let Some(dir) = current_dir
    {
        program = dir.join(program);
    }
    let mut script = Vec::new();
    shell.write_registration(VAR, BIN, BIN, &program.to_string_lossy(), &mut script)?;
    Ok(script)
}

/// Completes `peer:NAME` with the paired machines. Slots are known to the
/// other machine only, and the words of a code are secret: neither is offered.
pub fn peer_targets() -> ArgValueCompleter {
    ArgValueCompleter::new(|typed: &OsStr| {
        let targets = PeerBook::names().into_iter().map(|n| format!("peer:{n}"));
        starting_with(typed, targets)
    })
}

/// Completes the local name of a paired machine.
pub fn peer_names() -> ArgValueCompleter {
    ArgValueCompleter::new(|typed: &OsStr| starting_with(typed, PeerBook::names()))
}

/// Completes `--allow`: `all`, or the local name of a paired machine.
pub fn allowed_peers() -> ArgValueCompleter {
    ArgValueCompleter::new(|typed: &OsStr| {
        let names = std::iter::once("all".to_owned()).chain(PeerBook::names());
        starting_with(typed, names)
    })
}

fn starting_with(
    typed: &OsStr,
    values: impl IntoIterator<Item = String>,
) -> Vec<CompletionCandidate> {
    let Some(typed) = typed.to_str() else {
        return Vec::new();
    };
    values
        .into_iter()
        .filter(|value| value.starts_with(typed))
        .map(CompletionCandidate::new)
        .collect()
}

/// clap's adapters, with its own scripts replaced where they fall short:
///
/// - Bash (from the 3.2 of macOS on) splits `peer:NAME` at the colon, so that no
///   machine would be offered once it is typed;
/// - Zsh would escape the `~` of a completed `~/`;
/// - PowerShell would evaluate the line being typed: Tab would run a
///   `$(command)` in it. Paths with spaces would also be inserted unquoted.
impl EnvCompleter for Shell {
    fn name(&self) -> &'static str {
        self.clap().name()
    }

    fn is(&self, name: &str) -> bool {
        self.clap().is(name)
    }

    fn write_registration(
        &self,
        var: &str,
        name: &str,
        bin: &str,
        completer: &str,
        buf: &mut dyn Write,
    ) -> io::Result<()> {
        let posix = || format!("'{}'", completer.replace('\'', r"'\''"));
        let (script, completer) = match self {
            Self::Bash => (include_str!("completions/bash.sh"), posix()),
            Self::Zsh => (include_str!("completions/zsh.zsh"), posix()),
            Self::Powershell => (
                include_str!("completions/powershell.ps1"),
                format!("'{}'", completer.replace('\'', "''")),
            ),
            Self::Fish => return Fish.write_registration(var, name, bin, completer, buf),
        };
        let script = script
            .replace("@VAR@", var)
            .replace("@BIN@", bin)
            .replace("@COMPLETER@", &completer);
        buf.write_all(script.as_bytes())
    }

    fn write_complete(
        &self,
        cmd: &mut Command,
        mut args: Vec<OsString>,
        current_dir: Option<&Path>,
        buf: &mut dyn Write,
    ) -> io::Result<()> {
        // The last word is the one being completed.
        if let Some(last) = args.last_mut()
            && let Some(word) = last.to_str()
        {
            *last = match self {
                // Already unquoted by the script, which adds a dot: Windows
                // PowerShell drops empty arguments.
                Self::Powershell => word.strip_prefix('.').unwrap_or(word).into(),
                _ => unquoted(word).into(),
            };
        }
        self.clap().write_complete(cmd, args, current_dir, buf)
    }
}

/// The text of a word being typed in a POSIX shell or fish, without its quotes
/// and backslashes; the last quote may still be open.
fn unquoted(word: &str) -> String {
    let mut text = String::with_capacity(word.len());
    let mut quote = None;
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '\\') => text.extend(chars.next()),
            (Some('"'), '\\') if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => {
                text.extend(chars.next());
            }
            _ => text.push(c),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_lose_their_quotes() {
        for (typed, text) in [
            ("", ""),
            ("peer:nas", "peer:nas"),
            (r"my\ file", "my file"),
            (r#""my fi"#, "my fi"),
            (r#""my \"fi"#, r#"my "fi"#),
            (r#""a\b"#, r"a\b"),
            ("'it", "it"),
            (r"'a\b' c", r"a\b c"),
            (r"it\'s", "it's"),
            (r"end\", "end"),
            ("--output=\"my fi", "--output=my fi"),
        ] {
            assert_eq!(unquoted(typed), text, "{typed}");
        }
    }

    #[test]
    fn scripts_run_the_program_that_printed_them() {
        let dir = Path::new(if cfg!(windows) { r"C:\it's" } else { "/it's" });
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish, Shell::Powershell] {
            let script = |program: &str| {
                String::from_utf8(script(shell, program.as_ref(), Some(dir)).unwrap()).unwrap()
            };
            let found_in_path = script(BIN);
            assert!(found_in_path.contains(VAR), "{shell:?}");
            assert!(!found_in_path.contains("it's"), "{shell:?}");
            // No placeholder is left.
            assert!(!found_in_path.contains("@BIN@"), "{shell:?}");
            assert!(!found_in_path.contains("@VAR@"), "{shell:?}");
            assert!(!found_in_path.contains("@COMPLETER@"), "{shell:?}");
            // A relative path is made absolute, and its quote is escaped.
            let by_path = script("bin/iroh-toolbox");
            assert_ne!(by_path, found_in_path, "{shell:?}");
            assert!(!by_path.contains("it's"), "{shell:?}: {by_path}");
        }
    }
}

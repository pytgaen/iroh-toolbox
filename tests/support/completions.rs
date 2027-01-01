//! Shell completion: the candidates printed for the scripts, and (ignored) the
//! Tab key in Bash on a real terminal.
use super::{slots::Machine, *};

/// A machine paired with `laptop` and `nas`.
fn paired() -> Machine {
    let machine = Machine::new("here");
    for name in ["laptop", "nas"] {
        machine.pair_with(name, &Machine::new(name));
    }
    machine
}

/// What the script of `shell` gets for `words`, the last one being typed.
fn complete(home: &Path, shell: &str, words: &[&str]) -> Vec<String> {
    let (last, before) = words.split_last().unwrap();
    let last = match shell {
        "powershell" => format!(".{last}"),
        _ => (*last).to_owned(),
    };
    let mut command = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"));
    command
        .args(["--", "iroh-toolbox"])
        .args(before)
        .arg(last)
        .env("IROH_TOOLBOX_HOME", home)
        .env("IROH_TOOLBOX_COMPLETE", shell)
        .env("_CLAP_COMPLETE_INDEX", words.len().to_string())
        .env("_CLAP_IFS", "\n");
    let output = command.output().unwrap();
    assert!(output.status.success(), "{words:?}");
    // Anything on stderr would garble the line being typed.
    assert!(output.stderr.is_empty(), "{words:?}");
    let output = String::from_utf8(output.stdout).unwrap();
    output.lines().map(str::to_owned).collect()
}

#[test]
fn paired_machines_are_offered_where_a_command_takes_one() {
    let machine = paired();
    let offered = |words: &[&str]| complete(machine.home(), "bash", words);
    for command in [
        &["send", "file"][..],
        &["receive"],
        &["chat", "connect"],
        &["pipe", "connect"],
        &["tunnel", "tcp", "connect"],
        &["tunnel", "http", "connect"],
        &["ping", "connect"],
        &["bench", "connect"],
    ] {
        let typed = |word| offered(&[command, &[word]].concat());
        assert_eq!(typed("peer:"), ["peer:laptop", "peer:nas"], "{command:?}");
        assert_eq!(typed("peer:n"), ["peer:nas"], "{command:?}");
        // Neither remote slots nor the words of a code are known or shown.
        for word in ["peer:nas/", "peer:x", "code:", "code:a"] {
            assert!(typed(word).is_empty(), "{command:?} {word}");
        }
    }
    for command in [
        &["send", "file"][..],
        &["receive", "--inbox"],
        &["chat", "serve"],
        &["pipe", "serve"],
        &["tunnel", "tcp", "serve"],
        &["tunnel", "http", "serve", "."],
        &["ping", "serve"],
        &["bench", "serve"],
    ] {
        let typed = |words: &[&str]| offered(&[command, words].concat());
        assert_eq!(typed(&["--allow", ""]), ["all", "laptop", "nas"]);
        assert_eq!(typed(&["--allow", "laptop,n"]), ["laptop,nas"]);
        assert_eq!(typed(&["--allow=n"]), ["--allow=nas"]);
    }
    assert_eq!(offered(&["peers", "rm", "n"]), ["nas"]);
    assert_eq!(offered(&["peers", "rename", "l"]), ["laptop"]);
    // A new name and a code are the user's to choose.
    assert!(offered(&["peers", "rename", "laptop", "n"]).is_empty());
    assert!(offered(&["pair", "p"]).is_empty());
}

#[test]
fn commands_options_values_and_paths_are_offered() {
    let home = tempfile::tempdir().unwrap();
    let offered = |words: &[&str]| complete(home.path(), "powershell", words);
    let values = |words: &[&str]| -> Vec<String> {
        let first = |line: String| line.split('\t').next().unwrap().to_owned();
        offered(words).into_iter().map(first).collect()
    };
    assert_eq!(values(&["tun"]), ["tunnel"]);
    assert_eq!(values(&["tunnel", "h"]), ["http", "help"]);
    // The arguments kept only to explain the former syntax stay hidden.
    assert!(!values(&["chat", "--"]).contains(&"--peers-only".to_owned()));
    assert_eq!(values(&["send", "file", "--sh"]), ["--share"]);
    assert_eq!(
        values(&["bench", "connect", "peer:nas", "--direction", ""]),
        ["upload", "download", "both"]
    );
    assert_eq!(values(&["set"]), ["setup"]);
    assert_eq!(values(&["setup", "c"]), ["completion"]);
    assert_eq!(
        values(&["setup", "completion", ""])[..4],
        ["bash", "zsh", "fish", "powershell"]
    );

    let files = tempfile::tempdir().unwrap();
    std::fs::create_dir(files.path().join("a folder")).unwrap();
    std::fs::write(files.path().join("a file"), "").unwrap();
    let typed = files.path().join("a");
    let typed = typed.to_str().unwrap();
    let names = |words: &[&str]| -> Vec<String> {
        let name = |path: String| Path::new(&path).file_name().unwrap().to_owned();
        let names = values(&[words, &[typed]].concat()).into_iter().map(name);
        names.map(|name| name.into_string().unwrap()).collect()
    };
    let mut any = names(&["send"]);
    any.sort();
    assert_eq!(any, ["a file", "a folder"]);
    assert_eq!(names(&["tunnel", "http", "serve"]), ["a folder"]);
    assert_eq!(names(&["receive", "--output"]), ["a folder"]);
}

#[test]
fn each_shell_gets_its_own_format_from_quoted_words() {
    let machine = paired();
    for (shell, typed, expected) in [
        ("bash", "peer:n", "peer:nas"),
        ("bash", "\"peer:n", "peer:nas"),
        ("bash", r"peer\:n", "peer:nas"),
        // Zsh separates a value from its description with a colon.
        ("zsh", "peer:n", r"peer\:nas"),
        ("zsh", "'peer:n", r"peer\:nas"),
        ("fish", "peer:n", "peer:nas"),
        ("fish", "'peer:n", "peer:nas"),
        ("powershell", "peer:n", "peer:nas"),
    ] {
        let offered = complete(machine.home(), shell, &["ping", "connect", typed]);
        assert_eq!(offered, [expected], "{shell} {typed}");
    }
}

#[test]
fn completion_survives_a_missing_or_invalid_peer_book_and_creates_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing");
    let invalid = directory.path().join("invalid");
    std::fs::create_dir(&invalid).unwrap();
    std::fs::write(invalid.join("peers.toml"), "not toml [").unwrap();
    for home in [&missing, &invalid] {
        assert!(complete(home, "bash", &["ping", "connect", "peer:"]).is_empty());
        assert_eq!(complete(home, "bash", &["ping", "con"]), ["connect"]);
    }
    assert!(!missing.exists());
    assert_eq!(std::fs::read_dir(&invalid).unwrap().count(), 1);
    // Printing a script needs neither an identity nor a valid configuration.
    let output = Command::new(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .args(["--config", "missing.toml", "setup", "completion", "bash"])
        .env("IROH_TOOLBOX_HOME", &missing)
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("COMPREPLY")
    );
    assert!(!missing.exists());
}

#[cfg(unix)]
#[test]
#[ignore = "requires Bash, Python and Unix PTYs; run mise run test:pty"]
fn native_bash_completion_on_real_terminals() {
    let result = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/completions.py"
        ))
        .arg(env!("CARGO_BIN_EXE_iroh-toolbox"))
        .arg(paired().home())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

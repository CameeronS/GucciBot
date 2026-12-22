//! Whether a command publishes something, read the way a shell reads it. Only what would run counts, and not text a
//! command prints, searches for, commits or passes on.
//!
//! A tool that publishes, such as `gh release create`, is known by its words, and a script, such as `release.sh`, only by
//! its name. Code for another interpreter counts when a string in it is a tool's command.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use regex::Regex;

const DEEPEST: usize = 16;

const SHELLS: &[&str] = &["bash", "sh", "zsh", "fish", "dash", "ksh", "su", "cmd", "pwsh", "powershell"];
const PREFIXES: &[&str] = &[
    "sudo",
    "doas",
    "env",
    "nohup",
    "exec",
    "command",
    "nice",
    "timeout",
    "time",
    "watch",
    "xargs",
    "caffeinate",
    "setsid",
    "stdbuf",
    "cross-env",
    "start-process",
];
const PACKAGE_PREFIXES: &[&str] = &["npx", "bunx", "pnpx", "uvx"];
const KEYWORDS: &[&str] = &["if", "then", "do", "else", "elif", "while", "until", "!", "{", "}"];
/// These don't run what their arguments say.
const READERS: &[&str] = &[
    "echo", "printf", "cat", "tee", "grep", "egrep", "rg", "sed", "awk", "jq", "head", "tail", "less", "ls", "cp", "mv", "rm",
    "chmod", "touch", "mkdir", "diff", "wc", "man", "which", "type", "whatis", "apropos", "git", "gh", "brew", "apt", "apt-get",
];
/// These run a command that comes as one quoted argument.
const RUNS_TEXT: &[&str] = &["tmux", "screen", "trap", "nix-shell", "nix", "parallel", "concurrently", "flock", "script", "entr"];
const PACKAGE_MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun", "uv", "poetry", "pipenv", "mise", "bundle"];
const PACKAGE_VALUES: &[&str] = &[
    "--filter",
    "-F",
    "--dir",
    "-C",
    "--prefix",
    "-w",
    "--workspace",
    "--cwd",
    "--project",
    "--registry",
    "--loglevel",
    "--userconfig",
    "--with",
    "--python",
    "--package",
];
const GIT_VALUES: &[&str] = &["-C", "-c", "--git-dir", "--work-tree", "--namespace"];
const COMPOSE_VALUES: &[&str] =
    &["-f", "--file", "-p", "--project-name", "--profile", "--env-file", "--project-directory", "--parallel", "--ansi"];

pub(super) fn publishes(command: &str) -> bool {
    let left = Cell::new(work_for(command.len()));
    script_publishes(command, Scope { names: Names::All, depth: 0, left: &left })
}

pub(super) fn words_publish(words: Vec<String>) -> bool {
    let left = Cell::new(work_for(words.iter().map(String::len).sum()));
    words_run_publish(&words, Scope { names: Names::All, depth: 0, left: &left })
}

fn work_for(length: usize) -> usize {
    1_000_000 + 64 * length
}

/// Which names alone may say that something publishes.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    All,
    /// Only a file such as `./release.sh`, since a string in some code may also be plain text.
    Files,
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    names: Names,
    depth: usize,
    left: &'a Cell<usize>,
}

impl Scope<'_> {
    fn deeper(self) -> Self {
        Self { depth: self.depth + 1, ..self }
    }

    /// Whether this takes more work than any real command needs. Such a command asks.
    fn is_over(self, work: usize) -> bool {
        let left = self.left.get().saturating_sub(work + 1);
        self.left.set(left);
        left == 0 || self.depth > DEEPEST
    }

    fn is_script(self, path: &str) -> bool {
        !path.starts_with('-') && is_named_for_publishing(path)
    }

    fn is_program(self, path: &str) -> bool {
        (self.names == Names::All || is_script_file(path)) && self.is_script(path)
    }
}

#[derive(Default)]
struct Simple {
    words: Vec<String>,
    /// What its input holds: heredocs, what the commands before it in a pipe print, and the name of a file.
    fed: Vec<String>,
    file: Option<String>,
    is_piped_on: bool,
}

#[derive(Default)]
struct Script {
    commands: Vec<Simple>,
    inner: Vec<String>,
    functions: Vec<String>,
}

fn script_publishes(text: &str, scope: Scope) -> bool {
    if scope.is_over(text.len()) {
        return true;
    }
    let mut script = Reader::read(text);
    fill_in_variables(&mut script.commands);
    feed_pipes(&mut script.commands);
    let is_own = |command: &Simple| {
        after_prefixes(&command.words).first().is_some_and(|first| script.functions.iter().any(|name| name == first))
    };
    script.commands.iter().any(|command| !is_own(command) && command_publishes(command, scope))
        || runs_what_it_wrote(&script.commands, scope)
        || script.inner.iter().any(|it| script_publishes(it, scope.deeper()))
}

fn words_run_publish(words: &[String], scope: Scope) -> bool {
    command_publishes(&Simple { words: words.to_vec(), ..Simple::default() }, scope)
}

/// Puts what the script itself set in place of `$name`. A variable from elsewhere stays as it is.
fn fill_in_variables(commands: &mut [Simple]) {
    static USED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$(?:(\w+)|\{(\w+)\})").unwrap());
    let mut room: usize = 1_000_000;
    let mut set: HashMap<String, String> = HashMap::new();
    for command in commands {
        for word in command.words.iter_mut().chain(&mut command.file) {
            if !set.is_empty() && word.contains('$') {
                let value = |found: &regex::Captures| {
                    let name = found.get(1).or(found.get(2)).map_or("", |it| it.as_str());
                    set.get(name).cloned().unwrap_or_else(|| found[0].into())
                };
                let length: usize = USED.captures_iter(word).map(|found| value(&found).len()).sum();
                if length <= room {
                    room -= length;
                    *word = USED.replace_all(word, value).into_owned();
                }
            }
            if let Some((name, value)) = word.split_once('=').filter(|_| is_assignment(word)) {
                set.insert(name.into(), value.into());
            }
        }
    }
}

fn feed_pipes(commands: &mut [Simple]) {
    let mut printed: Vec<String> = vec![];
    for command in commands {
        let own = printed_by(command);
        if !command.is_piped_on {
            command.fed.append(&mut printed);
            continue;
        }
        printed.extend(command.fed.iter().cloned());
        printed.extend(own);
    }
}

/// The text it prints, and for `cat` the names of the files, which a shell would run as well.
fn printed_by(command: &Simple) -> Vec<String> {
    let words = after_prefixes(&command.words);
    match words.split_first() {
        Some((name, rest)) if matches!(&*program(name), "echo" | "printf") => {
            vec![positionals(rest, &[]).cloned().collect::<Vec<_>>().join(" ")]
        }
        Some((name, rest)) if matches!(&*program(name), "cat" | "which") => positionals(rest, &[]).cloned().collect(),
        _ => vec![],
    }
}

/// Whether it writes a script to a file with a name that says nothing, and then runs that file.
fn runs_what_it_wrote(commands: &[Simple], scope: Scope) -> bool {
    let path = |file: &str| file.trim_start_matches("./").to_string();
    let run: HashSet<String> = commands
        .iter()
        .filter_map(|command| {
            let (first, rest) = after_prefixes(&command.words).split_first()?;
            match &*program(first) {
                "source" | "." => rest.first().map(|file| path(file)),
                name if SHELLS.contains(&name) => match shell_runs(name, rest) {
                    ShellRuns::File(file) => Some(path(file)),
                    _ => None,
                },
                _ => Some(path(first)),
            }
        })
        .collect();
    commands.iter().any(|command| {
        written_to(command).is_some_and(|file| run.contains(&path(file)))
            && command.fed.iter().cloned().chain(printed_by(command)).any(|text| script_publishes(&text, scope.deeper()))
    })
}

fn written_to(command: &Simple) -> Option<&str> {
    let words = after_prefixes(&command.words);
    let to_tee = || positionals(words.get(1..)?, &[]).next().filter(|_| program(&words[0]) == "tee");
    command.file.as_ref().or_else(to_tee).map(String::as_str)
}

fn command_publishes(command: &Simple, scope: Scope) -> bool {
    let words = after_prefixes(&command.words);
    if scope.is_over(words.iter().map(String::len).sum()) {
        return true;
    }
    let Some((first, rest)) = words.split_first() else { return false };
    if first.contains(char::is_whitespace) && script_publishes(first, scope.deeper()) {
        return true;
    }
    let program = program(first);
    if let Some(file) = written_to(command)
        && command.fed.iter().cloned().chain(printed_by(command)).any(|text| match FileKind::of(file, &text) {
            FileKind::Shell => script_publishes(&text, scope.deeper()),
            FileKind::Code => code_publishes(&text, scope.deeper()),
            FileKind::Text => false,
        })
    {
        return true;
    }
    if READERS.contains(&&*program) {
        return tool_publishes(words) || program == "git" && git_runs_publishing(rest, scope);
    }
    if launches_publishing(words, &command.fed, scope) || starts_publishing(&program, words, scope) {
        return true;
    }
    if rest.iter().any(|word| word == "-") && command.fed.iter().any(|text| code_publishes(text, scope.deeper())) {
        return true;
    }
    match rest.iter().position(|word| word == "--") {
        Some(at) => words_run_publish(&rest[at + 1..], scope.deeper()),
        None => false,
    }
}

/// Looks for a tool, a shell or an interpreter at every word, as in `docker exec app sh -c "npm publish"`.
fn launches_publishing(words: &[String], fed: &[String], scope: Scope) -> bool {
    for at in 0..words.len() {
        let name = program(&words[at]);
        let rest = &words[at + 1..];
        let is_shell = SHELLS.contains(&&*name) || name == "ssh";
        let is_interpreter = is_interpreter(&name);
        if (is_shell || is_interpreter || TOOLS.contains(&&*name)) && scope.is_over(rest.len()) {
            return true;
        }
        if tool_publishes(&words[at..]) {
            return true;
        }
        let reads = |publishes: fn(&str, Scope) -> bool| fed.iter().any(|text| publishes(text, scope.deeper()));
        if is_shell {
            let runs = if name == "ssh" { ssh_runs(rest) } else { shell_runs(&name, rest) };
            match runs {
                // It holds the rest of the words, so there's nothing left to look at.
                ShellRuns::Text(text) => {
                    return script_publishes(&text, scope.deeper()) || reads_script(&text) && reads(script_publishes);
                }
                ShellRuns::File(file) if scope.is_script(file) => return true,
                ShellRuns::Input if reads(script_publishes) => return true,
                ShellRuns::File(_) | ShellRuns::Input | ShellRuns::Nothing => {}
            }
        } else if is_interpreter {
            match interpreter_runs(&name, rest) {
                InterpreterRuns::Code(text) => return code_publishes(text, scope.deeper()),
                InterpreterRuns::Module(module) => return words_run_publish(module, scope.deeper()),
                InterpreterRuns::File(file) if scope.is_script(file) => return true,
                InterpreterRuns::Input if reads(code_publishes) => return true,
                InterpreterRuns::File(_) | InterpreterRuns::Input => {}
            }
        } else if at > 0 && matches!(&*name, "npm" | "pnpm" | "yarn" | "bun") {
            let mut names = positionals(rest, PACKAGE_VALUES);
            if names.next().is_some_and(|does| does == "run") && names.next().is_some_and(|task| scope.is_script(task)) {
                return true;
            }
        }
    }
    false
}

/// What the program that starts the command runs, by the ways of that program.
fn starts_publishing(program: &str, words: &[String], scope: Scope) -> bool {
    let rest = &words[1..];
    let nested = |words: &[String]| words_run_publish(words, scope.deeper());
    match program {
        "eval" | "iex" | "invoke-expression" => script_publishes(&rest.join(" "), scope.deeper()),
        "source" | "." => rest.first().is_some_and(|file| scope.is_script(file)),
        name if RUNS_TEXT.contains(&name) => {
            let inside = Scope { names: Names::Files, ..scope.deeper() };
            rest.iter()
                .any(|word| inside.is_program(word) || word.contains(char::is_whitespace) && script_publishes(word, inside))
        }
        "find" => rest.iter().position(|word| word.starts_with("-exec")).is_some_and(|at| nested(&rest[at + 1..])),
        "docker" | "podman" | "kubectl" => {
            let is_run = rest.iter().any(|word| matches!(word.as_str(), "exec" | "run"));
            let replaced = rest.iter().position(|word| word.starts_with("--entrypoint")).map(|at| &rest[at..]);
            let text = replaced.and_then(|rest| rest.get(rest.iter().position(|word| word == "-c")? + 1));
            text.is_some_and(|text| script_publishes(text, scope.deeper()))
                || is_run
                    && !rest.iter().any(|word| READERS.contains(&word.as_str()))
                    && rest.iter().any(|word| is_script_file(word) && scope.is_script(word))
        }
        name if PACKAGE_MANAGERS.contains(&name) => {
            if let Some(at) = rest.iter().position(|word| matches!(word.as_str(), "-e" | "--eval")).filter(|_| name == "bun") {
                return rest.get(at + 1).is_some_and(|text| code_publishes(text, scope.deeper()));
            }
            let Some(at) = first_positional(rest, PACKAGE_VALUES) else { return false };
            let after = &rest[at + 1..];
            let runs = |words: &[String]| first_positional(words, PACKAGE_VALUES).is_some_and(|at| nested(&words[at..]));
            match rest[at].as_str() {
                "run" | "run-script" if matches!(name, "npm" | "pnpm" | "yarn" | "bun") => {
                    positionals(after, PACKAGE_VALUES).next().is_some_and(|task| scope.is_script(task))
                }
                "run" | "exec" | "dlx" | "x" => {
                    let text = after.iter().position(|word| matches!(word.as_str(), "-c" | "--call")).map(|at| &after[at + 1..]);
                    match text.filter(|_| name == "npm") {
                        Some(text) => text.first().is_some_and(|text| script_publishes(text, scope.deeper())),
                        None => runs(after),
                    }
                }
                "workspace" => after.get(1..).is_some_and(runs),
                // `tool_publishes` has read its flags already.
                "publish" => false,
                _ => nested(&rest[at..]),
            }
        }
        "turbo" | "nx" | "lerna" => {
            let mut names = positionals(rest, PACKAGE_VALUES);
            names.next().is_some_and(|does| matches!(does.as_str(), "run" | "run-many"))
                && names.any(|task| scope.is_script(task))
        }
        "cargo" => {
            let mut names = positionals(rest, &["-p", "--package", "--bin", "--example", "--features"]);
            match names.next().map(String::as_str) {
                Some("run" | "xtask") => names.any(|task| scope.is_script(task)),
                Some("release") => rest.iter().any(|word| matches!(word.as_str(), "--execute" | "-x")),
                _ => false,
            }
        }
        "make" | "just" | "rake" | "task" => {
            let is_dry = rest.iter().any(|word| matches!(word.as_str(), "-n" | "--just-print"));
            !is_dry
                && scope.names == Names::All
                && positionals(rest, &["-C", "-f", "-j"]).filter(|it| !is_assignment(it)).any(|it| scope.is_script(it))
        }
        _ => scope.is_program(&words[0]),
    }
}

fn git_runs_publishing(rest: &[String], scope: Scope) -> bool {
    let after = |word: &str| rest.iter().position(|it| it == word).map(|at| &rest[at + 1..]);
    let does = first_positional(rest, GIT_VALUES).map(|at| rest[at].as_str());
    let runs = match does {
        Some("submodule") => after("foreach"),
        Some("bisect") => after("run"),
        Some("rebase") => after("--exec").or(after("-x")),
        _ => None,
    };
    runs.is_some_and(|words| words_run_publish(words, scope.deeper()))
}

enum ShellRuns<'a> {
    Text(String),
    File(&'a str),
    Input,
    Nothing,
}

fn shell_runs<'a>(name: &str, rest: &'a [String]) -> ShellRuns<'a> {
    let is_powershell = matches!(name, "pwsh" | "powershell");
    let mut skips = usize::from(name == "su");
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        let flag = word.to_lowercase();
        let short = !is_powershell && name != "cmd" && flag.starts_with(['-', '+']) && !flag.starts_with("--");
        let is_text = match name {
            "cmd" => matches!(&*flag, "/c" | "/k"),
            "pwsh" | "powershell" => matches!(&*flag, "-c" | "-command"),
            _ => short && flag.contains('c'),
        };
        if is_text {
            return ShellRuns::Text(rest[at + 1..].join(" "));
        }
        if short && flag.contains('n') && !flag.contains('o') {
            return ShellRuns::Nothing;
        }
        if short && flag.contains('s') && name != "su" || word == "/dev/stdin" {
            return ShellRuns::Input;
        }
        let takes_value = if is_powershell {
            let alone = ["-noprofile", "-nop", "-nologo", "-noninteractive", "-noni", "-noexit", "-sta", "-mta", "-file", "-f"];
            flag.starts_with('-') && !alone.contains(&&*flag)
        } else {
            short && (flag.ends_with('o') || name == "su" && flag == "-s") || matches!(&*flag, "--rcfile" | "--init-file")
        };
        if takes_value {
            at += 1;
        } else if !(flag.starts_with(['-', '+']) || name == "cmd" && flag.starts_with('/')) {
            if skips == 0 {
                return ShellRuns::File(word);
            }
            skips -= 1;
        }
        at += 1;
    }
    ShellRuns::Input
}

fn ssh_runs(rest: &[String]) -> ShellRuns<'_> {
    let values = ["-i", "-p", "-o", "-l", "-F", "-J", "-L", "-R", "-D"];
    match first_positional(rest, &values).map(|host| rest[host + 1..].join(" ")) {
        Some(text) if !text.is_empty() => ShellRuns::Text(text),
        _ => ShellRuns::Input,
    }
}

/// Whether a shell in the text takes its commands from the input, as in `ssh host 'bash -s'`.
fn reads_script(text: &str) -> bool {
    Reader::read(text).commands.iter().any(|command| {
        after_prefixes(&command.words).split_first().is_some_and(|(first, rest)| {
            let name = program(first);
            SHELLS.contains(&&*name) && matches!(shell_runs(&name, rest), ShellRuns::Input)
        })
    })
}

enum InterpreterRuns<'a> {
    Code(&'a str),
    Module(&'a [String]),
    File(&'a str),
    Input,
}

fn is_interpreter(program: &str) -> bool {
    let name = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    matches!(name, "python" | "node" | "deno" | "ruby" | "perl" | "php" | "tsx" | "ts-node" | "osascript")
}

fn interpreter_runs<'a>(name: &str, rest: &'a [String]) -> InterpreterRuns<'a> {
    let short = |flag: &str, letter| flag.starts_with('-') && !flag.starts_with("--") && flag.ends_with(letter);
    let is_code = |flag: &str| match name {
        "php" => flag == "-r",
        "perl" | "ruby" => short(flag, 'e'),
        name if name.starts_with("python") => short(flag, 'c'),
        _ => matches!(flag, "-e" | "-p" | "-pe" | "--eval" | "--print"),
    };
    let values = ["--import", "--require", "-r", "--loader", "--experimental-loader", "-W", "-X", "-I", "--env-file"];
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        match word.as_str() {
            flag if is_code(flag) => return rest.get(at + 1).map_or(InterpreterRuns::Input, |text| InterpreterRuns::Code(text)),
            "-m" => return InterpreterRuns::Module(&rest[at + 1..]),
            "-" | "/dev/stdin" => return InterpreterRuns::Input,
            flag if values.contains(&flag) => at += 1,
            flag if flag.starts_with('-') => {}
            "run" | "task" if name == "deno" => {}
            file => return InterpreterRuns::File(file),
        }
        at += 1;
    }
    InterpreterRuns::Input
}

/// The programs `tool_publishes` knows.
const TOOLS: &[&str] = &[
    "gh",
    "curl",
    "wget",
    "invoke-restmethod",
    "invoke-webrequest",
    "irm",
    "iwr",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "cargo",
    "poetry",
    "uv",
    "vsce",
    "ovsx",
    "lerna",
    "changeset",
    "hatch",
    "goreleaser",
    "semantic-release",
    "twine",
    "gem",
    "docker",
    "podman",
    "docker-compose",
    "git",
    "gradle",
    "gradlew",
    "mvn",
    "vercel",
    "netlify",
    "wrangler",
    "fly",
    "flyctl",
    "firebase",
];

fn tool_publishes(words: &[String]) -> bool {
    let Some((name, rest)) = words.split_first() else { return false };
    let program = program(name);
    if !TOOLS.contains(&&*program) {
        return false;
    }
    let has = |flag: &str| rest.iter().any(|word| word.eq_ignore_ascii_case(flag));
    let lower = |values: &[&str]| positionals(rest, values).map(|word| word.to_lowercase()).collect::<Vec<_>>();
    if has("--help") || rest.iter().any(|word| word == "-h") {
        return false;
    }
    match &*program {
        "gh" => {
            let does = lower(&["-R", "--repo", "--hostname"]);
            match does.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["release", does, ..] => matches!(does, "create" | "edit" | "upload" | "delete" | "delete-asset"),
                ["pr", "merge", ..] | ["workflow", "run", ..] | ["repo", "delete", ..] => true,
                ["api", ..] => names_what_publishes(rest) && writes(rest, &["--field", "--raw-field", "--input"], Some("fF")),
                _ => false,
            }
        }
        "curl" => {
            let sends = [
                "--data",
                "--data-raw",
                "--data-binary",
                "--data-ascii",
                "--data-urlencode",
                "--form",
                "--json",
                "--upload-file",
            ];
            let is_get = has("--get") || rest.iter().any(|word| word == "-G");
            names_what_publishes(rest) && !is_get && writes(rest, &sends, Some("dFT"))
        }
        "wget" | "invoke-restmethod" | "invoke-webrequest" | "irm" | "iwr" => {
            names_what_publishes(rest)
                && writes(rest, &["--post-data", "--post-file", "--body-data", "--body-file", "-body", "-infile"], None)
        }
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv" | "vsce" | "ovsx" | "lerna" | "changeset" | "hatch" => {
            let other = [
                "add",
                "bench",
                "build",
                "check",
                "clippy",
                "doc",
                "exec",
                "help",
                "i",
                "info",
                "install",
                "ls",
                "remove",
                "rm",
                "run",
                "search",
                "show",
                "test",
                "uninstall",
                "update",
                "view",
                "why",
            ];
            (has("publish") || has("unpublish"))
                && !has("--dry-run")
                && !lower(PACKAGE_VALUES).first().is_some_and(|first| other.contains(&&**first))
        }
        "goreleaser" => !has("--snapshot") && lower(&[]).first().is_some_and(|does| does == "release"),
        "semantic-release" => !has("--dry-run"),
        "twine" => has("upload"),
        "gem" => lower(&[]).first().is_some_and(|does| does == "push"),
        "docker-compose" => lower(COMPOSE_VALUES).first().is_some_and(|does| does == "push") || has("--push"),
        "docker" | "podman" => {
            let does = lower(&["--context", "-c", "-H", "--host", "--config", "-l", "--log-level"]);
            match does.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["push", ..] | ["image" | "manifest", "push", ..] => true,
                ["compose", ..] => lower(COMPOSE_VALUES).get(1).is_some_and(|does| does == "push") || has("--push"),
                ["build" | "buildx" | "image", ..] => has("--push") || has("--push=true"),
                _ => false,
            }
        }
        "gradle" | "gradlew" | "mvn" => {
            !has("--dry-run")
                && lower(&["-p", "-f", "-P"]).iter().any(|task| {
                    let task = task.rsplit(':').next().unwrap_or(task);
                    task == "deploy" || task.starts_with("publish") && !task.ends_with("tomavenlocal")
                })
        }
        "vercel" | "netlify" => {
            let is_live = has("--prod") || has("--target=production") || has("production");
            let does = lower(&["--target", "--scope", "-S", "--token", "-t", "--cwd", "--dir", "-d", "--site", "-s"]);
            is_live && does.first().is_none_or(|does| does == "deploy" || does.contains(['.', '/']))
        }
        "wrangler" | "fly" | "flyctl" | "firebase" => {
            !has("--dry-run")
                && lower(&["-c", "--config", "-a", "--app", "-P", "--project"]).iter().take(2).any(|does| does == "deploy")
        }
        "git" => {
            let Some(at) = first_positional(rest, GIT_VALUES) else { return false };
            rest[at].eq_ignore_ascii_case("push") && pushes_a_release_or_over_others(&rest[at + 1..])
        }
        _ => false,
    }
}

fn pushes_a_release_or_over_others(words: &[String]) -> bool {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        let forms = [
            r"\S*refs/tags/\S*",
            r"(?:\S*:)?(?:v\d+|v?\d+\.\d+[\w.+-]*)",
            // One package's own tag, such as `app-v1.2.0`. A branch such as `you/v2` has a shorter version, if any.
            r"\S+[@/-]v?\d+\.\d+\.\d+[\w.+-]*",
            r"(?:\S*[@/-])?v\$\{?\w+\}?",
            r"\$\{?\w*(?:tag|version)\w*\}?",
        ];
        Regex::new(&format!("(?i)^(?:{})$", forms.join("|"))).unwrap()
    });
    static BRANCH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:\S*:)?(?:refs/heads/|(?:release|releases|feature|feat|fix|hotfix|bugfix|chore)/)").unwrap()
    });
    let short = |word: &str, letters: &[char]| word.starts_with('-') && !word.starts_with("--") && word.contains(letters);
    if words.iter().any(|word| word == "--dry-run" || short(word, &['n'])) {
        return false;
    }
    words.iter().any(|word| {
        matches!(word.as_str(), "--tags" | "--follow-tags" | "--mirror" | "--delete" | "tag")
            || word.starts_with("--force")
            || short(word, &['d', 'f'])
            || word.starts_with(['+', ':'])
            || TAG.is_match(word) && !BRANCH.is_match(word)
    })
}

fn names_what_publishes(words: &[String]) -> bool {
    words.iter().any(|word| {
        let word = word.to_lowercase();
        let parts: Vec<_> = word.split(['/', '?', '#']).collect();
        parts.iter().skip(1).any(|part| matches!(*part, "releases" | "dispatches"))
            || parts.windows(3).any(|part| part[0] == "pulls" && part[2] == "merge")
    })
}

/// Whether a request changes something: by its method, or else because it sends data. `letters` are the short flags that
/// send data, for a program that has short flags.
fn writes(words: &[String], sends: &[&str], letters: Option<&str>) -> bool {
    let (mut method, mut has_data) = (None, false);
    for (at, word) in words.iter().enumerate() {
        let (flag, value) = word.split_once('=').map_or((word.as_str(), None), |(flag, value)| (flag, Some(value)));
        let flag = flag.to_lowercase();
        let next = words.get(at + 1).map(String::as_str);
        if matches!(&*flag, "--request" | "--method" | "-method") {
            method = value.or(next);
        } else if sends.contains(&&*flag) {
            has_data = true;
        } else if let Some((letters, cluster)) = letters.zip(word.strip_prefix('-').filter(|it| !it.starts_with('-'))) {
            // The first letter that takes a value takes the rest of the word.
            let Some((at, letter)) =
                cluster.char_indices().find(|(_, c)| *c == 'X' || letters.contains(*c) || "oHAbcuemKrwxqt".contains(*c))
            else {
                continue;
            };
            if letter == 'X' {
                method = Some(&cluster[at + 1..]).filter(|it| !it.is_empty()).or(next);
            } else {
                has_data |= letters.contains(letter);
            }
        }
    }
    method.map_or(has_data, |method| !matches!(&*method.to_uppercase(), "GET" | "HEAD"))
}

fn is_named_for_publishing(path: &str) -> bool {
    static HUMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z0-9])([A-Z])").unwrap());
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = HUMP.replace_all(name, "$1-$2").to_lowercase();
    if name.contains(".test.") || name.contains(".spec.") || program(path) == "semantic-release" {
        return false;
    }
    let words: Vec<_> = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let looks = ["check", "download", "fetch", "find", "get", "list", "parse", "read", "show", "view", "watch"];
    if words.first().is_some_and(|first| looks.contains(first)) && !words.contains(&"and") {
        return false;
    }
    let is_state = |word: &str| {
        matches!(word, "for" | "is" | "last" | "latest" | "lsb" | "os" | "previous" | "test" | "validate" | "verify" | "wait")
    };
    words.iter().enumerate().any(|(at, word)| {
        let next = words.get(at + 1).copied().unwrap_or_default();
        let before = at.checked_sub(1).map_or("", |before| words[before]);
        match *word {
            _ if is_state(before) => false,
            "release" => !matches!(next, "notes" | "news" | "date" | "dates") && before != "build",
            "publish" | "deploy" | "redeploy" | "republish" => !matches!(next, "date" | "dates"),
            _ => false,
        }
    })
}

enum FileKind {
    Shell,
    Code,
    Text,
}

impl FileKind {
    fn of(file: &str, text: &str) -> Self {
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file).to_lowercase();
        let first = text.lines().next().unwrap_or_default();
        match name.rsplit_once('.').map(|(_, kind)| kind) {
            Some("sh" | "bash" | "zsh" | "command" | "ps1" | "bat" | "cmd") => Self::Shell,
            Some("py" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "rb" | "pl" | "php") => Self::Code,
            _ if !first.starts_with("#!") => Self::Text,
            _ if first.contains("sh") => Self::Shell,
            _ => Self::Code,
        }
    }
}

/// Such as `./release.sh`, and not a word that may mean something else.
fn is_script_file(word: &str) -> bool {
    static FILE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:\./[\w./-]+|[\w./\\-]+\.(?:sh|bash|ps1|bat|cmd))$").unwrap());
    FILE.is_match(word)
}

fn code_publishes(text: &str, scope: Scope) -> bool {
    static SENDS: LazyLock<Regex> = LazyLock::new(|| {
        let url = r#"[a-z]?["'`][^"'`\n]*/(?:releases|dispatches|pulls/[^/"'`\n]+/merge)\b"#;
        let writes = r#"["'`]?(?:post|put|patch|delete)\b"#;
        let forms = [
            format!(r"\.(?:post|put|patch|delete)\(\s*{url}"),
            format!(r"\brequest\(\s*{writes}[^,\n]*,\s*{url}"),
            format!(r#"\b(?:fetch|request|axios)\(\s*{url}(?s:.{{0,400}}?)\bmethod["']?\s*[:=]\s*{writes}"#),
        ];
        Regex::new(&format!("(?i){}", forms.join("|"))).unwrap()
    });
    /// Without any of these the strings in it are only text.
    static RUNS: LazyLock<Regex> = LazyLock::new(|| {
        let calls = r"\w*exec\w*|\w*spawn\w*|\w*popen\w*|subprocess|system|child_process|shelljs|shell|zx|check_\w+|run\w*";
        Regex::new(&format!(r"(?i)\b(?:{calls})\b|\bsh\s*[.(]|[`]|%x")).unwrap()
    });
    if scope.is_over(text.len()) || SENDS.is_match(text) {
        return true;
    }
    if !RUNS.is_match(text) {
        return false;
    }
    let inside = Scope { names: Names::Files, ..scope.deeper() };
    strings(text)
        .iter()
        .any(|together| words_run_publish(together, inside) || together.iter().any(|one| script_publishes(one, inside)))
}

/// The strings in some code. Those with only commas and opening brackets between them come together, as in
/// `"gh", ["release"]`.
fn strings(code: &str) -> Vec<Vec<String>> {
    let mut found: Vec<Vec<String>> = vec![];
    let (mut at, mut joins) = (0, false);
    // Where each quote was looked for in vain, so odd code isn't read again and again.
    let mut open: HashMap<String, usize> = HashMap::new();
    while let Some(c) = code[at..].chars().next() {
        if !matches!(c, '"' | '\'' | '`') {
            joins &= matches!(c, ',' | '[') || c.is_whitespace();
            at += c.len_utf8();
            continue;
        }
        let one = &code[at..=at];
        let three = one.repeat(3);
        let quote = if code[at..].starts_with(&three) { three.as_str() } else { one };
        let start = at + quote.len();
        let read = match open.get(quote).filter(|until| start <= **until) {
            Some(until) => Err(until - start),
            None => string(&code[start..], quote),
        };
        match read {
            Ok((text, length)) => {
                match found.last_mut().filter(|_| joins) {
                    Some(last) => last.push(text),
                    None => found.push(vec![text]),
                }
                (at, joins) = (start + length + quote.len(), true);
            }
            Err(length) => {
                open.insert(quote.into(), start + length);
                (at, joins) = (at + 1, false);
            }
        }
    }
    found
}

/// The string up to its closing quote, and how long it is in the code. Without that quote, how far it looked.
fn string(code: &str, quote: &str) -> Result<(String, usize), usize> {
    let (mut text, mut chars) = (String::new(), code.char_indices());
    while let Some((at, c)) = chars.next() {
        match c {
            _ if code[at..].starts_with(quote) => return Ok((text, at)),
            '\\' => match chars.next().ok_or(code.len())?.1 {
                'n' => text.push('\n'),
                other @ ('\\' | '"' | '\'' | '`') => text.push(other),
                other => text.extend(['\\', other]),
            },
            '\n' if matches!(quote, "\"" | "'") => return Err(at),
            c => text.push(c),
        }
    }
    Err(code.len())
}

/// The name without its folder, `.exe` or version, as in `npm@11`.
fn program(word: &str) -> String {
    if word.starts_with("@changesets/") {
        return "changeset".into();
    }
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word).to_lowercase();
    // `$NPM` most likely holds the path of npm.
    let name = name.trim_start_matches("${").trim_start_matches('$').trim_end_matches('}');
    let name = match name.split_once('@') {
        Some((name, version))
            if !name.is_empty()
                && (version.starts_with(|c: char| c.is_ascii_digit()) || matches!(version, "latest" | "next" | "canary")) =>
        {
            name
        }
        _ => name,
    };
    match [".exe", ".cmd", ".bat"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name) {
        "netlify-cli" => "netlify",
        "firebase-tools" => "firebase",
        name => name,
    }
    .into()
}

fn after_prefixes(mut words: &[String]) -> &[String] {
    while let Some((first, rest)) = words.split_first() {
        let name = program(first);
        if KEYWORDS.contains(&&*name) || is_assignment(first) {
            words = rest;
        } else if PREFIXES.contains(&&*name) || PACKAGE_PREFIXES.contains(&&*name) {
            if name == "command" && rest.first().is_some_and(|flag| matches!(flag.as_str(), "-v" | "-V")) {
                return &[];
            }
            let values: &[&str] = match &*name {
                "sudo" | "doas" => &["-u", "-g", "-C", "-D", "-h", "-p", "--user", "--group"],
                "env" => &["-u", "-C", "--unset", "--chdir"],
                "xargs" => &["-n", "-I", "-P", "-L", "-d", "-s", "-E", "-a"],
                "timeout" => &["-k", "-s", "--kill-after", "--signal"],
                "nice" | "watch" => &["-n", "--adjustment", "--interval"],
                "start-process" => &["-WorkingDirectory", "-Verb"],
                "exec" => &["-a"],
                name if PACKAGE_PREFIXES.contains(&name) => &["-p", "--package"],
                _ => &[],
            };
            let Some(at) = first_positional(rest, values) else { return &[] };
            let is_time = |word: &str| word.trim_end_matches(['s', 'm', 'h', 'd']).parse::<f64>().is_ok();
            words = if name == "timeout" && is_time(&rest[at]) { &rest[at + 1..] } else { &rest[at..] };
        } else {
            break;
        }
    }
    words
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn positionals<'a>(words: &'a [String], with_value: &'a [&str]) -> impl Iterator<Item = &'a String> {
    let mut is_value = false;
    words.iter().filter(move |word| {
        let skip = std::mem::replace(&mut is_value, with_value.contains(&word.as_str()));
        !skip && !word.starts_with('-')
    })
}

fn first_positional(words: &[String], with_value: &[&str]) -> Option<usize> {
    let first = positionals(words, with_value).next()?;
    words.iter().position(|word| std::ptr::eq(word, first))
}

#[derive(Clone, Copy, PartialEq)]
enum Next {
    Word,
    Output,
    Input,
    Nowhere,
}

struct Heredoc {
    command: usize,
    end: String,
    has_tabs: bool,
    is_quoted: bool,
}

/// Splits a script into its commands as a shell would, except that a quote that never closes is an ordinary character, and
/// so is a backslash in a Windows path.
struct Reader<'a> {
    text: &'a str,
    depth: usize,
    at: usize,
    script: Script,
    now: Simple,
    word: Option<String>,
    next: Next,
    heredocs: Vec<Heredoc>,
    missing: Vec<char>,
    /// How many heredocs had no end.
    lost: usize,
}

impl<'a> Reader<'a> {
    fn read(text: &'a str) -> Script {
        Self::read_at(text, 0)
    }

    fn read_at(text: &'a str, depth: usize) -> Script {
        let mut reader = Self {
            text,
            depth,
            at: 0,
            script: Script::default(),
            now: Simple::default(),
            word: None,
            next: Next::Word,
            heredocs: vec![],
            missing: vec![],
            lost: 0,
        };
        while let Some(c) = reader.peek() {
            reader.step(c);
        }
        reader.end_command();
        reader.script
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn push(&mut self, text: &str) {
        self.word.get_or_insert_default().push_str(text);
    }

    fn step(&mut self, c: char) {
        let rest = self.rest();
        self.at += c.len_utf8();
        match c {
            '\\' => self.escape(),
            '$' if rest[1..].starts_with(['\'', '"']) => {}
            '\'' | '"' => match self.closing_quote(rest, c) {
                Some(length) => {
                    let inside = &rest[1..=length];
                    if c == '"' {
                        self.script.inner.extend(substitutions(inside));
                        self.push(&unescape(inside, self.depth));
                    } else {
                        self.push(inside);
                    }
                    self.at += length + 1;
                }
                None => self.push(c.encode_utf8(&mut [0; 4])),
            },
            '`' => match rest[1..].find('`') {
                Some(length) => {
                    self.script.inner.push(rest[1..=length].into());
                    self.push("`");
                    self.at += length + 1;
                }
                None => self.push("`"),
            },
            '$' | '<' | '>' if rest[1..].starts_with('(') => {
                let length = closing_paren_at(&rest[2..], 0);
                let inside = &rest[2..2 + length];
                self.script.inner.push(inside.into());
                self.push(&stand_in(inside, self.depth));
                self.at = (self.at + 1 + length + 1).min(self.text.len());
            }
            '#' if self.word.is_none() => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
            '<' => {
                self.end_word();
                self.input();
            }
            '>' => self.output(),
            '&' if rest[1..].starts_with('>') => self.end_word(),
            '\n' => {
                self.end_command();
                self.take_heredocs();
            }
            '|' if rest[1..].starts_with('|') => {
                self.at += 1;
                self.end_command();
            }
            '|' => {
                self.now.is_piped_on = true;
                self.end_command();
            }
            '(' if rest[1..].starts_with(')') && self.now.words.len() <= 1 => {
                self.end_word();
                self.at += 1;
                self.script.functions.extend(std::mem::take(&mut self.now).words.pop());
            }
            ';' | '&' | '(' | ')' => self.end_command(),
            c if c.is_whitespace() => self.end_word(),
            c => self.push(c.encode_utf8(&mut [0; 4])),
        }
    }

    /// Looks only once for a kind of quote that isn't there.
    fn closing_quote(&mut self, rest: &str, quote: char) -> Option<usize> {
        if self.missing.contains(&quote) {
            return None;
        }
        let found = closing_quote_at(&rest[1..], quote, 0);
        if found.is_none() {
            self.missing.push(quote);
        }
        found
    }

    fn escape(&mut self) {
        let rest = self.rest();
        if let Some(line) = ["\r\n", "\n"].iter().find(|line| rest.starts_with(**line)) {
            self.at += line.len();
        } else if let Some(c) = rest.chars().next().filter(|c| c.is_whitespace() || "\\\"'`$;&|<>()#*?!{}[]".contains(*c)) {
            self.push(c.encode_utf8(&mut [0; 4]));
            self.at += c.len_utf8();
        } else {
            self.push("\\");
        }
    }

    fn input(&mut self) {
        if self.rest().starts_with("<<") {
            self.at += 2;
            self.next = Next::Input;
        } else if self.rest().starts_with('<') {
            self.at += 1;
            let has_tabs = self.rest().starts_with('-');
            self.at += usize::from(has_tabs);
            self.at += self.rest().len() - self.rest().trim_start_matches([' ', '\t']).len();
            let (end, is_quoted, length) = heredoc_end(self.rest());
            self.at += length;
            self.heredocs.push(Heredoc { command: self.script.commands.len(), end, has_tabs, is_quoted });
        } else {
            self.next = Next::Input;
        }
    }

    fn output(&mut self) {
        // The number in `2>` says which output.
        if self.word.as_ref().is_some_and(|word| word.chars().all(|c| c.is_ascii_digit())) {
            self.word = None;
        }
        self.end_word();
        let rest = self.rest();
        self.at += usize::from(rest.starts_with(['>', '|', '&']));
        self.next = if rest.starts_with('&') { Next::Nowhere } else { Next::Output };
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else { return };
        match std::mem::replace(&mut self.next, Next::Word) {
            Next::Word => self.now.words.push(word),
            Next::Output => self.now.file = Some(word),
            Next::Nowhere => {}
            Next::Input => self.now.fed.push(word),
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.next = Next::Word;
        let now = std::mem::take(&mut self.now);
        let is_fed = self.heredocs.iter().any(|it| it.command == self.script.commands.len());
        if is_fed || !now.words.is_empty() || !now.fed.is_empty() {
            self.script.commands.push(now);
        }
    }

    /// The lines up to the one that ends it, and how long that is in the script. `<<` can also be part of a sum, and then
    /// there's no such line.
    fn body_of(&mut self, heredoc: &Heredoc) -> Option<(String, usize)> {
        const MOST_LOST: usize = 32;
        if self.lost > MOST_LOST {
            return None;
        }
        let (mut body, mut length) = (String::new(), 0);
        for line in self.rest().split_inclusive('\n') {
            length += line.len();
            let line = if heredoc.has_tabs { line.trim_start_matches('\t') } else { line };
            if line.trim_end_matches(['\r', '\n']) == heredoc.end {
                return Some((body, length));
            }
            body.push_str(line);
        }
        self.lost += 1;
        None
    }

    fn take_heredocs(&mut self) {
        for heredoc in std::mem::take(&mut self.heredocs) {
            let Some((body, length)) = self.body_of(&heredoc) else { continue };
            self.at += length;
            if !heredoc.is_quoted {
                self.script.inner.extend(substitutions(&body));
            }
            if let Some(command) = self.script.commands.get_mut(heredoc.command) {
                command.fed.push(body);
            }
        }
    }
}

/// What a substitution most likely gives, as far as its text says, or `$`.
fn stand_in(inside: &str, depth: usize) -> String {
    let says = ["cat", "echo", "printf", "which", "command -v"];
    let start = inside.trim_start();
    if ["git describe", "git tag"].iter().any(|command| start.starts_with(command)) {
        return "$tag".into();
    }
    if depth > 2 || !says.iter().any(|command| start.starts_with(command)) {
        return "$".into();
    }
    match &Reader::read_at(inside, depth + 1).commands[..] {
        [one] if one.words.first().is_some_and(|word| word == "command") => one.words.last().cloned().unwrap_or_default(),
        [one] => one.fed.iter().cloned().chain(printed_by(one)).collect::<Vec<_>>().join(" "),
        _ => "$".into(),
    }
}

/// The word that ends a heredoc, whether it's quoted, and how long it is in the script.
fn heredoc_end(text: &str) -> (String, bool, usize) {
    if let Some(quote) = text.chars().next().filter(|c| matches!(c, '\'' | '"'))
        && let Some(length) = text[1..].find(quote)
    {
        return (text[1..=length].into(), true, length + 2);
    }
    let length = text.find(|c: char| c.is_whitespace() || ";&|<>()".contains(c)).unwrap_or(text.len());
    let bare = text[..length].replace(['\'', '"', '\\'], "");
    let is_quoted = bare != text[..length];
    (bare, is_quoted, length)
}

/// Where the quote closes. A substitution in double quotes has quotes of its own.
fn closing_quote_at(text: &str, quote: char, depth: usize) -> Option<usize> {
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^[A-Za-z]:\\[^"\n]*""#).unwrap());
    if quote == '\'' {
        return text.find('\'');
    }
    if let Some(found) = FOLDER.find(text).filter(|found| found.as_str().ends_with("\\\"")) {
        return Some(found.end() - 1);
    }
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        at += c.len_utf8();
        match c {
            _ if c == quote => return Some(at - 1),
            '\\' => at += text[at..].chars().next().map_or(0, char::len_utf8),
            '$' if text[at..].starts_with('(') && depth < DEEPEST => {
                at = (at + 1 + closing_paren_at(&text[at + 1..], depth + 1) + 1).min(text.len());
            }
            _ => {}
        }
    }
    None
}

/// What double quotes hold.
fn unescape(text: &str, depth: usize) -> String {
    let (mut plain, mut at) = (String::new(), 0);
    while let Some(c) = text[at..].chars().next() {
        at += c.len_utf8();
        match (c, text[at..].chars().next()) {
            ('\\', Some('\n')) => at += 1,
            ('\\', Some(next @ ('"' | '\\' | '$' | '`'))) => {
                plain.push(next);
                at += 1;
            }
            ('$', Some('(')) => {
                let length = closing_paren_at(&text[at + 1..], 0);
                plain.push_str(&stand_in(&text[at + 1..at + 1 + length], depth));
                at = (at + 1 + length + 1).min(text.len());
            }
            _ => plain.push(c),
        }
    }
    plain
}

/// Where a substitution closes, or the end of the text.
fn closing_paren_at(text: &str, depth: usize) -> usize {
    let (mut open, mut at) = (0, 0);
    let mut heredocs: Vec<String> = vec![];
    while let Some(c) = text[at..].chars().next() {
        match c {
            '\\' => at += text[at + 1..].chars().next().map_or(0, char::len_utf8),
            '\'' | '"' => match closing_quote_at(&text[at + 1..], c, depth + 1) {
                Some(length) => at += length + 1,
                None => return text.len(),
            },
            '<' if text[at..].starts_with("<<<") => at += 2,
            '<' if text[at..].starts_with("<<") => {
                let end = text[at + 2..].trim_start_matches(['-', ' ', '\t']);
                let (end, _, length) = heredoc_end(end);
                at = text.len() - text[at + 2..].trim_start_matches(['-', ' ', '\t']).len() + length;
                heredocs.push(end);
                continue;
            }
            '\n' if !heredocs.is_empty() => {
                at += 1;
                for end in heredocs.drain(..) {
                    while !text[at..].is_empty() {
                        let line = text[at..].split_inclusive('\n').next().unwrap_or_default();
                        at += line.len();
                        if line.trim() == end {
                            break;
                        }
                    }
                }
                continue;
            }
            '(' => open += 1,
            ')' if open == 0 => return at,
            ')' => open -= 1,
            _ => {}
        }
        at += c.len_utf8();
    }
    text.len()
}

fn substitutions(text: &str) -> Vec<String> {
    let (mut found, mut at) = (vec![], 0);
    while let Some(c) = text[at..].chars().next() {
        at += c.len_utf8();
        match c {
            '\\' => at += text[at..].chars().next().map_or(0, char::len_utf8),
            '$' if text[at..].starts_with('(') => {
                let length = closing_paren_at(&text[at + 1..], 0);
                found.push(text[at + 1..at + 1 + length].into());
                at = (at + length + 2).min(text.len());
            }
            '`' => {
                if let Some(length) = text[at..].find('`') {
                    found.push(text[at..at + length].into());
                    at += length + 1;
                }
            }
            _ => {}
        }
    }
    found
}

//! Checks the terminal it runs in against the numbered rules of docs/PICTURE-PROTOCOL.md.

mod line;
mod rules;
mod show;
mod talk;
mod tty;
mod wire;

use std::path::Path;
use std::process::ExitCode;

use rules::{Bench, CHECKS, Found};
use talk::No;
use tty::{Address, Tty};

const HELP: &str = "\
Checks the terminal it runs in against the rules of the picture protocol Zemes.

  zemes-check [RULE…]       every rule, or only these (T10, T13), with a report on stdout
  zemes-check show          the same picture over Zemes and over kitty's protocol, side by side
  zemes-check resize        a picture that changes its size over and over
  zemes-check watch FILE    a small video; what the terminal says goes to FILE

Keep the window in sight while it runs: what nobody sees can't be checked.
The exit code is 1 when a rule is broken, 2 when the terminal doesn't speak Zemes.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["-h" | "--help" | "help"] => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        ["show"] => once(show::show),
        ["resize"] => once(show::resize),
        ["watch", file] => once(|tty, to| show::watch(tty, to, Path::new(file))),
        _ if args.iter().any(|a| !CHECKS.iter().any(|(rule, ..)| rule == a)) => {
            eprint!("{HELP}");
            ExitCode::from(2)
        }
        _ => check(&args),
    }
}

/// Opens the terminal and asks it where pictures go.
fn start() -> Result<(Tty, Address), String> {
    let mut tty = Tty::open().map_err(|e| format!("no terminal: {e}"))?;
    match tty.address()? {
        Some(to) => Ok((tty, to)),
        None => Err("this terminal doesn't speak Zemes".into()),
    }
}

fn once(run: impl FnOnce(&mut Tty, &Address) -> Result<(), No>) -> ExitCode {
    let done = start().map_err(No::Broken).and_then(|(mut tty, to)| run(&mut tty, &to));
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(No::Broken(why) | No::Unseen(why)) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn check(only: &[&str]) -> ExitCode {
    let (tty, to) = match start() {
        Ok(it) => it,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let mut bench = Bench::new(tty, to);
    let mut report: Vec<(&str, &str, Found)> = Vec::new();
    let chosen = CHECKS.iter().filter(|(rule, ..)| only.is_empty() || only.contains(rule));
    for (rule, what, run) in chosen {
        bench.tty.clear();
        bench.tty.title(&format!("{rule}: {what}"));
        report.push((rule, what, run(&mut bench)));
    }
    drop(bench);

    let mut broken = 0;
    for (rule, what, found) in &report {
        let (word, note) = match found {
            Ok(note) => ("ok", note),
            Err(No::Unseen(why)) => ("not seen", why),
            Err(No::Broken(why)) => {
                broken += 1;
                ("BROKEN", why)
            }
        };
        println!("{rule:8} {word:9} {what}");
        if !note.is_empty() {
            println!("{:18} {note}", "");
        }
    }
    let seen = report.iter().filter(|(.., found)| !matches!(found, Err(No::Unseen(_)))).count();
    println!("{} of {seen} hold, {} can't be seen from here", seen - broken, report.len() - seen);
    if broken > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

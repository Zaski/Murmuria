//! `murmuria-lookout`: the secrets lookout as a command and as Git hooks.
//!
//! ```text
//! murmuria-lookout --install <repo>   install the pre-commit and pre-push hooks
//! murmuria-lookout --staged  <repo>   what a commit would add
//! murmuria-lookout --push    <repo>   everything a push would publish (tree + commit authors)
//! ```
//! Exit code 1 when anything is found, 2 on a usage or Git error.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use murmuria_lookout::{Lang, install, report, scan_push, scan_staged};

const USAGE: &str = "usage: murmuria-lookout --install|--staged|--push [repo]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let lang = Lang::from_env();
    let Some(mode) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let repo = PathBuf::from(if args.len() > 1 {
        args[args.len() - 1].as_str()
    } else {
        "."
    });
    let (commit, push) = if lang == Lang::Es {
        ("el commit", "la subida")
    } else {
        ("the commit", "the push")
    };
    let result = match mode {
        "--install" => match std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| install(&repo, &exe, lang).map_err(|e| e.to_string()))
        {
            Ok(paths) => {
                for p in paths {
                    println!("{}", p.display());
                }
                return ExitCode::SUCCESS;
            }
            Err(e) => Err(e),
        },
        "--staged" => scan_staged(&repo)
            .map(|f| (f, commit))
            .map_err(|e| e.to_string()),
        "--push" => scan_push(&repo, &[])
            .map(|f| (f, push))
            .map_err(|e| e.to_string()),
        "--hook" if args.get(1).map(String::as_str) == Some("pre-commit") => scan_staged(&repo)
            .map(|f| (f, commit))
            .map_err(|e| e.to_string()),
        "--hook" if args.get(1).map(String::as_str) == Some("pre-push") => {
            let mut stdin = String::new();
            let _ = std::io::stdin().read_to_string(&mut stdin);
            let lines: Vec<String> = stdin.lines().map(str::to_string).collect();
            scan_push(&repo, &lines)
                .map(|f| (f, push))
                .map_err(|e| e.to_string())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok((found, what)) => {
            let (text, code) = report(&found, what, lang);
            println!("{text}");
            ExitCode::from(code as u8)
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

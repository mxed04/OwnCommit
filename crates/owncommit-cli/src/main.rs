mod commands;

use std::env;
use std::process::ExitCode;

fn print_help() {
    println!(
        "owncommit {} — Keep Git commit & contributor attribution accurate\n\n\
         USAGE:\n  owncommit <COMMAND> [OPTIONS]\n\n\
         COMMANDS:\n  \
           init       Configure user identity or repo policy (.owncommit.toml)\n  \
           install    Install Git hooks (pre-commit, commit-msg, optional pre-push)\n  \
           uninstall  Remove OwnCommit hooks and restore chained hooks\n  \
           status     Show repository protection status (--json)\n  \
           check      Inspect a message, file, or unpushed commits (--dry-run, --json)\n  \
           doctor     Diagnose Git email, hooks, and core.hooksPath health (--json)\n  \
           adapters   List or inspect AI tool adapters (--json)\n  \
           audit      Inspect or export local audit log entries (--limit, --export, --json)\n  \
           history    Preview, apply, list backups, or roll back history rewrites\n  \
           ci         Evaluate PR commits and metadata in CI (--base, --head, --range, --fail-on, --json)\n  \
           hook       Internal entrypoint invoked by Git hooks\n\n\
         FLAGS:\n  \
           -h, --help     Show help\n  \
           -V, --version  Show version",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("-h") | Some("--help") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("-V") | Some("--version") => {
            println!("owncommit {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("init") => commands::cmd_init(&args[1..]),
        Some("install") => commands::cmd_install(&args[1..]),
        Some("uninstall") => commands::cmd_uninstall(&args[1..]),
        Some("status") => commands::cmd_status(&args[1..]),
        Some("check") => commands::cmd_check(&args[1..]),
        Some("doctor") => commands::cmd_doctor(&args[1..]),
        Some("adapters") => commands::cmd_adapters(&args[1..]),
        Some("audit") => commands::cmd_audit(&args[1..]),
        Some("history") => commands::cmd_history(&args[1..]),
        Some("ci") => commands::cmd_ci(&args[1..]),
        Some("hook") => commands::cmd_hook(&args[1..]),
        Some(other) => {
            eprintln!("Unknown command: '{other}'. Run `owncommit --help` for usage.");
            ExitCode::from(2)
        }
    }
}

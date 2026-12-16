use crate::cli_args::{Cli, TrustAction};
use anyhow::{Result, bail};
use archon_policy::workspace::{self, Review};
use std::io::{self, IsTerminal, Write};

fn terminal() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal() && io::stdout().is_terminal()
}

fn show(review: &Review) {
    eprintln!("Review project {:?}", review.path());
    for change in review.changes() {
        eprintln!("  {change}");
    }
    eprintln!(
        "Values are hidden. Review the project files before authorizing programs and providers."
    );
}

fn read_choice(message: &str) -> Result<String> {
    eprint!("{message} ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_ascii_lowercase())
}

pub(crate) fn manage(action: &TrustAction) -> Result<()> {
    match action {
        TrustAction::Add { folder } => {
            let review = workspace::review(folder)?;
            if review.unchanged() {
                println!("Already approved {:?}", review.path());
                return Ok(());
            }
            show(&review);
            if !terminal() || read_choice("Type yes to save permanent approval [no]")? != "yes" {
                bail!("Approval not saved. Run archon trust add in an interactive terminal.");
            }
            review.save()?;
            println!("Approved {:?}", review.path());
        }
        TrustAction::List => {
            let paths = workspace::list()?;
            if paths.is_empty() {
                println!("No approved folders.");
            }
            for path in paths {
                let status = match workspace::review(std::path::Path::new(&path)) {
                    Ok(review) if review.unchanged() => "approved",
                    Ok(_) => "review required",
                    Err(_) => "unavailable",
                };
                println!("{status}  {path:?}");
            }
        }
        TrustAction::Remove { folder } => {
            workspace::remove(folder)?;
            println!("Removed approval for {folder:?}");
        }
    }
    Ok(())
}

pub(crate) fn startup(cli: &Cli) -> Result<()> {
    // Never compete with a prompt on stdin, a machine-readable command or a background worker.
    if !terminal()
        || cli.command.is_some()
        || cli.bare
        || cli.headless
        || cli.print.is_some()
        || cli.bg.is_some()
        || cli.sessions
        || cli.ps
        || cli.attach.is_some()
        || cli.logs.is_some()
        || cli.kill_session.is_some()
        || cli.list_output_styles
        || cli.list_themes
        || cli.init
        || cli.init_only
    {
        return Ok(());
    }
    let root = std::env::current_dir()?;
    let review = match workspace::review(&root) {
        Ok(review) => review,
        Err(_) => {
            workspace::restrict_root(&root)?;
            eprintln!(
                "Cannot verify folder approval. Continuing with restricted project settings."
            );
            return Ok(());
        }
    };
    if review.unchanged() {
        return Ok(());
    }
    if review.known() {
        eprintln!("Sensitive project settings have changed.");
    }
    show(&review);
    match read_choice("[p] Approve permanently  [s] This session only  [r] Restricted (default)")?
        .as_str()
    {
        "p" => review.save()?,
        "s" => review.for_session()?,
        _ => review.restrict(),
    }
    Ok(())
}

#[test]
fn workspace_trust_commands_parse() {
    use crate::cli_args::Commands;
    use clap::Parser;
    for args in [
        vec!["add"],
        vec!["add", "project one"],
        vec!["list"],
        vec!["remove", "project two"],
    ] {
        let cli = Cli::try_parse_from(["archon", "trust"].into_iter().chain(args)).unwrap();
        assert!(matches!(cli.command, Some(Commands::Trust { .. })));
    }
}

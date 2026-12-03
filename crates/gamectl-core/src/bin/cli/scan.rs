use gamectl_core::scan::{
    ScanEnv, filter_by_store, format_tsv_line, scan_installed_games_with_env,
};
use gamectl_core::{CoreError, Result};

use super::common::{print_usage, take_opt_val};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanCliArgs {
    pub as_json: bool,
    pub store: String,
    pub show_help: bool,
}

pub fn parse_scan_args(args: &[String]) -> Result<ScanCliArgs> {
    let mut parsed = ScanCliArgs {
        as_json: false,
        store: "ALL".to_string(),
        show_help: false,
    };
    let mut i = 0;
    while i < args.len() {
        if let Some((_flag, val)) = take_opt_val(args, &mut i, &["--store"])? {
            parsed.store = val;
            continue;
        }
        match args[i].as_str() {
            "--json" => {
                parsed.as_json = true;
                i += 1;
            }
            "--tsv" => {
                parsed.as_json = false;
                i += 1;
            }
            "--help" | "-h" | "help" => {
                parsed.show_help = true;
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for scan"
                )));
            }
        }
    }
    Ok(parsed)
}

pub fn handle_scan(args: &[String]) -> Result<()> {
    let opts = parse_scan_args(args)?;
    if opts.show_help {
        print_usage();
        return Ok(());
    }
    let env = ScanEnv::from_process();
    let games = filter_by_store(scan_installed_games_with_env(&env), &opts.store);
    if opts.as_json {
        println!("{}", serde_json::to_string(&games)?);
    } else {
        for g in &games {
            println!("{}", format_tsv_line(g));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn parse_scan_args_supports_json_tsv_store_and_errors() {
        assert_eq!(
            parse_scan_args(&[]).expect("default"),
            ScanCliArgs {
                as_json: false,
                store: "ALL".to_string(),
                show_help: false,
            }
        );
        assert_eq!(
            parse_scan_args(&s(&["--json", "--store", "steam"])).expect("json + store"),
            ScanCliArgs {
                as_json: true,
                store: "steam".to_string(),
                show_help: false,
            }
        );
        assert_eq!(
            parse_scan_args(&s(&["--tsv", "--store=gog"])).expect("tsv + store="),
            ScanCliArgs {
                as_json: false,
                store: "gog".to_string(),
                show_help: false,
            }
        );
        assert!(parse_scan_args(&s(&["--store="])).is_err());
        assert!(parse_scan_args(&s(&["--bogus"])).is_err());
    }
}

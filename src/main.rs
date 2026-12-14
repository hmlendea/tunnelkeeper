mod config;
mod ssh;
mod supervisor;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);

const DEFAULT_CONFIG_PATH: &str = "tunnelkeeper.toml";
const CONFIG_ENV_VAR: &str = "TUNNELKEEPER_CONFIG";
const VERSION: &str = env!("CARGO_PKG_VERSION");

extern "C" fn on_signal(signal: i32) {
    // 1 is SIGHUP; every other handled signal asks for a graceful stop.
    if signal == 1 {
        RELOAD_REQUESTED.store(true, Ordering::Relaxed);
    } else {
        STOP_REQUESTED.store(true, Ordering::Relaxed);
    }
}

fn install_signal_handlers() {
    extern "C" {
        fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    }
    unsafe {
        signal(1, on_signal); // SIGHUP: reload configuration
        signal(2, on_signal); // SIGINT
        signal(15, on_signal); // SIGTERM
    }
}

fn print_usage() {
    println!(
        "TunnelKeeper {VERSION} - persistent SSH reverse tunnels from a configuration file\n\
         \n\
         Usage:\n\
         \x20 tunnelkeeper [run] [--config PATH]\n\
         \x20 tunnelkeeper validate [--config PATH]\n\
         \x20 tunnelkeeper show [--config PATH]\n\
         \x20 tunnelkeeper --help | --version\n\
         \n\
         Commands:\n\
         \x20 run        Run the tunnels until interrupted (default).\n\
         \x20 validate    Check the configuration and exit.\n\
         \x20 show        Print the ssh command for each tunnel (secrets redacted).\n\
         \n\
         Options:\n\
         \x20 --config PATH   Configuration file (default: ${CONFIG_ENV_VAR} or ./{DEFAULT_CONFIG_PATH}).\n\
         \n\
         Signals:\n\
         \x20 SIGINT/SIGTERM   Stop gracefully.\n\
         \x20 SIGHUP           Reload the configuration file."
    );
}

enum Command {
    Run { config_path: PathBuf },
    Validate { config_path: PathBuf },
    Show { config_path: PathBuf },
    Help,
    Version,
}

fn resolve_config_path(explicit: Option<String>) -> PathBuf {
    if let Some(path) = explicit {
        return PathBuf::from(path);
    }
    if let Ok(path) = std::env::var(CONFIG_ENV_VAR) {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    PathBuf::from(DEFAULT_CONFIG_PATH)
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let mut command = "run";
    let mut config_arg: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--help" | "-h" | "help" => return Ok(Command::Help),
            "--version" | "-V" | "version" => return Ok(Command::Version),
            "run" | "validate" | "show" => command = arg,
            "--config" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--config requires a path".to_string())?;
                config_arg = Some(value.clone());
            }
            other if other.starts_with("--config=") => {
                config_arg = Some(other["--config=".len()..].to_string());
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
        index += 1;
    }
    let config_path = resolve_config_path(config_arg);
    Ok(match command {
        "validate" => Command::Validate { config_path },
        "show" => Command::Show { config_path },
        _ => Command::Run { config_path },
    })
}

fn load(path: &Path) -> Result<Vec<config::ResolvedTunnel>, String> {
    config::load_and_resolve(path)
}

fn run_tunnels(config_path: &Path, initial: Vec<config::ResolvedTunnel>) -> ExitCode {
    install_signal_handlers();
    let mut tunnels = initial;
    'generation: loop {
        let stop = Arc::new(AtomicBool::new(false));
        let handles: Vec<_> = tunnels
            .iter()
            .cloned()
            .map(|tunnel| {
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || supervisor::run_tunnel(tunnel, stop))
            })
            .collect();
        eprintln!("running {} tunnel(s)", handles.len());
        loop {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                eprintln!("shutdown requested; stopping tunnels");
                stop.store(true, Ordering::Relaxed);
                for handle in handles {
                    let _ = handle.join();
                }
                return ExitCode::SUCCESS;
            }
            if RELOAD_REQUESTED.swap(false, Ordering::Relaxed) {
                match load(config_path) {
                    Ok(reloaded) => {
                        eprintln!(
                            "configuration reloaded ({} tunnel(s)); restarting tunnels",
                            reloaded.len()
                        );
                        stop.store(true, Ordering::Relaxed);
                        for handle in handles {
                            let _ = handle.join();
                        }
                        tunnels = reloaded;
                        continue 'generation;
                    }
                    Err(error) => {
                        eprintln!("reload failed, keeping the previous configuration: {error}");
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("error: {message}\n");
            print_usage();
            return ExitCode::from(2);
        }
    };
    match command {
        Command::Help => {
            print_usage();
            ExitCode::SUCCESS
        }
        Command::Version => {
            println!("tunnelkeeper {VERSION}");
            ExitCode::SUCCESS
        }
        Command::Validate { config_path } => match load(&config_path) {
            Ok(tunnels) => {
                for tunnel in &tunnels {
                    println!(
                        "{}: {}@{}:{} -> bind {} -> {}:{}",
                        tunnel.name,
                        tunnel.remote_user,
                        tunnel.remote_host,
                        tunnel.remote_port,
                        tunnel.forward_spec(),
                        tunnel.local_host,
                        tunnel.local_port
                    );
                }
                println!("configuration is valid ({} tunnel(s))", tunnels.len());
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        },
        Command::Show { config_path } => match load(&config_path) {
            Ok(tunnels) => {
                for tunnel in &tunnels {
                    let mut parts = vec![ssh::program_name(tunnel).to_string()];
                    if tunnel.password_env.is_some() {
                        parts.push("-e".to_string());
                        parts.push("<ssh-binary>".to_string());
                    }
                    parts.extend(ssh::ssh_args(tunnel));
                    println!("# {}", tunnel.name);
                    println!("{}", parts.join(" "));
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        },
        Command::Run { config_path } => match load(&config_path) {
            Ok(tunnels) => run_tunnels(&config_path, tunnels),
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_run_with_default_config_path() {
        match parse_args(&[]).expect("parses") {
            Command::Run { config_path } => {
                assert_eq!(config_path, PathBuf::from(DEFAULT_CONFIG_PATH));
            }
            _ => panic!("expected run command"),
        }
    }

    #[test]
    fn config_flag_accepts_both_spellings() {
        for args in [
            vec![
                "validate".to_string(),
                "--config".to_string(),
                "x.toml".to_string(),
            ],
            vec!["validate".to_string(), "--config=x.toml".to_string()],
        ] {
            match parse_args(&args).expect("parses") {
                Command::Validate { config_path } => {
                    assert_eq!(config_path, PathBuf::from("x.toml"));
                }
                _ => panic!("expected validate command"),
            }
        }
    }

    #[test]
    fn unknown_arguments_are_rejected() {
        assert!(parse_args(&["--nope".to_string()]).is_err());
        assert!(parse_args(&["--config".to_string()]).is_err());
    }
}

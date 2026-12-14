use crate::config::ResolvedTunnel;
use crate::ssh;
use std::io;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const TERMINATION_GRACE: Duration = Duration::from_secs(5);

extern "C" {
    fn setsid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

/// Next backoff delay: double the current one, capped at the maximum.
pub fn next_delay(current_seconds: u64, max_seconds: u64) -> u64 {
    current_seconds.saturating_mul(2).min(max_seconds)
}

fn jittered(delay_seconds: u64) -> Duration {
    // Spread reconnect attempts of several tunnels so they do not retry in
    // lockstep after a network outage. Deterministic enough for tests of
    // `next_delay`; only the sleep duration is randomised here.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos() as u64)
        .unwrap_or(0);
    let base = Duration::from_secs(delay_seconds);
    let spread = Duration::from_millis(nanos % 250);
    base + spread
}

/// Sleep unless stopped. Returns true when the stop flag was raised.
fn sleep_or_stop(delay: Duration, stop: &AtomicBool) -> bool {
    let deadline = Instant::now() + delay;
    loop {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return stop.load(Ordering::Relaxed);
        }
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

fn spawn_child(spec: &ssh::SpawnSpec) -> io::Result<Child> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(value) = &spec.password_env_value {
        command.env("SSHPASS", value);
    }
    // Put the child in its own session so the whole `sshpass`/`ssh` tree can
    // be signalled through its process group on shutdown.
    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        command.pre_exec(|| {
            if setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

fn signal_group(child: &Child, signal: i32) {
    // A negative pid targets the child's whole process group.
    let pid = child.id() as i32;
    unsafe {
        kill(-pid, signal);
    }
}

/// Ask the child tree to exit, escalating to SIGKILL after the grace period.
fn terminate(child: &mut Child) {
    signal_group(child, SIGTERM);
    let deadline = Instant::now() + TERMINATION_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                signal_group(child, SIGKILL);
                let _ = child.wait();
                return;
            }
        }
    }
}

fn forget_host_key(tunnel: &ResolvedTunnel) {
    let spec = tunnel.known_host_spec();
    match Command::new("ssh-keygen")
        .args(["-R", &spec])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(_) => {}
        Err(error) => eprintln!(
            "[{}] warning: could not run ssh-keygen -R {spec}: {error}",
            tunnel.name
        ),
    }
}

/// Run one tunnel forever: connect, wait, and reconnect with backoff until
/// the shared stop flag is raised.
pub fn run_tunnel(tunnel: ResolvedTunnel, stop: Arc<AtomicBool>) {
    let mut delay = tunnel.initial_backoff_seconds;
    while !stop.load(Ordering::Relaxed) {
        if tunnel.forget_existing_host_key {
            forget_host_key(&tunnel);
        }
        let spec = match ssh::spawn_spec(&tunnel) {
            Ok(spec) => spec,
            Err(_) => {
                eprintln!(
                    "[{}] could not resolve SSH credentials; retrying in {delay}s",
                    tunnel.name
                );
                if sleep_or_stop(jittered(delay), &stop) {
                    return;
                }
                delay = next_delay(delay, tunnel.max_backoff_seconds);
                continue;
            }
        };
        eprintln!(
            "[{}] connecting via {} to {}:{} (forward {})",
            tunnel.name,
            spec.program,
            tunnel.remote_host,
            tunnel.remote_port,
            tunnel.forward_spec()
        );
        let mut child = match spawn_child(&spec) {
            Ok(child) => child,
            Err(_) => {
                eprintln!(
                    "[{}] failed to start {}; retrying in {delay}s",
                    tunnel.name, spec.program
                );
                if sleep_or_stop(jittered(delay), &stop) {
                    return;
                }
                delay = next_delay(delay, tunnel.max_backoff_seconds);
                continue;
            }
        };
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if stop.load(Ordering::Relaxed) {
                        terminate(&mut child);
                        return;
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(error) => {
                    eprintln!("[{}] failed to wait for ssh: {error}", tunnel.name);
                    signal_group(&child, SIGKILL);
                    break None;
                }
            }
        };
        let ran_for = started.elapsed();
        if ran_for >= Duration::from_secs(tunnel.stable_after_seconds) {
            delay = tunnel.initial_backoff_seconds;
        }
        let current_delay = delay;
        delay = next_delay(delay, tunnel.max_backoff_seconds);
        match status {
            Some(status) => eprintln!(
                "[{}] ssh exited ({status}) after {}s; reconnecting in {}s",
                tunnel.name,
                ran_for.as_secs(),
                current_delay
            ),
            None => eprintln!(
                "[{}] ssh ended abnormally; reconnecting in {}s",
                tunnel.name, current_delay
            ),
        }
        if sleep_or_stop(jittered(current_delay), &stop) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_until_the_cap() {
        assert_eq!(next_delay(1, 60), 2);
        assert_eq!(next_delay(30, 60), 60);
        assert_eq!(next_delay(60, 60), 60);
        assert_eq!(next_delay(600, 60), 60);
    }

    #[test]
    fn sleep_or_stop_returns_promptly_when_stopped() {
        let stop = AtomicBool::new(true);
        assert!(sleep_or_stop(Duration::from_secs(3600), &stop));
    }

    #[test]
    fn sleep_or_stop_completes_when_not_stopped() {
        let stop = AtomicBool::new(false);
        assert!(!sleep_or_stop(Duration::from_millis(10), &stop));
    }

    #[test]
    fn run_tunnel_stops_promptly_without_spawning_stall() {
        let mut tunnel = crate::config::Config {
            defaults: Default::default(),
            tunnels: vec![crate::config::Tunnel {
                name: Some("test".to_string()),
                remote_user: Some("alice".to_string()),
                remote_host: Some("127.0.0.1".to_string()),
                remote_port: Some(1),
                remote_bind_host: None,
                remote_bind_port: Some(9),
                local_host: None,
                local_port: Some(22),
                password_env: None,
                identity_file: None,
                forget_existing_host_key: false,
            }],
        }
        .resolve()
        .expect("config resolves")[0]
            .clone();
        tunnel.ssh_binary = "/bin/true".to_string();
        tunnel.initial_backoff_seconds = 3600;
        tunnel.max_backoff_seconds = 3600;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = std::thread::spawn(move || run_tunnel(tunnel, flag));
        // Give the child a moment to start and exit, then stop mid-sleep.
        std::thread::sleep(Duration::from_millis(150));
        stop.store(true, Ordering::Relaxed);
        handle.join().expect("tunnel thread joins");
    }
}

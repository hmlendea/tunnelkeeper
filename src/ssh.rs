use crate::config::ResolvedTunnel;

/// How to launch one tunnel attempt. The password, when configured, is
/// passed through the `SSHPASS` environment variable read by
/// `sshpass -e`; it never appears in the argument list or in any log line.
#[derive(Clone, PartialEq)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub password_env_value: Option<String>,
}

impl std::fmt::Debug for SpawnSpec {
    /// Redacts the password so the specification is safe to log or
    /// include in a panic message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpawnSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field(
                "password_env_value",
                &self.password_env_value.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Arguments for the `ssh` process itself, excluding any `sshpass` wrapper.
pub fn ssh_args(tunnel: &ResolvedTunnel) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-N".to_string(),
        "-T".to_string(),
        "-o".to_string(),
        "ExitOnForwardFailure=yes".to_string(),
        "-o".to_string(),
        format!("ServerAliveInterval={}", tunnel.server_alive_interval),
        "-o".to_string(),
        format!("ServerAliveCountMax={}", tunnel.server_alive_count_max),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
        "-o".to_string(),
        "TCPKeepAlive=yes".to_string(),
        "-p".to_string(),
        tunnel.remote_port.to_string(),
        "-R".to_string(),
        tunnel.forward_spec(),
    ];
    if let Some(identity_file) = &tunnel.identity_file {
        args.push("-i".to_string());
        args.push(identity_file.clone());
    }
    args.push(format!("{}@{}", tunnel.remote_user, tunnel.remote_host));
    args
}

/// Program that would be executed for this tunnel, without resolving secrets.
pub fn program_name(tunnel: &ResolvedTunnel) -> &str {
    if tunnel.password_env.is_some() {
        "sshpass"
    } else {
        &tunnel.ssh_binary
    }
}

pub fn spawn_spec(tunnel: &ResolvedTunnel) -> Result<SpawnSpec, String> {
    match &tunnel.password_env {
        Some(variable) => {
            let value = match std::env::var(variable) {
                Ok(value) => value,
                Err(_) => {
                    return Err(format!(
                        "tunnel '{}': environment variable {variable} is not set",
                        tunnel.name
                    ))
                }
            };
            // `sshpass` consumes any leading options as its own, so the ssh
            // binary must be named explicitly before the ssh arguments.
            let mut args = vec!["-e".to_string(), tunnel.ssh_binary.clone()];
            args.extend(ssh_args(tunnel));
            Ok(SpawnSpec {
                program: "sshpass".to_string(),
                args,
                password_env_value: Some(value),
            })
        }
        None => Ok(SpawnSpec {
            program: tunnel.ssh_binary.clone(),
            args: ssh_args(tunnel),
            password_env_value: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Tunnel;
    use std::sync::Mutex;

    // Environment variables are process-global, so tests that set or remove
    // them must not run concurrently.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn resolved() -> ResolvedTunnel {
        crate::config::Config {
            defaults: Default::default(),
            tunnels: vec![Tunnel {
                name: Some("home".to_string()),
                remote_user: Some("alice".to_string()),
                remote_host: Some("example.com".to_string()),
                remote_port: Some(45200),
                remote_bind_host: Some("0.0.0.0".to_string()),
                remote_bind_port: Some(45212),
                local_host: Some("127.0.0.1".to_string()),
                local_port: Some(22),
                password_env: Some("TEST_TUNNELKEEPER_PASSWORD".to_string()),
                identity_file: Some("/home/alice/.ssh/id_ed25519".to_string()),
                forget_existing_host_key: false,
            }],
        }
        .resolve()
        .expect("config resolves")[0]
            .clone()
    }

    #[test]
    fn ssh_args_match_the_original_script() {
        let args = ssh_args(&resolved());
        let joined = args.join(" ");
        assert!(joined.contains("-N -T"), "{joined}");
        assert!(joined.contains("ExitOnForwardFailure=yes"), "{joined}");
        assert!(joined.contains("ServerAliveInterval=30"), "{joined}");
        assert!(joined.contains("ServerAliveCountMax=3"), "{joined}");
        assert!(
            joined.contains("StrictHostKeyChecking=accept-new"),
            "{joined}"
        );
        assert!(joined.contains("TCPKeepAlive=yes"), "{joined}");
        assert!(joined.contains("-p 45200"), "{joined}");
        assert!(joined.contains("-R 0.0.0.0:45212:127.0.0.1:22"), "{joined}");
        assert!(
            joined.contains("-i /home/alice/.ssh/id_ed25519"),
            "{joined}"
        );
        assert!(joined.ends_with("alice@example.com"), "{joined}");
    }

    #[test]
    fn password_uses_sshpass_env_and_never_enters_args() {
        let _guard = ENV_LOCK.lock().expect("env lock is not poisoned");
        unsafe { std::env::set_var("TEST_TUNNELKEEPER_PASSWORD", "s3cret-value") };
        let spec = spawn_spec(&resolved()).expect("spec builds");
        assert_eq!(spec.program, "sshpass");
        assert_eq!(spec.args[0], "-e");
        assert_eq!(spec.args[1], "ssh");
        assert!(spec.password_env_value.as_deref() == Some("s3cret-value"));
        assert!(
            spec.args.iter().all(|arg| !arg.contains("s3cret-value")),
            "password leaked into argv"
        );
        unsafe { std::env::remove_var("TEST_TUNNELKEEPER_PASSWORD") };
    }

    #[test]
    fn spawn_spec_debug_redacts_password() {
        let _guard = ENV_LOCK.lock().expect("env lock is not poisoned");
        unsafe { std::env::set_var("TEST_TUNNELKEEPER_PASSWORD", "s3cret-value") };
        let spec = spawn_spec(&resolved()).expect("spec builds");
        let debug = format!("{spec:?}");
        assert!(!debug.contains("s3cret-value"));
        assert!(debug.contains("<redacted>"));
        unsafe { std::env::remove_var("TEST_TUNNELKEEPER_PASSWORD") };
    }

    #[test]
    fn missing_password_variable_is_an_error_without_leaking() {
        let _guard = ENV_LOCK.lock().expect("env lock is not poisoned");
        unsafe { std::env::remove_var("TEST_TUNNELKEEPER_PASSWORD") };
        let error = spawn_spec(&resolved()).expect_err("missing env var must fail");
        assert!(error.contains("TEST_TUNNELKEEPER_PASSWORD"));
    }

    #[test]
    fn key_only_tunnel_invokes_the_configured_ssh_binary() {
        let mut tunnel = resolved();
        tunnel.password_env = None;
        tunnel.ssh_binary = "/usr/bin/ssh".to_string();
        let spec = spawn_spec(&tunnel).expect("spec builds");
        assert_eq!(spec.program, "/usr/bin/ssh");
        assert_eq!(spec.args[0], "-N");
        assert_eq!(program_name(&tunnel), "/usr/bin/ssh");
    }
}

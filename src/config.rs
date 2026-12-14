use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

const DEFAULT_REMOTE_PORT: u16 = 22;
const DEFAULT_LOCAL_HOST: &str = "127.0.0.1";
const DEFAULT_REMOTE_BIND_HOST: &str = "127.0.0.1";
const DEFAULT_SSH_BINARY: &str = "ssh";
const DEFAULT_SERVER_ALIVE_INTERVAL: u32 = 30;
const DEFAULT_SERVER_ALIVE_COUNT_MAX: u32 = 3;
const DEFAULT_INITIAL_BACKOFF_SECONDS: u64 = 1;
const DEFAULT_MAX_BACKOFF_SECONDS: u64 = 60;
const DEFAULT_STABLE_AFTER_SECONDS: u64 = 60;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub defaults: Defaults,
    pub tunnels: Vec<Tunnel>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Defaults {
    pub remote_port: Option<u16>,
    pub local_host: Option<String>,
    pub remote_bind_host: Option<String>,
    pub server_alive_interval: Option<u32>,
    pub server_alive_count_max: Option<u32>,
    pub initial_backoff_seconds: Option<u64>,
    pub max_backoff_seconds: Option<u64>,
    pub stable_after_seconds: Option<u64>,
    pub ssh_binary: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tunnel {
    pub name: Option<String>,
    pub remote_user: Option<String>,
    pub remote_host: Option<String>,
    pub remote_port: Option<u16>,
    pub remote_bind_host: Option<String>,
    pub remote_bind_port: Option<u16>,
    pub local_host: Option<String>,
    pub local_port: Option<u16>,
    pub password_env: Option<String>,
    pub identity_file: Option<String>,
    pub forget_existing_host_key: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTunnel {
    pub name: String,
    pub remote_user: String,
    pub remote_host: String,
    pub remote_port: u16,
    pub remote_bind_host: String,
    pub remote_bind_port: u16,
    pub local_host: String,
    pub local_port: u16,
    pub password_env: Option<String>,
    pub identity_file: Option<String>,
    pub forget_existing_host_key: bool,
    pub ssh_binary: String,
    pub server_alive_interval: u32,
    pub server_alive_count_max: u32,
    pub initial_backoff_seconds: u64,
    pub max_backoff_seconds: u64,
    pub stable_after_seconds: u64,
}

impl ResolvedTunnel {
    /// Forward specification in `ssh -R` syntax.
    pub fn forward_spec(&self) -> String {
        if self.remote_bind_host.is_empty() {
            format!(
                "{}:{}:{}",
                self.remote_bind_port, self.local_host, self.local_port
            )
        } else {
            format!(
                "{}:{}:{}:{}",
                self.remote_bind_host, self.remote_bind_port, self.local_host, self.local_port
            )
        }
    }

    /// Value understood by `ssh-keygen -R` for this remote host.
    pub fn known_host_spec(&self) -> String {
        if self.remote_port == DEFAULT_REMOTE_PORT {
            self.remote_host.clone()
        } else {
            format!("[{}]:{}", self.remote_host, self.remote_port)
        }
    }
}

pub fn load_and_resolve(path: &Path) -> Result<Vec<ResolvedTunnel>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read configuration file {}: {error}", path.display()))?;
    let config: Config =
        toml::from_str(&text).map_err(|error| format!("invalid configuration file: {error}"))?;
    config.resolve()
}

fn expand_home(value: &str) -> String {
    if value == "~" {
        std::env::var("HOME").unwrap_or_else(|_| value.to_string())
    } else if let Some(rest) = value.strip_prefix("~/") {
        match std::env::var("HOME") {
            Ok(home) => format!("{home}/{rest}"),
            Err(_) => value.to_string(),
        }
    } else {
        value.to_string()
    }
}

fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

impl Config {
    pub fn resolve(&self) -> Result<Vec<ResolvedTunnel>, String> {
        let mut errors: Vec<String> = Vec::new();
        if self.tunnels.is_empty() {
            errors.push("at least one [[tunnels]] entry is required".to_string());
        }

        let initial_backoff = self
            .defaults
            .initial_backoff_seconds
            .unwrap_or(DEFAULT_INITIAL_BACKOFF_SECONDS);
        let max_backoff = self
            .defaults
            .max_backoff_seconds
            .unwrap_or(DEFAULT_MAX_BACKOFF_SECONDS);
        if initial_backoff == 0 {
            errors.push("defaults.initial_backoff_seconds must be at least 1".to_string());
        }
        if max_backoff < initial_backoff {
            errors.push(
                "defaults.max_backoff_seconds must be greater than or equal to initial_backoff_seconds"
                    .to_string(),
            );
        }

        let mut seen_names: HashSet<String> = HashSet::new();
        let mut resolved: Vec<ResolvedTunnel> = Vec::new();

        for (index, tunnel) in self.tunnels.iter().enumerate() {
            let label = tunnel
                .name
                .as_deref()
                .filter(|name| !is_blank(name))
                .map(|name| format!("tunnel '{name}'"))
                .unwrap_or_else(|| format!("tunnel #{}", index + 1));
            let mut tunnel_errors: Vec<String> = Vec::new();
            let name = match &tunnel.name {
                Some(value) if !is_blank(value) => value.trim().to_string(),
                _ => {
                    tunnel_errors.push(format!("{label}: name is required and must not be blank"));
                    String::new()
                }
            };
            if !name.is_empty() && !seen_names.insert(name.clone()) {
                tunnel_errors.push(format!("{label}: duplicate tunnel name '{name}'"));
            }
            let remote_user = match &tunnel.remote_user {
                Some(value) if !is_blank(value) => value.trim().to_string(),
                _ => {
                    tunnel_errors.push(format!(
                        "{label}: remote_user is required and must not be blank"
                    ));
                    String::new()
                }
            };
            let remote_host = match &tunnel.remote_host {
                Some(value) if !is_blank(value) => value.trim().to_string(),
                _ => {
                    tunnel_errors.push(format!(
                        "{label}: remote_host is required and must not be blank"
                    ));
                    String::new()
                }
            };
            let remote_bind_port = match tunnel.remote_bind_port {
                Some(port) if port != 0 => port,
                _ => {
                    tunnel_errors.push(format!(
                        "{label}: remote_bind_port is required and must be between 1 and 65535"
                    ));
                    0
                }
            };
            let local_port = match tunnel.local_port {
                Some(port) if port != 0 => port,
                _ => {
                    tunnel_errors.push(format!(
                        "{label}: local_port is required and must be between 1 and 65535"
                    ));
                    0
                }
            };

            let remote_port = tunnel
                .remote_port
                .or(self.defaults.remote_port)
                .unwrap_or(DEFAULT_REMOTE_PORT);
            if remote_port == 0 {
                tunnel_errors.push(format!("{label}: remote_port must be between 1 and 65535"));
            }

            let password_env = tunnel.password_env.clone().filter(|v| !is_blank(v));
            if tunnel.password_env.is_some() && password_env.is_none() {
                tunnel_errors.push(format!("{label}: password_env must not be blank when set"));
            }

            if tunnel_errors.is_empty() {
                resolved.push(ResolvedTunnel {
                    name,
                    remote_user,
                    remote_host,
                    remote_port,
                    remote_bind_host: tunnel
                        .remote_bind_host
                        .clone()
                        .or_else(|| self.defaults.remote_bind_host.clone())
                        .unwrap_or_else(|| DEFAULT_REMOTE_BIND_HOST.to_string()),
                    remote_bind_port,
                    local_host: tunnel
                        .local_host
                        .clone()
                        .or_else(|| self.defaults.local_host.clone())
                        .unwrap_or_else(|| DEFAULT_LOCAL_HOST.to_string()),
                    local_port,
                    password_env,
                    identity_file: tunnel.identity_file.as_ref().map(|v| expand_home(v)),
                    forget_existing_host_key: tunnel.forget_existing_host_key,
                    ssh_binary: self
                        .defaults
                        .ssh_binary
                        .clone()
                        .unwrap_or_else(|| DEFAULT_SSH_BINARY.to_string()),
                    server_alive_interval: self
                        .defaults
                        .server_alive_interval
                        .unwrap_or(DEFAULT_SERVER_ALIVE_INTERVAL),
                    server_alive_count_max: self
                        .defaults
                        .server_alive_count_max
                        .unwrap_or(DEFAULT_SERVER_ALIVE_COUNT_MAX),
                    initial_backoff_seconds: initial_backoff,
                    max_backoff_seconds: max_backoff,
                    stable_after_seconds: self
                        .defaults
                        .stable_after_seconds
                        .unwrap_or(DEFAULT_STABLE_AFTER_SECONDS),
                });
            }
            errors.extend(tunnel_errors);
        }

        if errors.is_empty() {
            Ok(resolved)
        } else {
            Err(format!(
                "configuration is invalid:\n- {}",
                errors.join("\n- ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Vec<ResolvedTunnel>, String> {
        let config: Config = toml::from_str(text).expect("valid TOML");
        config.resolve()
    }

    const MINIMAL: &str = r#"
[[tunnels]]
name = "home"
remote_user = "alice"
remote_host = "example.com"
remote_bind_port = 45212
local_port = 22
"#;

    #[test]
    fn minimal_tunnel_gets_documented_defaults() {
        let resolved = parse(MINIMAL).expect("minimal config resolves");
        let tunnel = &resolved[0];
        assert_eq!(tunnel.remote_port, 22);
        assert_eq!(tunnel.local_host, "127.0.0.1");
        assert_eq!(tunnel.remote_bind_host, "127.0.0.1");
        assert_eq!(tunnel.ssh_binary, "ssh");
        assert_eq!(tunnel.forward_spec(), "127.0.0.1:45212:127.0.0.1:22");
    }

    #[test]
    fn defaults_are_applied_and_tunnel_values_win() {
        let resolved = parse(
            r#"
            [defaults]
            remote_port = 45200
            local_host = "10.0.0.5"

            [[tunnels]]
            name = "home"
            remote_user = "alice"
            remote_host = "example.com"
            remote_bind_host = "0.0.0.0"
            remote_bind_port = 45212
            local_port = 2222
            "#,
        )
        .expect("config resolves");
        let tunnel = &resolved[0];
        assert_eq!(tunnel.remote_port, 45200);
        assert_eq!(tunnel.local_host, "10.0.0.5");
        assert_eq!(tunnel.forward_spec(), "0.0.0.0:45212:10.0.0.5:2222");
        assert_eq!(tunnel.known_host_spec(), "[example.com]:45200");
    }

    #[test]
    fn empty_bind_host_omits_the_bind_address() {
        let resolved = parse(
            r#"
            [[tunnels]]
            name = "home"
            remote_user = "alice"
            remote_host = "example.com"
            remote_bind_host = ""
            remote_bind_port = 8080
            local_port = 80
            "#,
        )
        .expect("config resolves");
        assert_eq!(resolved[0].forward_spec(), "8080:127.0.0.1:80");
        assert_eq!(resolved[0].known_host_spec(), "example.com");
    }

    #[test]
    fn missing_required_fields_are_all_reported() {
        let error = parse(
            r#"
            [[tunnels]]
            name = "broken"
            "#,
        )
        .expect_err("incomplete config must fail");
        assert!(error.contains("remote_user is required"), "{error}");
        assert!(error.contains("remote_host is required"), "{error}");
        assert!(error.contains("remote_bind_port is required"), "{error}");
        assert!(error.contains("local_port is required"), "{error}");
    }

    #[test]
    fn duplicate_names_and_zero_ports_are_rejected() {
        let error = parse(
            r#"
            [[tunnels]]
            name = "home"
            remote_user = "alice"
            remote_host = "example.com"
            remote_bind_port = 0
            local_port = 22

            [[tunnels]]
            name = "home"
            remote_user = "alice"
            remote_host = "example.com"
            remote_bind_port = 45213
            local_port = 22
            "#,
        )
        .expect_err("invalid config must fail");
        assert!(error.contains("duplicate tunnel name"), "{error}");
        assert!(error.contains("remote_bind_port is required"), "{error}");
    }

    #[test]
    fn no_tunnels_is_rejected() {
        let error = parse("").expect_err("empty config must fail");
        assert!(error.contains("at least one [[tunnels]]"), "{error}");
    }

    #[test]
    fn backwards_backoff_bounds_are_rejected() {
        let error = parse(
            r#"
            [defaults]
            initial_backoff_seconds = 10
            max_backoff_seconds = 5

            [[tunnels]]
            name = "home"
            remote_user = "alice"
            remote_host = "example.com"
            remote_bind_port = 1
            local_port = 22
            "#,
        )
        .expect_err("backwards bounds must fail");
        assert!(error.contains("max_backoff_seconds"), "{error}");
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let result: Result<Config, _> = toml::from_str(
            r#"
            [[tunnels]]
            name = "home"
            remtoe_host = "example.com"
            "#,
        );
        assert!(result.is_err());
    }
}

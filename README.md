[![Donate](https://img.shields.io/badge/-%E2%99%A5%20Donate-%23ff69b4)](https://hmlendea.go.ro/funding)
[![Latest Release](https://img.shields.io/github/v/release/hmlendea/tunnelkeeper)](https://github.com/hmlendea/tunnelkeeper/releases/latest)
[![Build Status](https://github.com/hmlendea/tunnelkeeper/actions/workflows/rust.yml/badge.svg)](https://github.com/hmlendea/tunnelkeeper/actions/workflows/rust.yml)
[![Security Scan](https://github.com/hmlendea/tunnelkeeper/actions/workflows/security.yml/badge.svg)](https://github.com/hmlendea/tunnelkeeper/actions/workflows/security.yml)
[![License](https://img.shields.io/github/license/hmlendea/tunnelkeeper)](https://github.com/hmlendea/tunnelkeeper/blob/master/LICENSE)

# TunnelKeeper

TunnelKeeper is a Rust command-line tool that keeps persistent SSH reverse tunnels alive. All tunnels are described in a single TOML configuration file, each running under its own reconnect loop with exponential backoff, so a one-purpose bash script becomes one data entry instead of a script to maintain.

## 📑 Table of Contents

- [Capabilities](#capabilities)
- [Use Cases](#use-cases)
- [Usage](#usage)
- [Command Reference](#command-reference)
- [Known Limitations](#known-limitations)
- [System Requirements](#system-requirements)
- [Installation](#installation)
  - [Installation from Source](#installation-from-source)
  - [Verification](#verification)
  - [Upgrading](#upgrading)
  - [Uninstallation](#uninstallation)
- [Configuration](#configuration)
  - [Configuration Files](#configuration-files)
  - [Settings](#settings)
  - [Command-Line Options](#command-line-options)
  - [Precedence](#precedence)
  - [Reload Behaviour](#reload-behaviour)
  - [Secret Management](#secret-management)
  - [Network Ports](#network-ports)
  - [Validation](#validation)
- [Compatibility](#compatibility)
- [Integrations](#integrations)
- [Authentication and Authorisation](#authentication-and-authorisation)
- [Privacy and Data](#privacy-and-data)
- [Development](#development)
  - [Requirements](#requirements)
  - [Setup](#setup)
  - [Build](#build)
  - [Run](#run)
  - [Test](#test)
  - [Linting](#linting)
  - [Formatting](#formatting)
  - [Release](#release)
  - [Dependencies](#dependencies)
- [GitHub Actions](#github-actions)
- [Project Structure](#project-structure)
  - [Directories](#directories)
- [Architecture](#architecture)
- [Deployment](#deployment)
  - [Configuration and Secrets](#configuration-and-secrets)
  - [Observability](#observability)
- [Troubleshooting](#troubleshooting)
- [Contributing](#contributing)
- [Code of Conduct](#code-of-conduct)
- [Security](#security)
- [Support](#support)
- [Project Engagement](#project-engagement)
- [License](#license)

## ✨ Capabilities

- Several reverse tunnels in one process, each with its own reconnect thread
- Password authentication through `sshpass -e`, with the secret passed via the environment and never through process arguments or logs, or key authentication through `identity_file`
- Exponential backoff with jitter between reconnection attempts, reset after a tunnel has stayed connected for a configurable stable period
- `ExitOnForwardFailure=yes`, so a failed remote bind ends the attempt instead of leaving a silently dead tunnel
- Server keepalives through `ServerAliveInterval` and `ServerAliveCountMax`, so half-open connections are detected and re-established
- Optional `ssh-keygen -R` of the remote host before every attempt, for hosts whose address is recycled between machines
- Configuration validation before anything connects, with every problem reported at once and unknown keys rejected
- Live configuration reload on `SIGHUP`, retaining the previous valid tunnels when the new file is invalid
- A single static binary with no runtime dependencies beyond the system `ssh`, plus `sshpass` only for password-authenticated tunnels

## 🎯 Use Cases

- **Persistent reverse tunnels:** Expose a local service through a remote SSH server, with automatic reconnection when the connection drops.
- **Replacing one-purpose bash scripts:** Represent each former script and its tunnel as a `[[tunnels]]` entry in one configuration file.
- **Unattended operation:** Run under a service manager such as `systemd`, and reload the configuration with `SIGHUP` without restarting the service unit.

## 🚀 Usage

```bash
# Run the tunnels until interrupted (default command).
tunnelkeeper --config tunnelkeeper.toml

# Check a configuration file and exit.
tunnelkeeper validate --config tunnelkeeper.toml

# Print the ssh command line for every tunnel (secrets are never shown).
tunnelkeeper show --config tunnelkeeper.toml
```

Signals:

| Signal | Effect |
| --- | --- |
| `SIGINT`, `SIGTERM` | Stop every tunnel gracefully and exit |
| `SIGHUP` | Reload the configuration file and restart the tunnels defined by it |

## ⌨️ Command Reference

| Command | Description |
|---------|-------------|
| `run` | Run the tunnels until interrupted (default) |
| `validate` | Check the configuration and exit |
| `show` | Print the ssh command for each tunnel, with secrets redacted |
| `--help`, `-h` | Print usage information |
| `--version`, `-V` | Print the TunnelKeeper version |

## ⚠️ Known Limitations

- TunnelKeeper shells out to the system OpenSSH client; it is not a standalone SSH implementation and requires `ssh` on the system.
- Password-authenticated tunnels additionally require `sshpass`.
- Signal handling and process-group management are Unix-specific (`SIGHUP`, `SIGINT`, `SIGTERM`, and `setsid`); native Windows operation is unsupported.
- `forget_existing_host_key` deliberately weakens host-key verification for the listed host by removing its `known_hosts` entry before every attempt; enable it only for addresses that genuinely change machines.

## 🖥️ System Requirements

| Component | Minimum | Recommended |
|-----------|---------|-------------|
| Operating system | Linux or another Unix-like system | Linux with `systemd` |
| OpenSSH client | `ssh` available | N/A |
| `sshpass` | Required for password-authenticated tunnels | N/A |

## 📦 Installation

### Installation from Source

```bash
cargo build --release
sudo install -m 0755 target/release/tunnelkeeper /usr/local/bin/
cp tunnelkeeper.example.toml tunnelkeeper.toml
chmod 600 tunnelkeeper.toml
```

Edit `tunnelkeeper.toml` to describe the tunnels. See [`tunnelkeeper.example.toml`](tunnelkeeper.example.toml) for a heavily commented example. [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) is a ready-made unit using `EnvironmentFile=` for the password; adjust the paths and the user in it, then enable it with `systemctl enable --now tunnelkeeper`.

### Verification

```bash
tunnelkeeper --version
tunnelkeeper validate --config tunnelkeeper.toml
```

### Upgrading

Rebuild and reinstall the binary, then reload the configuration without restarting the service unit:

```bash
cargo build --release
sudo install -m 0755 target/release/tunnelkeeper /usr/local/bin/
systemctl reload tunnelkeeper
```

### Uninstallation

Uninstallation leaves the service unit, configuration, and environment file in place, so remove them explicitly:

```bash
sudo systemctl disable --now tunnelkeeper
sudo rm /etc/systemd/system/tunnelkeeper.service
sudo rm /usr/local/bin/tunnelkeeper
sudo rm -r /etc/tunnelkeeper
sudo systemctl daemon-reload
```

Adjust the paths to match the installation.

## ⚙️ Configuration

All tunnels are described in a single TOML configuration file. Unknown keys are rejected, so a typo such as `remtoe_host` fails validation instead of being silently ignored. Migrating from the original bash script maps `REMOTE_USER`, `REMOTE_HOST`, and `REMOTE_PORT` to `remote_user`, `remote_host`, and `remote_port`, `REMOTE_BIND_PORT` to `remote_bind_port`, and `LOCAL_HOST` and `LOCAL_PORT` to `local_host` and `local_port`; an embedded `SSH_PASSWORD` becomes `password_env = "SSH_PASSWORD"` with the variable exported instead, `ssh-keygen -R` on every start becomes `forget_existing_host_key = true`, and `sshpass -p` with the password in the arguments becomes `sshpass -e` with `SSHPASS` taken from the named variable. Editing and re-running the script becomes editing the configuration file and sending `SIGHUP`.

### Configuration Files

| File | Scope | Purpose |
|------|-------|---------|
| `./tunnelkeeper.toml` | Runtime | Configuration file loaded by default |
| [`tunnelkeeper.example.toml`](tunnelkeeper.example.toml) | Repository | Commented example configuration |

### Settings

The subsequent settings are recognised:
| Section | Key | Type | Default | Required | Description |
|---------|-----|------|---------|----------|-------------|
| `defaults` | `initial_backoff_seconds` | `u64` | `1` | No | First reconnect delay in seconds; must be at least 1 |
| `defaults` | `local_host` | `string` | `127.0.0.1` | No | Local address to forward to |
| `defaults` | `max_backoff_seconds` | `u64` | `60` | No | Maximum reconnect delay in seconds; must be at least `initial_backoff_seconds` |
| `defaults` | `remote_bind_host` | `string` | `127.0.0.1` | No | Bind address on the remote server; an empty value lets the server decide |
| `defaults` | `remote_port` | `u16` | `22` | No | SSH port of the remote server |
| `defaults` | `server_alive_count_max` | `u32` | `3` | No | `ServerAliveCountMax` keepalive count |
| `defaults` | `server_alive_interval` | `u32` | `30` | No | `ServerAliveInterval` in seconds |
| `defaults` | `ssh_binary` | `string` | `ssh` | No | Path or name of the SSH binary to execute |
| `defaults` | `stable_after_seconds` | `u64` | `60` | No | Connected duration after which the backoff resets |
| `tunnels` | `forget_existing_host_key` | `bool` | `false` | No | Run `ssh-keygen -R` for the remote host before connecting |
| `tunnels` | `identity_file` | `string` | `—` | No | Path to a private key passed with `-i`; a leading `~/` is expanded |
| `tunnels` | `local_host` | `string` | `defaults.local_host` or `127.0.0.1` | No | Local address to forward to |
| `tunnels` | `local_port` | `u16` | `—` | Yes | Port on the local machine to forward to, between 1 and 65535 |
| `tunnels` | `name` | `string` | `—` | Yes | Unique, non-blank name used in log lines |
| `tunnels` | `password_env` | `string` | `—` | No | Name of the environment variable holding the SSH password; must not be blank when set |
| `tunnels` | `remote_bind_host` | `string` | `defaults.remote_bind_host` or `127.0.0.1` | No | Bind address on the remote server; empty means the plain `bind_port:local:port` form |
| `tunnels` | `remote_bind_port` | `u16` | `—` | Yes | Port bound on the remote server, between 1 and 65535 |
| `tunnels` | `remote_host` | `string` | `—` | Yes | Host name or address of the remote SSH server |
| `tunnels` | `remote_port` | `u16` | `defaults.remote_port` or `22` | No | SSH port of the remote server, between 1 and 65535 |
| `tunnels` | `remote_user` | `string` | `—` | Yes | User on the remote SSH server |
| `tunnels` | `local_host` | `string` | `127.0.0.1` | No | Local address to forward to |

### Command-Line Options

| Option | Value | Default | Description |
|--------|-------|---------|-------------|
| `--config` | `PATH` | `$TUNNELKEEPER_CONFIG` or `./tunnelkeeper.toml` | Configuration file to load; the `--config=PATH` spelling is also accepted |

### Precedence

Configuration sources, from highest to lowest precedence:

1. The `--config` command-line option.
2. The `TUNNELKEEPER_CONFIG` environment variable.
3. `./tunnelkeeper.toml`.

Within the configuration file, a tunnel value takes precedence over the corresponding `[defaults]` value, which takes precedence over the built-in default.

### Reload Behaviour

Sending `SIGHUP` reloads the configuration file. The new file is fully parsed and validated first; when it is invalid, the previous tunnels keep running and the error is reported. When it is valid, the old generation is stopped and the tunnels defined by the new file are started. `SIGINT` and `SIGTERM` stop every tunnel gracefully and exit.

### Secret Management

A password is referenced by name through `password_env` and read from that environment variable at connection time. It is handed to `sshpass -e` through `SSHPASS` and never appears in process arguments, the configuration file, log lines, or `validate` and `show` output. Under `systemd`, supply the variable through an `EnvironmentFile=` outside the repository with `0600` permissions. Document secret names and sources only; never commit secret values.

### Network Ports

| Port | Protocol | Direction | Purpose | Required |
|------|----------|-----------|---------|----------|
| `remote_port` | TCP | Outgoing to the remote SSH server | SSH connection to the remote server | Yes |
| `remote_bind_port` | TCP | Bound on the remote server | Reverse-tunnel bind port forwarded to the local service | Yes |
| `local_port` | TCP | Outgoing to the local service | Local target of the forwarded traffic | Yes |

### Validation

```bash
tunnelkeeper validate --config tunnelkeeper.toml
```

Validation reports every problem at once and exits without connecting. At least one `[[tunnels]]` entry is required, tunnel names must be unique, and unknown keys are rejected.

## 🧩 Compatibility

| Component | Supported Versions | Notes |
|-----------|--------------------|-------|
| Operating system | Linux and other Unix-like systems | Signal handling uses `SIGHUP`, `SIGINT`, and `SIGTERM` |
| OpenSSH client | Any `ssh` client on the system | Invoked as an external process; `ssh-keygen` is also required when `forget_existing_host_key` is enabled |
| `systemd` | Optional | Used only by the example service unit for unattended operation |

## 🔌 Integrations

| Integration | Compatibility | Purpose | Required |
|-------------|---------------|---------|----------|
| OpenSSH `ssh` | System installation | Establishes each reverse tunnel | Yes |
| `sshpass` | System installation | Supplies a password from `SSHPASS` to `ssh` | Only for password-authenticated tunnels |
| `ssh-keygen` | System installation | Removes an existing `known_hosts` entry before connecting | Only when `forget_existing_host_key` is enabled |
| `systemd` | Optional | Runs TunnelKeeper unattended and reloads it on `SIGHUP` | No |

## 🔐 Authentication and Authorisation

TunnelKeeper authenticates to each remote SSH server on behalf of the configured `remote_user`. Two methods are supported: password authentication, where `password_env` names the environment variable holding the password and `sshpass -e` consumes it, and key authentication, where `identity_file` names a private key passed to `ssh` with `-i`. Host keys use `StrictHostKeyChecking=accept-new`: an unknown host key is recorded on first use, and a changed key still stops the connection, unless `forget_existing_host_key` is enabled for that tunnel.

## 🛡️ Privacy and Data

TunnelKeeper does not persist tunnel traffic or SSH passwords.

For the detailed description of how the application handles privacy and personal data, see the [Privacy Statement](./PRIVACY.md).

TunnelKeeper forwards traffic between the remote bind port and the local target through the system `ssh` process and does not store that traffic. Passwords are referenced by environment-variable name, read at connection time, and passed through `SSHPASS`; they are not written to the configuration file or logs. Connections use `StrictHostKeyChecking=accept-new`, so remote host keys are recorded by `ssh` in the user's `known_hosts` file on first use, and `forget_existing_host_key` removes the entry for the remote host before connecting.

| Data | Purpose | Storage | Retention | Optional |
|------|---------|---------|-----------|----------|
| SSH password | Authenticate to the remote SSH server | Held only in the named environment variable and `SSHPASS` for the `sshpass` process | Not stored by TunnelKeeper | Yes, when key authentication is used instead |
| Remote host key | Verify the remote SSH server on later connections | Recorded by `ssh` in `known_hosts` on first use | Until removed from `known_hosts`, or removed before each attempt when `forget_existing_host_key` is enabled | No |
| Tunnel traffic | Forward traffic to the local service | Transmitted through `ssh`; not stored by TunnelKeeper | Not retained by TunnelKeeper | No |
| Configuration | Describe the tunnels to run | The TOML file supplied with `--config` | Until the file is changed or removed by the user | No |

## 🛠️ Development

### Requirements

- A Rust toolchain supporting edition 2021, providing `cargo`
- The system OpenSSH client, for running the tunnels and for manual integration testing against a reachable SSH server

### Setup

```bash
git clone https://github.com/hmlendea/tunnelkeeper.git
cd tunnelkeeper
cargo build
```

### Build

```bash
cargo build --release
```

### Run

```bash
cp tunnelkeeper.example.toml tunnelkeeper.toml
./target/release/tunnelkeeper validate --config tunnelkeeper.toml
./target/release/tunnelkeeper --config tunnelkeeper.toml
```

Edit `tunnelkeeper.toml` before running it, since the example contains placeholder hosts.

### Test

```bash
cargo test
```

The unit tests cover configuration defaults and validation errors, forward-spec formatting, the exact `ssh` argument list, password handling through `SSHPASS`, backoff arithmetic, and CLI parsing. The supervisor loop is integration-tested manually against a reachable SSH server.

### Linting

```bash
cargo clippy --all-targets -- -D warnings
```

### Formatting

```bash
cargo fmt --check
```

### Release

Publishing a GitHub release triggers the release workflow, which builds the binary for Linux 64-bit, Linux ARM32, and Linux ARM64, and attaches each as `tunnelkeeper_<version>_<runtime>.tar.gz`, where `<version>` is the release tag with any leading `v` stripped and `<runtime>` is `linux-x64`, `linux-arm`, or `linux-arm64`.

### Dependencies

| Package | Version | Scope | Purpose |
|---------|---------|-------|---------|
| `serde` | `1` | Runtime | Deserialisation of the TOML configuration, with the `derive` feature |
| `toml` | `0.8` | Runtime | Parsing the TOML configuration file |

## ⚙️ GitHub Actions

| Workflow | Purpose | What it does |
|----------|---------|--------------|
| [ Rust ](https://github.com/hmlendea/tunnelkeeper/blob/master/.github/workflows/rust.yml) | Continuous integration build and test | Checks formatting with `cargo fmt --check`, lints with `cargo clippy --all-targets -- -D warnings`, builds the release binary, and runs the test suite on every push and pull request to `master` |
| [ Security ](https://github.com/hmlendea/tunnelkeeper/blob/master/.github/workflows/security.yml) | Dependency and CodeQL security scanning | Checks dependencies against the RustSec advisory database with `cargo audit`, builds the code, and runs CodeQL static analysis for Rust on every push, pull request, and weekly schedule, publishing results to the Security tab |
| [ GitHub Release ](https://github.com/hmlendea/tunnelkeeper/blob/master/.github/workflows/github-release.yml) | Release publishing | On a published release, cross-builds the binary for Linux 64-bit, Linux ARM32, and Linux ARM64 and attaches each as a versioned `.tar.gz` archive suffixed with `linux-x64`, `linux-arm`, or `linux-arm64` |

## 🗂️ Project Structure

TunnelKeeper is a single-binary Rust crate. `src/main.rs` handles CLI parsing, signal handling, per-command dispatch, and the reload loop; `src/config.rs` holds the TOML model, defaults resolution, and validation; `src/ssh.rs` constructs the `ssh` and `sshpass` invocations and handles secrets; `src/supervisor.rs` implements the per-tunnel reconnect loop, backoff, and child process lifecycle. [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) is the example service unit, and [`tunnelkeeper.example.toml`](tunnelkeeper.example.toml) is the commented example configuration.

### Directories

| Directory | Purpose |
|-----------|---------|
| `src/` | The TunnelKeeper binary: CLI, configuration, SSH invocation, and supervision |
| [`systemd/`](systemd/) | Example `systemd` unit for unattended operation |

## 🏗️ Architecture

TunnelKeeper implements one static binary in Rust using only `serde` and `toml`, shelling out to the system `ssh` (and `sshpass` for password tunnels). Configuration is data: every tunnel property comes from the TOML file, secrets stay out of the process table, an invalid configuration is rejected before any connection, and a valid tunnel that drops is retried with capped exponential backoff.

See the [Architecture Documentation](./ARCHITECTURE.md) for the system context, principal components, runtime processes, ownership boundaries, dependencies, constraints, and extension points.

## 🚢 Deployment

TunnelKeeper is designed to run unattended under a service manager, which then also restarts the supervisor itself after reboots or crashes. [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) shows the intended shape: `Restart=always` for the supervisor itself, `ExecReload` mapped to `SIGHUP`, and the password supplied through an `EnvironmentFile=` that lives outside the repository with mode `0600`. Adjust the paths and user in the unit, place the configuration at the configured path, then enable it with `systemctl enable --now tunnelkeeper`.

### Configuration and Secrets

Place the configuration at the path given to `--config` in the unit (by default `/etc/tunnelkeeper/tunnelkeeper.toml`) and keep it free of secrets; restrict its permissions. Put SSH passwords in an environment file outside the repository with `0600` permissions and reference it with `EnvironmentFile=`, or provide the variables through the service environment. Reloads use `systemctl reload tunnelkeeper`, which sends `SIGHUP`; an invalid new configuration leaves the running tunnels untouched.

### Observability

TunnelKeeper logs tunnel connections, disconnections, reconnect delays, reloads, and shutdowns to standard error. Under `systemd` these log lines are collected by the journal, readable with `journalctl -u tunnelkeeper`. The `validate` command reports configuration problems before deployment.

## 🩺 Troubleshooting

| Symptom | Probable Cause | Resolution |
|---------|----------------|------------|
| `environment variable ... is not set` for a tunnel | The variable named by `password_env` is not exported in the service environment | Export the variable, or supply it through `EnvironmentFile=` with `0600` permissions, then reload |
| Configuration reload is rejected and the old tunnels keep running | The reloaded file failed validation | Run `tunnelkeeper validate --config tunnelkeeper.toml`, fix every reported problem, and send `SIGHUP` again |
| A tunnel reconnects repeatedly without connecting | The remote bind failed, `ExitOnForwardFailure=yes` ended the attempt, or the remote server is unreachable | Check `remote_bind_host`, `remote_bind_port`, and the server's `GatewayPorts` setting, and verify the remote host and `remote_port` |
| Connection stops with a changed-host-key error | The remote host key changed, or its address was recycled to another machine | Verify the key out of band; only then set `forget_existing_host_key = true` for addresses that genuinely change machines |
| Unknown configuration key in validation output | A misspelled or unsupported key such as `remtoe_host` | Correct the key name; unknown keys are rejected rather than ignored |

## 🤝 Contributing

You are welcome to submit any suggestion, feedback, or modification to this project.

When doing so, please:
- Maintain cross-platform compatibility
- Preserve the existing public contract unless a breaking change is intentional
- Submit focused pull requests that conform to the existing code style
- Maintain your branch synchronised with `master`
- Revise the documentation when functionality changes
- Properly test all modifications, including edge cases and error conditions
- Include tests for additional or modified functionality
- Raise a new [issue](https://github.com/hmlendea/tunnelkeeper/issues) for problems or suggestions

See the [Contributing Guidelines](./CONTRIBUTING.md) for details on how to report issues, suggest enhancements, and submit changes.

## 📜 Code of Conduct

See the [Code of Conduct](./CODE_OF_CONDUCT.md) for the standards of conduct expected in all project spaces.

## 🔒 Security

TunnelKeeper passes passwords to `sshpass -e` through `SSHPASS` and never places them in process arguments, configuration files, or logs.

For information on reporting security vulnerabilities, see the [Security Policy](./SECURITY.md).

## 💬 Support

For support, please [open an issue](https://github.com/hmlendea/tunnelkeeper/issues).

## 💝 Project Engagement

Discovered a problem with TunnelKeeper or have a suggestion for it? [Open an issue](https://github.com/hmlendea/tunnelkeeper/issues)!

If you find this project useful, consider [funding it](https://hmlendea.go.ro/funding) or starring ⭐️ it on GitHub!

[![Donate](https://raw.githubusercontent.com/hmlendea/readme-assets/master/donate_generic.png)](https://hmlendea.go.ro/funding)

## 📄 License

This project is being distributed under the `GNU General Public License v3.0`.
See [LICENSE](./LICENSE) for additional information.

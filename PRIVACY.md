# Privacy and Personal Data

This document describes how TunnelKeeper handles personal data. It covers the supervisor's own conduct and the operator-controlled endpoints it connects to. TunnelKeeper is distributed as source code and is self-hosted, so the instance operator may have separate responsibilities described below.

**Information reviewed:** 2026-12-14

## 📑 Table of Contents

- [What This Document Covers](#what-this-document-covers)
- [Self-Hosted Deployments](#self-hosted-deployments)
- [Data We Handle](#data-we-handle)
  - [Data Provided to the Application](#data-provided-to-the-application)
  - [Data Generated or Collected by the Application](#data-generated-or-collected-by-the-application)
  - [Data Received from Integrations](#data-received-from-integrations)
- [Processing and Use](#processing-and-use)
- [Storage, Retention, and Deletion](#storage-retention-and-deletion)
- [External Processing and Integrations](#external-processing-and-integrations)
- [User Controls and Requests](#user-controls-and-requests)
- [International Transfers](#international-transfers)
- [Data Protection and Security](#data-protection-and-security)
- [Document Changes](#document-changes)
- [Contact](#contact)

## 🔎 What This Document Covers

This document describes how TunnelKeeper at https://github.com/hmlendea/tunnelkeeper manages personal data. It covers the application conduct and verified integrations described below. Where the software is self-hosted, the instance operator may have separate responsibilities described below.

## 🏠 Self-Hosted Deployments

This document covers both the project maintainers and self-hosted instance operators. TunnelKeeper is distributed as source code and runs as an unprivileged local process; it is not operated as a hosted service by the project.

The instance operator controls their instance's configuration, local storage, logs, backups, access controls, retention, and request handling. The project maintainers do not operate any hosted instance and do not receive data from deployments.

No data is sent from a running instance to project maintainers. There is no telemetry, update check, crash reporting, email, authentication, reverse-proxy, object-storage, or monitoring integration built into the application. TunnelKeeper only spawns the system `ssh` (and `sshpass` for password tunnels) against the endpoints named in the operator's own configuration.

## 📥 Data We Handle

### Data Provided to the Application

- **Tunnel configuration**: The TOML file names remote users and hosts, ports, bind and local addresses, authentication options, and reconnect parameters. Tunnel names, user names, and host names may be personal data when they identify a person or their infrastructure.
- **SSH password reference**: `password_env` provides only the name of an environment variable; the password value itself is supplied to the process environment by the operator and is not read from the configuration file.
- **Private key path**: `identity_file` provides the path to a private key; the key material stays where the operator placed it and is read by the system `ssh`, not by TunnelKeeper.
- **No registration or account**: TunnelKeeper has no accounts, sign-in, or personal profiles of its own.

### Data Generated or Collected by the Application

- **No personal data is generated or collected automatically.** TunnelKeeper does not implement analytics, telemetry, crash reporting, or update checks, and does not read or transmit the operator's data to any server of its own.
- **Operational logs**: TunnelKeeper writes tunnel connection, disconnection, reload, and shutdown messages to standard error. These lines include the tunnel name and the remote host and port, and never include a password value. Retention is controlled by whatever collects standard error, such as the service manager's journal.

### Data Received from Integrations

- **No personal data is received from integrations or third parties.** TunnelKeeper does not call any external service itself. All network interaction is performed by the `ssh` child process against the remote server the operator configured, and that interaction is limited to authentication and the forwarded tunnel traffic.

## 🧭 Processing and Use

The application processes the data described above for these verified functions:
- **Tunnel supervision** — Tunnel configuration: Resolves, validates, and applies the configured tunnels at startup and on each reload.
- **SSH invocation** — Tunnel name, remote user and host, remote port, forward specification, and authentication option: Builds the `ssh` argument list and starts one child process per tunnel.
- **Password provision** — Named password environment variable: Reads the value at connection time and passes it to `sshpass -e` through `SSHPASS`, never through process arguments or logs.
- **Host-key handling** — Remote host: Relies on `StrictHostKeyChecking=accept-new` so `ssh` records the host key on first use, and removes the entry beforehand only when the operator enables `forget_existing_host_key`.
- **Traffic forwarding** — Forwarded traffic: Leaves traffic to the `ssh` child process, which moves it between the remote bind port and the local target; TunnelKeeper does not inspect or store it.
- **Operational logging** — Tunnel name, remote host, remote port, lifetime, and reconnect delay: Reports connection state to standard error.

## 🗄️ Storage, Retention, and Deletion

- **No persistent store owned by TunnelKeeper**: The application creates no database, cache, or application-data files and keeps no state after it exits.
- **Configuration and secrets**: The TOML configuration file and any environment file holding a named password are stored by the operator, at a location and with permissions the operator chooses. Deleting them removes the operator's own data; the project controls neither.
- **Known host keys**: The system `ssh` records remote host keys in the operator's `known_hosts` file on first use and updates it when a host key changes. That file is owned by the operator; `forget_existing_host_key` removes a host's entry before each connection attempt.
- **Logs**: Any retained standard-error or journal output is controlled by the operator's service manager configuration. The project does not control log retention.
- **Backups**: The application creates no backups. Backups of configuration, environment files, and `known_hosts` are the operator's responsibility.

## 🔗 External Processing and Integrations

TunnelKeeper has no built-in external data transfer to project maintainers. The only external endpoints it contacts are chosen and configured by the operator:

| Service or integration | Purpose | Data involved | Configuration or documentation |
|-----------------------|---------|---------------|--------------------------------|
| Remote SSH server | Accepts the reverse-tunnel connection and authenticates the configured remote user | Remote user name, host name, authentication material (SSH password through `sshpass -e` or a private key), and forwarded traffic | Operator-configured through `remote_user`, `remote_host`, `remote_port`, `password_env`, and `identity_file`; see [README.md](README.md) |
| Local target service | Receives the traffic forwarded through the tunnel | Forwarded traffic | Operator-configured through `local_host` and `local_port`; see [README.md](README.md) |
| Service manager | Starts the process, reloads it on `SIGHUP`, restarts it on failure, and collects its log output | Tunnel configuration read from disk, named password variables passed as environment, and log lines written to standard error | Operator-configured; see [systemd/tunnelkeeper.service](systemd/tunnelkeeper.service) |

Because both endpoints are named by the operator, their location, provider, and trustworthiness are entirely the operator's choices.

## ⚙️ User Controls and Requests

The following documented controls or request procedures are available:
- **Choose key authentication:** Use `identity_file` instead of `password_env` to avoid supplying a password at all; see the Settings table in [README.md](README.md).
- **Restrict configuration and secret access:** Keep the TOML file free of secrets, restrict its permissions, and hold passwords in an environment file with `0600` permissions loaded through `EnvironmentFile=`; see [systemd/tunnelkeeper.service](systemd/tunnelkeeper.service).
- **Control host-key verification:** Leave `forget_existing_host_key` disabled to keep host keys pinned after first use, or enable it only for addresses that genuinely change machines.
- **Control logging:** Standard-error output is captured by the service manager; the operator configures journal retention and access.
- **No accounts:** There are no accounts, so there is no account data to access, correct, or delete; requests about an instance are handled by its operator.

## 🌍 International Transfers

TunnelKeeper performs no transfer of its own to project maintainers. Every connection originates from the operator's machine and terminates at the remote SSH server and local target service named in the operator's configuration, so the countries involved are determined by the operator's deployment and their choice of remote host. For a self-hosted deployment, the deployment location and the remote server location are controlled by the instance operator.

## 🛡️ Data Protection and Security

- **Secrets stay out of the process table:** A password is referenced only by environment-variable name and is passed to `sshpass -e` through `SSHPASS`; it is never placed in process arguments, the configuration file, log lines, or the output of `validate` and `show`.
- **Host-key pinning:** Connections use `StrictHostKeyChecking=accept-new`, so an unknown host key is recorded on first use and a changed key still stops the connection, unless the operator enables `forget_existing_host_key` for a recycled address.
- **Validation before connecting:** The configuration is resolved and validated before any connection is attempted, and unknown keys are rejected, so a typo fails safely instead of starting a misconfigured tunnel.
- **Hardened example unit:** The documented deployment runs with `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=read-only`, and `PrivateTmp`, with a dedicated unprivileged user; see [systemd/tunnelkeeper.service](systemd/tunnelkeeper.service).
- **Operator responsibilities** include keeping the binary and the system `ssh`/`sshpass` updated, protecting secrets and configuration permissions, controlling network exposure and access, and protecting and retaining log output. No absolute security is promised.

The original maintainers are not responsible for changes, modifications, or privacy issues introduced by downstream forks.

## 🔄 Document Changes

Update this document when application data processes, storage, integrations, or deployment responsibilities change. The current version is published at https://github.com/hmlendea/tunnelkeeper/blob/master/PRIVACY.md.

## 📬 Contact

For questions about application data handling, contact the project maintainers. For a self-hosted instance, contact the instance operator, unless the project explicitly manages the request. Include the TunnelKeeper version, the configuration shape without secret values, and the observed conduct; do not send passwords, access tokens, or other secrets.

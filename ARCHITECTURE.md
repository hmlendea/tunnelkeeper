# TunnelKeeper Architecture

This document describes the current architecture of TunnelKeeper: a single-binary Rust supervisor that keeps SSH reverse tunnels alive from one TOML configuration file. It covers the system boundary, internal components, runtime processes, data and configuration ownership, external integrations, deployment, and verification. It describes the implemented system only; proposed changes are recorded, when present, under Evolution and Migration.

## 📑 Table of Contents

- [Purpose](#purpose)
- [System Context](#system-context)
- [Architectural Style](#architectural-style)
- [Runtime Process](#runtime-process)
- [Components](#components)
- [Data Architecture](#data-architecture)
- [Interfaces and Integrations](#interfaces-and-integrations)
- [Key Processes](#key-processes)
  - [Configuration Reload](#configuration-reload)
- [Cross-Cutting Concerns](#cross-cutting-concerns)
  - [Security and Privacy](#security-and-privacy)
  - [Error Handling](#error-handling)
  - [Observability](#observability)
  - [Configuration](#configuration)
  - [Concurrency and Resource Use](#concurrency-and-resource-use)
- [Dependency Direction and Rules](#dependency-direction-and-rules)
- [External Dependencies](#external-dependencies)
- [Deployment and Operations](#deployment-and-operations)
- [Compatibility Contracts](#compatibility-contracts)
- [Testing and Verification](#testing-and-verification)
- [Design Constraints](#design-constraints)
- [Extension Points](#extension-points)
  - [Adding a Tunnel](#adding-a-tunnel)
- [Architecture Decisions](#architecture-decisions)
- [Source Map](#source-map)
- [Related Documentation](#related-documentation)

## 🎯 Purpose

TunnelKeeper's principal responsibility is keeping persistent SSH reverse tunnels alive: every tunnel is described in a single TOML configuration file, and each runs under its own reconnect loop with exponential backoff, so a one-purpose bash script becomes one data entry instead of a script to maintain. The architectural scope is the supervisor process in [`src/main.rs`](src/main.rs) and its modules, the configuration model, the construction of `ssh` invocations, the per-tunnel reconnect loops, and the example deployment under [`systemd/`](systemd/). The intended audience is maintainers and contributors evaluating the impact of a change. Recording these boundaries matters because the supervisor delegates the SSH protocol to external processes: ownership, secret handling, and failure semantics live at those process boundaries, and a change that ignores them can silently break a tunnel that appears connected.

## 🌐 System Context

TunnelKeeper is one process boundary. An operator supplies a TOML configuration file and, for password tunnels, named environment variables; a service manager may start and reload the process. TunnelKeeper resolves and validates the configuration, then supervises one child process per tunnel: either the system `ssh` binary directly or an `sshpass -e` wrapper around it. Each child opens a reverse-tunnel connection to a remote SSH server, which binds a port that forwards traffic back to a local target. TunnelKeeper itself persists no application state; `ssh` records remote host keys in the user's `known_hosts` file on first use, and the only other persistent artefact is the operator's configuration and environment files. Log lines on standard error are the principal operator-visible output, collected by the service manager when running unattended.

```mermaid
flowchart LR
    Operator[Operator] -->|TOML configuration| TK[TunnelKeeper]
    Operator -->|Named password<br/>environment variables| TK
    SM[Service manager] -->|Start, SIGHUP reload,<br/>SIGTERM| TK
    TK -->|ssh / sshpass -e child process| SSH[System OpenSSH client]
    SSH -->|Reverse tunnel| Remote[Remote SSH server]
    Remote -->|Forwarded traffic| Local[Local target service]
    SSH -->|Host key on<br/>first use| KH[(known_hosts)]
```

The principal external boundaries are:
- **Operator configuration:** The TOML file and named environment variables; owned by the operator, read by TunnelKeeper at startup and on every reload.
- **Service manager:** Starts, reloads (`SIGHUP`), and stops the supervisor; owned by the deployment (`systemd` unit in [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service)).
- **System OpenSSH client:** Executes each tunnel attempt; owned by the operating system, invoked by [`src/ssh.rs`](src/ssh.rs) through [`src/supervisor.rs`](src/supervisor.rs).
- **Remote SSH server:** Accepts the connection and binds the forwarded port; owned by the remote party, reached only through the `ssh` child.
- **Local target service:** Receives forwarded traffic on the local host and port; owned by the local machine, never contacted by TunnelKeeper directly.

## 🏗️ Architectural Style

TunnelKeeper is a single-binary, configuration-driven supervisor with a process-per-tunnel runtime. `src/main.rs` is the composition root: it parses the command, resolves the configuration path, installs signal handlers, loads and validates the tunnels, and either exits (`validate`, `show`) or spawns one thread per tunnel. `src/config.rs` owns the data boundary: it deserialises the TOML model, resolves defaults, and reports every validation problem at once before anything connects. `src/ssh.rs` is the only adapter that constructs external process invocations, so the exact `ssh` option semantics inherited from the original bash script have one owner. `src/supervisor.rs` owns the reconnect loops and child-process lifecycles. The style is deliberately anti-framework: there is no SSH protocol implementation, no plugin system, and no persistence layer; availability comes from one principle — a valid tunnel that drops is retried forever with capped exponential backoff, while an invalid configuration never starts.

```mermaid
flowchart TD
    Main[src/main.rs<br/>CLI, signals, reload loop] --> Config[src/config.rs<br/>TOML model and validation]
    Main --> Supervisor[src/supervisor.rs<br/>Reconnect loops]
    Supervisor --> Ssh[src/ssh.rs<br/>ssh / sshpass construction]
    Config --> Resolved[ResolvedTunnel]
    Supervisor --> Resolved
    Ssh --> Resolved
    Ssh -->|SpawnSpec| Child[ssh / sshpass<br/>child process]
```

The principal architecture boundaries are:
- **Composition (`src/main.rs`):** CLI parsing (`run` / `validate` / `show`), signal handling, thread supervision, and the reload loop; depends on every other module, is depended on by none.
- **Configuration (`src/config.rs`):** TOML model for `[defaults]` and `[[tunnels]]`, defaults resolution, and validation; depends only on `serde` and `toml`, exposes `ResolvedTunnel`.
- **Invocation (`src/ssh.rs`):** Construction of the `ssh` argument list and the optional `sshpass -e` wrapper, and resolution of password environment variables; depends on `ResolvedTunnel`, exposes `SpawnSpec`.
- **Supervision (`src/supervisor.rs`):** The per-tunnel reconnect loop, process-group management, backoff, and graceful child termination; depends on `src/ssh.rs`, owns all child processes.

## 🔄 Runtime Process

Startup parses the command and resolves the configuration path (`--config`, then `TUNNELKEEPER_CONFIG`, then `./tunnelkeeper.toml`). The configuration is loaded, resolved, and validated; on any error the process reports every problem and exits before connecting. For `run`, signal handlers are installed (`SIGINT`/`SIGTERM` request a stop, `SIGHUP` requests a reload), one thread is spawned per resolved tunnel, and the main thread polls the stop and reload flags until shutdown. Each tunnel thread loops until the shared stop flag is raised: it builds a spawn specification, starts the child in its own session, waits for it to exit, resets the backoff if the connection survived `stable_after_seconds`, sleeps the current backoff delay with jitter, and repeats.

```mermaid
sequenceDiagram
    participant Op as Operator
    participant Main as main thread
    participant Cfg as config::load_and_resolve
    participant Thr as Tunnel thread
    participant Child as ssh child
    Op->>Main: Start with command and config path
    Main->>Cfg: Load and validate
    alt Invalid configuration
        Cfg-->>Main: Errors (all problems at once)
        Main-->>Op: Report and exit
    else Valid configuration
        Main->>Thr: Spawn one thread per tunnel
        loop Until stop requested
            Thr->>Child: Spawn in own session (setsid)
            Child-->>Thr: Exit (status, lifetime)
            Thr->>Thr: Reset backoff if stable, else backoff with jitter
        end
        Main-->>Op: SIGINT/SIGTERM: stop threads, exit
    end
```

The principal runtime sequence is:
1. Resolve the configuration path and parse the command (`run`, `validate`, or `show`).
2. Load, resolve, and validate the TOML configuration; exit before connecting if invalid.
3. Spawn one supervisor thread per tunnel and poll the stop and reload flags.
4. Per tunnel: spawn `ssh` (through `sshpass -e` for password tunnels), wait for exit, apply backoff with jitter, and repeat until stopped.
5. On `SIGHUP`, re-validate the configuration and restart the tunnels only if it is valid; on `SIGINT`/`SIGTERM`, terminate every child process group and exit.

## 🧩 Components

| Component | Responsibility | Principal Dependencies | Lifetime or Ownership |
|-----------|----------------|------------------------|-----------------------|
| `src/main.rs` | CLI parsing, configuration-path resolution, signal handlers, composition root, reload loop, and thread supervision | `src/config.rs`, `src/supervisor.rs`, `src/ssh.rs` for `show` output | Process lifetime; owns the tunnel threads |
| `src/config.rs` | TOML model (`Config`, `Defaults`, `Tunnel`), defaults resolution into `ResolvedTunnel`, and validation of every tunnel | `serde`, `toml`, standard library | Stateless; produces a resolved tunnel set per load |
| `src/ssh.rs` | Construction of the `ssh` argument list and the optional `sshpass -e` wrapper; resolution of the password environment variable into `SSHPASS` | `ResolvedTunnel` from `src/config.rs` | Stateless; produces a `SpawnSpec` per attempt |
| `src/supervisor.rs` | Per-tunnel reconnect loop: `ssh-keygen -R` when configured, child spawning in its own session, polling, exponential backoff with jitter, and graceful process-group termination | `src/ssh.rs`, `ResolvedTunnel` | One owned thread and one owned child process per tunnel, for the process lifetime |

## 💾 Data Architecture

TunnelKeeper's data architecture is deliberately thin: the configuration file is the only input store, the resolved tunnel set is the only derived representation, and no application state is persisted. The TOML file is deserialised into `Config` (`[defaults]` plus `[[tunnels]]`) with unknown keys rejected, so a typo such as `remtoe_host` fails validation instead of being silently ignored. `Config::resolve` merges tunnel values over `[defaults]` values over built-in defaults, validates every tunnel (required fields, unique names, port ranges, backoff bounds), and either returns `Vec<ResolvedTunnel>` or one error listing every problem. Each resolved tunnel is cloned into its own supervisor thread and treated as immutable for the life of that generation. Secrets are never part of the configuration representation: `password_env` stores only the name of an environment variable, and the value is read at spawn time in `src/ssh.rs` and handed to the child as `SSHPASS`. The remaining data flow is traffic: forwarded bytes pass through the `ssh` child between the remote bind port and the local target and are never seen or stored by TunnelKeeper. Host-key state lives outside the process, in the `ssh` client's `known_hosts` file, and is mutated only by `ssh` on first use or by an explicit `ssh-keygen -R` when `forget_existing_host_key` is enabled. There are no caches, migrations, or consistency mechanisms because there is no shared mutable state beyond the two atomic flags in `src/main.rs`.

```mermaid
flowchart LR
    File[(tunnelkeeper.toml)] -->|Deserialize, deny unknown keys| Model[Config]
    Model -->|Resolve defaults<br/>and validate| Resolved[Vec of ResolvedTunnel]
    Resolved -->|Clone per tunnel| Thread[Tunnel thread]
    Env[Named password<br/>environment variables] -->|Read at spawn time| Spec[SpawnSpec + SSHPASS]
    Thread --> Spec
    Spec -->|ssh -R forward| Traffic[Forwarded traffic<br/>through ssh child]
    SSHK[Known host check] -->|accept-new| KH[(known_hosts)]
```

| Data or Store | Owner | Representation and Storage | Lifecycle or Consistency |
|---------------|-------|----------------------------|--------------------------|
| Configuration file | Operator; parsed by `src/config.rs` | TOML on disk at the resolved path (`--config`, `TUNNELKEEPER_CONFIG`, or `./tunnelkeeper.toml`) | Read at startup and on every `SIGHUP` reload; replaced only by a fully valid new generation |
| `Config` model | `src/config.rs` | `serde`-deserialised `[defaults]` and `[[tunnels]]` entries, unknown keys rejected | Transient per load; discarded after resolution |
| `ResolvedTunnel` set | `src/config.rs`, consumed by `src/supervisor.rs` | Immutable struct per tunnel with defaults merged and `~/` in `identity_file` expanded | One generation at a time; cloned into each tunnel thread |
| Password value | Environment of the supervisor process | Read by name at spawn time; passed to the child only as `SSHPASS`, never in `argv` or logs | Held for the child process lifetime; never stored by TunnelKeeper |
| Remote host key | System `ssh` client | Entry in the user's `known_hosts` file, recorded on first use | Persists until removed; removed before each attempt only when `forget_existing_host_key` is enabled |
| Tunnel traffic | System `ssh` child | Bytes forwarded between the remote bind port and the local target | Transient; not seen, buffered, or stored by TunnelKeeper |

## 🔌 Interfaces and Integrations

| Interface or Integration | Direction | Contract | Owner | Failure Semantics |
|--------------------------|-----------|----------|-------|-------------------|
| Command line | Inbound | `tunnelkeeper [run\|validate\|show] [--config PATH]`, plus `--help`/`--version`; `--config=PATH` also accepted (`src/main.rs`) | `src/main.rs` | Unknown or incomplete arguments print usage and exit with code 2 |
| Configuration file | Inbound | TOML `[defaults]` and `[[tunnels]]` tables, unknown keys rejected (`src/config.rs`) | `src/config.rs` | Any problem is reported at once and the process exits before connecting; a failed reload keeps the previous tunnels |
| Signals | Inbound | `SIGINT`/`SIGTERM` stop gracefully; `SIGHUP` reloads (`src/main.rs`) | `src/main.rs` | Stop flags are honoured by every tunnel thread; children are terminated by process group |
| System `ssh` | Outbound | `ssh -N -T` with `ExitOnForwardFailure=yes`, `ServerAliveInterval`/`ServerAliveCountMax`, `StrictHostKeyChecking=accept-new`, `TCPKeepAlive=yes`, `-p`, `-R`, optional `-i` (`src/ssh.rs`) | `src/supervisor.rs` spawns, `src/ssh.rs` constructs | Child exit or failed remote bind ends the attempt; the supervisor backs off and retries |
| `sshpass -e` | Outbound | Wrapper used only when `password_env` is set; password supplied through `SSHPASS` (`src/ssh.rs`) | `src/ssh.rs` | Missing named variable is an error without leaking the value; the attempt is retried after backoff |
| `ssh-keygen -R` | Outbound | Removes the `known_hosts` entry for the remote host before an attempt when `forget_existing_host_key` is enabled (`src/supervisor.rs`) | `src/supervisor.rs` | Failure is logged as a warning and the attempt proceeds |
| `systemd` service | Bidirectional | Example unit in [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service): `ExecStart`, `ExecReload` as `SIGHUP`, `Restart=always`, `EnvironmentFile=` for secrets | Deployment | The service manager restarts the supervisor itself; reloads that fail validation leave running tunnels untouched |

## 🔀 Key Processes

### Configuration Reload

```mermaid
sequenceDiagram
    participant SM as Service manager
    participant Main as main thread
    participant Cfg as config::load_and_resolve
    participant Thr as Tunnel threads
    SM->>Main: SIGHUP (ExecReload) or kill -HUP
    Main->>Cfg: Reload configuration file
    alt New configuration invalid
        Cfg-->>Main: Errors
        Main-->>SM: Log reload failure, keep previous generation
    else New configuration valid
        Cfg-->>Main: Resolved tunnels
        Main->>Thr: Signal stop and join
        Thr-->>Main: Children terminated by process group
        Main->>Thr: Spawn new generation
    end
```

Reloads never replace a working set of tunnels with a broken one. On `SIGHUP` the main thread (the composition root in [`src/main.rs`](src/main.rs)) re-reads the file through `load_and_resolve` in [`src/config.rs`](src/config.rs) and validates it fully before anything is stopped. If validation fails, the error is logged and the running generation continues unchanged. If it is valid, the shared stop flag for the old generation is raised, every tunnel thread is joined — each terminating its `ssh`/`sshpass` process group with a 5-second grace period before `SIGKILL`, as implemented in [`src/supervisor.rs`](src/supervisor.rs) — and a new generation of threads is spawned from the reloaded configuration. Restarting is all-or-nothing: there is no per-tunnel diffing, so unchanged tunnels also reconnect.

## 🧵 Cross-Cutting Concerns

### Security and Privacy

The trust boundary is the child-process boundary: TunnelKeeper never speaks SSH itself, so authentication, host-key verification, and forwarding are enforced by the system `ssh`. A password referenced by `password_env` is read from the named environment variable at connection time in [`src/ssh.rs`](src/ssh.rs) and handed to `sshpass -e` through `SSHPASS`; it never appears in `argv`, the configuration file, log lines, or `validate`/`show` output, and `show` redacts it by construction because [`src/ssh.rs`](src/ssh.rs) builds its display from tunnel data, not from the secret. Host keys are pinned by default with `StrictHostKeyChecking=accept-new`: an unknown key is recorded on first use and a changed key still stops the connection. `forget_existing_host_key` deliberately removes the `known_hosts` entry before every attempt in [`src/supervisor.rs`](src/supervisor.rs) and re-opens first-use trust; it exists only for addresses recycled between machines. Configuration is validated before any connection, unknown keys are rejected, and under `systemd` the example unit runs hardened (`NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp`) with secrets supplied through an `EnvironmentFile=` outside the repository. Tunnel traffic is not inspected or stored by TunnelKeeper.

### Error Handling

Failures are owned where they originate and translated at the process boundary. Configuration errors originate in [`src/config.rs`](src/config.rs), which collects every problem and returns one error; at startup this terminates the process before connecting (exit code 1), and on reload it is logged while the previous generation keeps running. A missing password variable originates in [`src/ssh.rs`](src/ssh.rs) `spawn_spec` and is reported without the value; the supervisor logs it and retries after backoff, so a transiently unset variable does not kill the tunnel permanently. Child spawn and wait failures originate in [`src/supervisor.rs`](src/supervisor.rs); they are logged with the tunnel name and retried with the same capped, jittered backoff. A failed remote bind never leaves a silently dead tunnel because `ssh` is invoked with `ExitOnForwardFailure=yes`, so the attempt ends and the loop retries. Normal child exit after a stable connection resets the backoff to `initial_backoff_seconds`; otherwise the delay doubles up to `max_backoff_seconds`. Shutdown failures are contained by escalation: each child tree receives `SIGTERM`, then `SIGKILL` after the 5-second grace period. Nothing is swallowed silently except the best-effort result of `ssh-keygen -R`, which is logged as a warning.

### Observability

The only emitted signal is log output on standard error, owned by `src/main.rs` and `src/supervisor.rs` and destined for the terminal or, under `systemd`, the journal (`journalctl -u tunnelkeeper`). Lines are prefixed with the tunnel name where applicable and report connections (program, remote host and port, forward specification), disconnections with lifetime and reconnect delay, reload outcomes, and shutdown. There are no metrics, traces, health endpoints, or audit events, and no correlation identifiers beyond the tunnel name; a changed host key or failed bind is visible only as the child process's own output on the inherited standard error. Secrets are excluded from log lines by construction. The `validate` command is the pre-deployment diagnostic: it reports the resolved tunnels or every configuration problem without connecting.

### Configuration

| Configuration Area | Source | Responsibility | Supersede or Secret Policy |
|--------------------|--------|----------------|---------------------------|
| Command selection and path | Command line, then `TUNNELKEEPER_CONFIG`, then `./tunnelkeeper.toml` (`src/main.rs`) | Chooses `run`/`validate`/`show` and the configuration file to load | `--config` supersedes the environment variable, which supersedes the default path |
| Tunnel definitions | TOML `[[tunnels]]` entries (`src/config.rs`) | Remote user and host, bind and local ports and hosts, `password_env`, `identity_file`, `forget_existing_host_key` | Tunnel values supersede `[defaults]` values |
| Shared defaults | TOML `[defaults]` table (`src/config.rs`) | `remote_port`, `local_host`, `remote_bind_host`, keepalives, backoff bounds, `stable_after_seconds`, `ssh_binary` | Built-in defaults apply when neither tunnel nor `[defaults]` supplies a value |
| SSH invocation | Constructed in `src/ssh.rs` from the resolved tunnel | `ssh` options, `-R` forward specification, optional `-i`, optional `sshpass -e` wrapper | Password values come only from the named environment variable, never from the file |
| Service environment | `systemd` unit `EnvironmentFile=` ([`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service)) | Supplies the named password variables to the supervisor process | Secret source; lives outside the repository with `0600` permissions |

### Concurrency and Resource Use

Concurrency is one thread per tunnel plus the main polling thread; there is no thread pool and no shared mutable tunnel state. Each tunnel thread owns a cloned, immutable `ResolvedTunnel` and at most one child process at a time, started in its own session (`setsid`) so the whole `sshpass`/`ssh` tree can be signalled as one process group. Shared state is limited to two atomic booleans in `src/main.rs` (stop requested, reload requested) and one `Arc<AtomicBool>` stop flag per generation; signal handlers only set flags, and the main thread acts on them, which keeps signal handling async-signal-safe in practice. Resource use is bounded by the number of configured tunnels times one child process each, plus the polling cadence (100 ms thread poll, 50 ms sleep slices) — there is no backpressure problem because tunnels are long-lived connections, not a work queue. Jitter of up to 250 ms spreads reconnects so several tunnels do not retry in lockstep after an outage. Shutdown is bounded: `SIGTERM` to each process group, then `SIGKILL` after a 5-second grace period, and the main thread joins every thread before exiting or starting the next generation.

## 🧭 Dependency Direction and Rules

The composition root depends inward and downward only: `src/main.rs` depends on `src/config.rs`, `src/ssh.rs`, and `src/supervisor.rs`; `src/supervisor.rs` depends on `src/ssh.rs` and on `ResolvedTunnel`; `src/ssh.rs` depends on `ResolvedTunnel`; `src/config.rs` depends on nothing internal. `ResolvedTunnel` in [`src/config.rs`](src/config.rs) is the stable contract that protects the boundaries: configuration resolution happens once, before any thread or child exists, and the supervisor and invocation layers consume fully-resolved values instead of re-reading defaults or the file. External dependencies enter only at owned adapters: `serde`/`toml` at configuration parsing, and external processes at child spawning in [`src/supervisor.rs`](src/supervisor.rs).

```mermaid
flowchart TD
    Main[src/main.rs] --> Config[src/config.rs]
    Main --> Supervisor[src/supervisor.rs]
    Main --> Ssh[src/ssh.rs]
    Supervisor --> Ssh
    Supervisor --> Resolved[ResolvedTunnel]
    Ssh --> Resolved
    Config --> Resolved
```

The principal dependency rules are:
- `src/config.rs` must not depend on any other internal module; it owns the data contract (`ResolvedTunnel`) that every other module consumes.
- `src/ssh.rs` constructs invocations from a `ResolvedTunnel` and must not spawn processes, read the configuration file, or manage retries.
- `src/supervisor.rs` owns spawning, polling, termination, and backoff; it must not construct `ssh` arguments or parse configuration.
- `src/main.rs` is the only place that combines modules, installs signal handlers, and owns thread lifecycles; other modules must not install handlers or spawn tunnel threads.
- No module may place a password value in process arguments, logs, or displayed output; secrets cross the boundary only as the named variable's value in `SSHPASS`.
- The supervisor must not implement SSH itself; protocol behaviour stays with the system `ssh` binary.

## 📦 External Dependencies

| Dependency | Responsibility | Integration Boundary | Architectural Consequence |
|------------|----------------|----------------------|---------------------------|
| `serde` (with `derive`) | Deserialise the TOML configuration model | [`src/config.rs`](src/config.rs) | Configuration shape is a compile-time model; unknown keys are rejected via `deny_unknown_fields` instead of being ignored |
| `toml` 0.8 | Parse the configuration file | [`src/config.rs`](src/config.rs) `load_and_resolve` | All tunnel properties are data; adding a tunnel never requires code changes |
| System OpenSSH client (`ssh`) | Establish and hold each reverse tunnel, enforce host-key checking and keepalive semantics | Spawned by [`src/supervisor.rs`](src/supervisor.rs) from a `SpawnSpec` built in [`src/ssh.rs`](src/ssh.rs) | No SSH protocol code is maintained here; option semantics match the original script exactly, at the cost of requiring `ssh` on the system |
| `sshpass` | Supply a password from `SSHPASS` to `ssh` without exposing it in `argv` | Optional wrapper constructed in [`src/ssh.rs`](src/ssh.rs), only for `password_env` tunnels | Required only for password-authenticated tunnels; key-authenticated tunnels invoke `ssh` directly |
| `ssh-keygen` | Remove a `known_hosts` entry before an attempt when `forget_existing_host_key` is enabled | [`src/supervisor.rs`](src/supervisor.rs) `forget_host_key` | Deliberately weakens first-use host-key trust for recycled addresses; failure is a warning, not an abort |
| `systemd` | Run the supervisor unattended, restart it after crashes, and map reload to `SIGHUP` | Example unit in [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) | Deployment concern only; the binary itself has no service-manager dependency |

## 🚀 Deployment and Operations

The deployment topology is one supervisor process per machine, running unattended under a service manager, with one `ssh` child process per tunnel. The deployment unit is the single static binary (installed from `target/release/tunnelkeeper`); it needs no runtime files beyond the system `ssh` (and `sshpass` for password tunnels) and `ssh-keygen` when host-key forgetting is enabled. Persistent state is external: the TOML configuration, the environment file holding named passwords (mode `0600`, outside the repository), and the `ssh` client's `known_hosts`. The example unit in [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) sets `Restart=always` so the supervisor itself is restarted after reboots or crashes, `ExecReload` to send `SIGHUP`, and hardening options (`NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp`, `ReadWritePaths=/run`), with a dedicated unprivileged user left for the operator to create or change. Scaling is horizontal by configuration only: tunnels are added as `[[tunnels]]` entries, each costing one thread and one child process, with no clustering or coordination between supervisor instances. Startup responsibility is fail-fast validation before connecting; shutdown responsibility is graceful process-group termination with a 5-second grace period. Operator-visible output is standard-error logging, collected by the journal under `systemd`.

| Concern | Current Design | Architectural Consequence |
|---------|----------------|---------------------------|
| Process topology | One supervisor process; one thread and one `ssh` child per tunnel | Capacity is bounded by tunnel count; each tunnel fails and retries independently |
| Persistent state | Configuration file, environment file, and `known_hosts` only; no internal store | Backup and recovery are file operations; a lost `known_hosts` re-triggers first-use trust |
| Availability | Supervisor retries each tunnel forever with capped exponential backoff; `systemd` restarts the supervisor (`Restart=always`) | Availability is layered: child retry inside the process, service restart outside it |
| Reload | `SIGHUP` re-validates, then restarts the whole tunnel generation; invalid files keep the old generation | No per-tunnel diffing; unchanged tunnels also reconnect on reload |
| Secret provisioning | Named environment variables via `EnvironmentFile=` with `0600` permissions | Secrets never enter the repository, the configuration file, or process arguments |
| Resource limits | One child process per tunnel; 100 ms polling; 5-second termination grace | Operators must size the host for the tunnel count; shutdown is bounded in time |

## 🛡️ Compatibility Contracts

| Contract | Owner | Invariant | Verification | Change Policy |
|----------|-------|-----------|--------------|---------------|
| `ssh` argument list | [`src/ssh.rs`](src/ssh.rs) | `-N -T`, `ExitOnForwardFailure=yes`, `ServerAliveInterval`/`ServerAliveCountMax`, `StrictHostKeyChecking=accept-new`, `TCPKeepAlive=yes`, `-p`, `-R` forward specification, optional `-i`, `user@host` destination — matching the original bash script | Unit test `ssh_args_match_the_original_script` in [`src/ssh.rs`](src/ssh.rs) | Changing the option set silently changes tunnel behaviour; amend the test and the `ssh` documentation together |
| Forward specification | [`src/config.rs`](src/config.rs) `forward_spec` | `bind_host:bind_port:local_host:local_port`, or `bind_port:local_host:local_port` when the bind host is empty | Unit tests in [`src/config.rs`](src/config.rs) | Stable `ssh -R` syntax; the empty-bind-host form lets the server decide |
| TOML configuration shape | [`src/config.rs`](src/config.rs) | `[defaults]` and `[[tunnels]]` keys as documented in README; unknown keys rejected | Unit tests in [`src/config.rs`](src/config.rs) and `validate` against [`tunnelkeeper.example.toml`](tunnelkeeper.example.toml) | Renaming a key breaks existing configuration files and must be treated as breaking |
| CLI and signals | [`src/main.rs`](src/main.rs) | `run` (default), `validate`, `show`, `--config`; `SIGINT`/`SIGTERM` stop, `SIGHUP` reloads | Unit tests in [`src/main.rs`](src/main.rs) | The `systemd` unit's `ExecReload` depends on `SIGHUP`; changing signal meaning breaks reload |
| Secret handling | [`src/ssh.rs`](src/ssh.rs) | Password only via `SSHPASS` to `sshpass -e`; never in `argv`, logs, or `show` output | Unit tests `password_uses_sshpass_env_and_never_enters_args` and `missing_password_variable_is_an_error_without_leaking` | Any change that surfaces the value in arguments or output is a security regression |
| Backoff arithmetic | [`src/supervisor.rs`](src/supervisor.rs) `next_delay` | Delay doubles per failed attempt, capped at `max_backoff_seconds`; jitter is added only to the sleep duration | Unit tests in [`src/supervisor.rs`](src/supervisor.rs) operate on the pure `next_delay` function | The pure function is the tested contract; jitter remains intentionally untested |

## ✅ Testing and Verification

Verification is unit-level: 19 tests across the four modules cover configuration defaults and validation errors (including duplicate names, zero ports, missing fields reported together, and backwards backoff bounds), forward-spec and known-host-spec formatting, the exact `ssh` argument list, password handling through `SSHPASS` (including that the value never enters `argv` and that a missing variable errors without leaking), backoff arithmetic, and CLI parsing. The architecture boundaries each test protects are the compatibility contracts above: the TOML shape and its defaults, the `ssh` invocation semantics inherited from the original script, secret containment, and the reload signal contract. The material coverage gap is the supervisor loop itself: spawning, polling, process-group termination, and reload generations are integration-tested only manually against a reachable SSH server, and the jitter in [`src/supervisor.rs`](src/supervisor.rs) is intentionally not asserted because only the sleep duration is randomised. The example configuration is verified by running `validate` against it, as in the Development section of [`README.md`](README.md).

Execute the principal automated verification with:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## ⚠️ Design Constraints

- **External `ssh` dependency:** TunnelKeeper shells out to the system `ssh` (and `sshpass` for password tunnels) instead of implementing SSH, so no SSH protocol code is maintained here and the original script's option semantics are preserved exactly — at the cost of requiring those binaries on the system.
- **Unix-only process and signal model:** Signal handling (`SIGHUP`, `SIGINT`, `SIGTERM`), `setsid` session creation, and process-group signalling are Unix mechanisms; native Windows operation is unsupported.
- **Retry forever:** A valid tunnel that drops is retried indefinitely with capped exponential backoff, because availability is the entire purpose of the tool — this deliberately excludes giving up, alerting, or dead-letter handling.
- **Host-key trade-off:** `StrictHostKeyChecking=accept-new` pins host keys after first use, while `forget_existing_host_key` removes the entry before every attempt for recycled addresses and re-opens first-use trust; there is no middle ground such as key fingerprints in configuration.
- **All-or-nothing reload:** A reload restarts the whole tunnel generation; there is no per-tunnel diffing or partial update, so unchanged tunnels reconnect on every reload.
- **No persistence or observability beyond logs:** There is no internal store, metrics, tracing, or health endpoint; operators rely on standard-error logs and the service manager.

## 🔧 Extension Points

### Adding a Tunnel

1. Add a `[[tunnels]]` entry to the TOML configuration file, setting the required `name`, `remote_user`, `remote_host`, `remote_bind_port`, and `local_port`, plus any tunnel-level overrides or `[defaults]` values.
2. Validate the file with `tunnelkeeper validate --config tunnelkeeper.toml`, then reload the running process with `SIGHUP` (for example `systemctl reload tunnelkeeper`).

Adding a tunnel is a configuration change only; the code never changes. The new entry must keep tunnel names unique, keep ports within 1–65535, and reference secrets only by environment-variable name through `password_env` — never by value. A dedicated unprivileged service user, the configuration path, and the `EnvironmentFile=` location remain operator responsibilities in the deployment unit.

## 📝 Architecture Decisions

| Decision | Rationale | Consequence | Record |
|----------|-----------|-------------|--------|
| One static Rust binary shelling out to the system `ssh`, using only `serde` and `toml` | No SSH protocol implementation needs to be maintained, and the original script's options keep their semantics | Requires `ssh` (and `sshpass` for password tunnels) on the system; process boundaries own protocol behaviour | Documented here |
| Configuration is data: every tunnel property comes from the TOML file | Adding a tunnel becomes adding a `[[tunnels]]` entry instead of maintaining scripts | Operators own configuration correctness; unknown keys are rejected so typos fail validation | Documented here |
| Secrets referenced by environment-variable name and passed via `SSHPASS` to `sshpass -e` | Passwords must never appear in process arguments, configuration files, or logs | Password tunnels depend on `sshpass`; key tunnels use `identity_file` instead | Documented here |
| Fail fast on invalid configuration, then retry valid tunnels forever with capped exponential backoff and jitter | Availability is the entire purpose of the tool; an invalid file should never start half-connected tunnels | No give-up, alerting, or dead-letter path exists | Documented here |
| Host keys pinned with `StrictHostKeyChecking=accept-new`, with opt-in `forget_existing_host_key` for recycled addresses | First-use trust with change detection is the right default; some addresses genuinely change machines | The opt-in deliberately weakens verification for the listed host | Documented here |
| Reload validates fully before stopping the old generation, then restarts all tunnels | A broken edit must never drop working tunnels | Unchanged tunnels also reconnect on reload; no per-tunnel diffing | Documented here |
| Each child in its own session, terminated as a process group (`SIGTERM`, then `SIGKILL` after 5 seconds) | The `sshpass`/`ssh` tree must not outlive the supervisor or leak on shutdown | Unix-only lifecycle mechanism (`setsid`, process-group signalling) | Documented here |

## 🗺️ Source Map

| Area | Path |
|------|------|
| Composition root and CLI | `src/main.rs` |
| Configuration model and validation | `src/config.rs` |
| SSH invocation construction | `src/ssh.rs` |
| Reconnect loop and process lifecycle | `src/supervisor.rs` |
| Deployment unit | `systemd/tunnelkeeper.service` |
| Example configuration | `tunnelkeeper.example.toml` |

## 📚 Related Documentation

TunnelKeeper's complementary documentation is limited to the following repository documents:

- [README.md](README.md): installation, usage, command and configuration reference, security notes, migration from the original bash script, and the development workflow.
- [tunnelkeeper.example.toml](tunnelkeeper.example.toml): the commented example configuration referenced by the configuration contract; the [`systemd/tunnelkeeper.service`](systemd/tunnelkeeper.service) unit is the deployment example referenced by Deployment and Operations.

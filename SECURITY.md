# Security Policy

This policy defines how security vulnerabilities are reported, handled, and disclosed for the TunnelKeeper project. It covers supported versions, in-scope categories, and coordinated disclosure expectations.

## 📑 Table of Contents

- [Supported Versions](#supported-versions)
- [Reporting a Vulnerability](#reporting-a-vulnerability)
- [Scope](#scope)
- [Disclosure Policy](#disclosure-policy)
- [Automated Security Scanning](#automated-security-scanning)
- [Safe Harbour](#safe-harbour)

## 🛡️ Supported Versions

Use this table to indicate which project versions currently receive security maintenance.

| Version | Distribution Channel | Supported |
|---------|--------------------|-----------|
| Latest version | Source code (master branch) | ✅ |
| Latest version | Unofficial third-party distribution channels | ❌ |
| Preceding versions | Any distribution channel | ❌ |

## 🚨 Reporting a Vulnerability

Please do not disclose suspected vulnerabilities publicly before maintainers have had an opportunity to validate and remediate them.

To report a vulnerability:
- [GitHub Security Advisories](https://github.com/hmlendea/tunnelkeeper/security/advisories)
- Contact the maintainers directly

## 📌 Scope

The original maintainers are not responsible for changes, modifications, or security issues introduced by downstream forks.

The subsequent report categories are in scope for this repository:
- **Supervisor logic:** Bugs, misconfigurations, or logic errors in the source under `src/` that could cause an unintended connection, an unintended stop or reload, unbounded resource consumption, or a tunnel reported as healthy while dead.
- **Secret handling:** Any path that places a password value in process arguments, the configuration file, log output, or the output of `validate` and `show` instead of passing it to `sshpass -e` through `SSHPASS`.
- **Configuration handling:** Errors in TOML parsing, defaults resolution, or validation that accept an invalid tunnel, ignore an unknown key, or reject a valid configuration.
- **SSH invocation construction:** Errors in the argument list built in `src/ssh.rs`, or an option added without a corresponding test, that weaken host-key verification, keepalives, or the exit-on-forward-failure behaviour.
- **Deployment guidance:** Insecure defaults in the documented deployment, such as the example `systemd` unit, without a compensating instruction.
- **Dependency vulnerabilities:** Known vulnerabilities in the direct dependencies declared in `Cargo.toml` (`serde`, `toml`).

The subsequent categories are out of scope unless explicitly stated to the contrary:
- **Third-party programs:** Vulnerabilities in the system `ssh`, `sshpass`, `ssh-keygen`, or `systemd`, which are owned by their respective projects.
- **Remote and local endpoints:** The remote SSH server, its configuration and host keys, the local target service, and the network between them.
- **Operator configuration:** Issues caused solely by operator choices, such as weak configuration-file permissions, secrets exposed through the service environment, or recycled host addresses where `forget_existing_host_key` was enabled.
- **Operating system and hardware:** Vulnerabilities in the operating system, kernel, or host hardware.
- **Downstream builds:** Issues in unofficial forks, third-party builds, or repackaged distributions not maintained by this project.

## 📢 Disclosure Policy

This project follows coordinated disclosure:
1. Vulnerabilities are investigated privately.
2. A remediation plan is prepared and validated.
3. Public disclosure is published after a fix, mitigation, or agreed risk decision is available.
4. Credit is attributed in accordance with reporter preference and project policy.

## 🔍 Automated Security Scanning

This repository runs automated security scans on every push, pull request, and weekly schedule. The scan includes:
- **Dependency vulnerability scanning** Checks the crate dependency graph against the RustSec advisory database using `cargo audit`.
- **CodeQL static analysis** Performs semantic code analysis for Rust to detect security anti-patterns and other code-level vulnerabilities.

Results are published to the [Security](https://github.com/hmlendea/tunnelkeeper/security) tab and the [Actions](https://github.com/hmlendea/tunnelkeeper/actions/workflows/security.yml) workflow page.

## 🧾 Safe Harbour

If your investigation is conducted in good faith, confined to authorised scope, and disclosed responsibly, the maintainers will not pursue action for policy-compliant activity.

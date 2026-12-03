# Security Policy

## Supported versions

InputMesh is currently a preview. Security fixes are applied to the latest
release and the `main` branch only.

## Threat model

InputMesh treats LAN discovery as untrusted. A discovered device receives no input until both endpoints complete a Noise XX handshake, compare the same short authentication string, and explicitly approve the peer. On later connections, the stored static public key must match.

The project does not attempt to protect a computer after its operating system or the InputMesh process has been compromised. It also does not cross the Windows secure desktop or macOS login-window boundary.

## Operational guidance

- Pair only devices you control and compare the code on both physical displays.
- Enable the app only on trusted private networks.
- Revoke peers you no longer use.
- Treat the local identity/config file as sensitive; it contains a private Noise key.
- Keep the emergency shortcut `Ctrl + Alt + Esc` available.
- The shared clipboard carries plain text over the encrypted session. Switch the
  option off when copied text should stay on the computer that copied it.
- On Windows, InputMesh asks for administrator rights so that it can control
  windows that were opened with administrator rights. Run the elevated instance
  only on computers you trust.

## Dependency auditing

`cargo audit` runs on every pull request that touches the Rust manifest and
once a week on `main`. Advisories that cannot be reached from InputMesh are
listed as explicit ignores in `.github/workflows/audit.yml` together with the
reason, so they are reviewed instead of silently disappearing.

The identity file is written with mode `0600` on Unix and with an explicit
access control list on Windows, where only the current account is granted
access.

## Dependency auditing

`cargo audit` runs on every pull request that touches the Rust manifest and
once a week on `main`. Advisories that cannot be reached from InputMesh are
listed as explicit ignores in `.github/workflows/audit.yml` together with the
reason, so they are reviewed instead of silently disappearing.

The identity file is written with mode `0600` on Unix and with an explicit
access control list on Windows, where only the current account is granted
access.

## Reporting a vulnerability

Do not publish exploit details in a public issue. Use GitHub's private
vulnerability reporting form from the repository's **Security** tab. Include
the affected version, platform, impact and minimal reproduction steps. If the
private form is temporarily unavailable, create a minimal public issue asking
the maintainer to enable a private reporting channel and omit all sensitive
details.

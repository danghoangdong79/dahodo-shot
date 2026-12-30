# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

This policy describes how official Windows release binaries of **Dahodo Shot** are built, reviewed, approved, and signed.

## 1. Signed Artifacts

- **Included:** Official Windows x64 release binaries (`dahodo-shot-windows-x64.exe`) built directly from tagged commits (`v*`) on GitHub-hosted `windows-latest` runners via [`.github/workflows/release.yml`](.github/workflows/release.yml).
- **Excluded:** Local developer builds, pull request artifacts, debug binaries, and third-party executables or libraries are never signed with the production certificate.

## 2. Build & Signing Process

1. Source code changes are committed to the public repository [`danghoangdong79/dahodo-shot`](https://github.com/danghoangdong79/dahodo-shot).
2. Releases are triggered by version tags (`v*`) on GitHub Actions using GitHub-hosted runners only.
3. Formatting (`cargo fmt --all --check`), lints (`cargo clippy --workspace --all-targets -- -D warnings`), and tests (`cargo test --workspace`) run before the release binary is built.
4. Only artifacts produced by the automated workflow are submitted to SignPath. Signing keys remain in SignPath's HSM and are never exported or stored locally.
5. Each production release signing request requires manual approval by an Approver.

## 3. Team Roles

**Dahodo Shot** is a single-maintainer open-source project (`MIT` License):

- **Authors / Committers:** Dong.DH ([@danghoangdong79](https://github.com/danghoangdong79))
- **Reviewers:** Dong.DH ([@danghoangdong79](https://github.com/danghoangdong79)) — reviews all pull requests and external contributions prior to merge.
- **Approvers:** Dong.DH ([@danghoangdong79](https://github.com/danghoangdong79)) — manually reviews and approves each production signing request on SignPath.

Multi-factor authentication (MFA) is enforced on the maintainer's GitHub and SignPath accounts.

## 4. Privacy Policy

Full policy: [`PRIVACY.md`](PRIVACY.md).

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

- Screen capture, price masking, and Auto-Redact OCR run strictly offline on the user's PC using Windows built-in OCR APIs in-process.
- No telemetry, analytics, crash uploads, or background network calls are performed.
- Settings are stored locally in `%APPDATA%\DahodoShot\settings.ini`.
- No bundled third-party library transmits user data. See [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt) for all 38 external Rust crates and their permissive licenses.

## 5. Verification & Uninstallation

- Users can verify downloaded binaries by checking the **Digital Signatures** tab in Windows File Properties (once SignPath signing is active) and comparing the SHA-256 checksum against `SHA256SUMS.txt` on the [Releases page](https://github.com/danghoangdong79/dahodo-shot/releases).
- To uninstall, turn off **Settings → General → Start with Windows**, quit **Dahodo Shot** from the system tray, and delete `dahodo-shot.exe` along with `%APPDATA%\DahodoShot`.

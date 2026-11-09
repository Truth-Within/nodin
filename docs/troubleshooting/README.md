> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# Troubleshooting
- Run n3n doctor and inspect NODIN_HOME/engine.log.
- Permission denied: save the final graph and explicitly grant its required capabilities. Edits revoke prior grants.
- Engine already running: use n3n up --detach to connect. Do not delete a live lock file.
- Interrupted execution: inspect completed node outputs and external effects before n3n runs resume ID.
- Unknown node: restore its plugin or replace it with an installed node.
- Native model/network unavailable: verify the configured service independently; nodin does not start model servers.
- Linux desktop library errors: use the documented distribution build. A locally produced Fedora binary may require a newer glibc than Ubuntu/Debian.
- An AppImage may require FUSE. Extraction is a fallback; never disable Electron sandboxing to work around a launch error.
- Windows builds are unsigned development artifacts until signing and runtime verification are performed.

Backups contain encrypted credentials. Losing vault.key makes those credentials unrecoverable. Possession of both the database and key allows decryption; protect them together and never commit them.

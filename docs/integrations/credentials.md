# Native credentials

NodusWithin keeps bearer tokens in the operating system credential store: Secret Service on Linux, Credential Manager on Windows, and Keychain on macOS. The implementation uses keyring 3.6.3 with explicitly selected native backends and encrypted Secret Service transport. SQLite contains identifiers and opaque random store references, never token values. A random per-profile service namespace separates nodin profiles.

## Usage

```sh
n3n credentials set my-api
n3n credentials list
n3n credentials grant my-workflow my-api
n3n credentials grants
n3n credentials revoke my-workflow my-api
n3n credentials delete my-api
```

`set` prompts without terminal echo. Automation can supply a token through standard input using `--stdin`; do not place it in command arguments, shell history or workflow JSON. `--replace` explicitly replaces an entry and revokes all its grants. The desktop Credentials panel offers equivalent storage, grant and revocation controls. It clears the password field after submission. Deletion removes the OS entry and its grants; the desktop asks for confirmation.

A request node uses a literal `credential` identifier, for example `{"url":"https://your-authorized-service.example/api","credential":"my-api"}`. The workflow needs BOTH an origin/method grant and a separate credential grant. The credential grant covers the request nodes that send the credential as they were when granted; layout and label edits keep it, other changes to those requests need review again (see [access grants](../workflow-engine/grants.md)). Imports cannot grant access. In the desktop, granting and deleting a credential ask for confirmation in a native dialog. Bearer transmission requires HTTPS, except numeric loopback for local services. A workflow can transmit its approved credential to any path on its approved origin; only approve destinations you trust. Credential references are not interpolated from remote data.

## Security and limitations

There is no secret-reading/export command or expression variable. Request URLs and raw transport errors do not expose headers. Exact token occurrences and JSON-escaped occurrences in responses are replaced before persistence. This is not a data-loss-prevention guarantee: transformed or encoded tokens and unrelated remote sensitive data are not generally detectable. Review services that echo credentials. Tokens must be visible ASCII and at most 4096 bytes.

Replacement writes a fresh native entry and atomically swaps its metadata while revoking grants. Failed metadata updates preserve the old reference and permissions. Native storage and SQLite are not one distributed transaction: crashes or cleanup failures can leave unreachable native entries. A successful replacement reports `oldEntryRemoved`; if false, inspect obsolete `nodin.*` entries with the OS credential manager. Back up SQLite and your OS credential store separately; copying the database alone does not transfer secrets.

Native store access runs on a blocking worker. Unlock dialogs may still require user interaction, and an in-flight native OS call cannot be forcibly cancelled. Background workflows fail when the store is unavailable or locked. There is no plaintext fallback. An encrypted portable fallback, OAuth refresh, basic auth and arbitrary secret headers are not yet implemented. Any software running as the same OS user may have access permitted by the OS store; this is not isolation from a compromised user session. Rust-owned temporary strings use zeroization, but browser fields, IPC and HTTP library internals cannot guarantee removal of every memory copy.

## Verification

`cargo test -p nodin-core --test credentials` checks validation and permission denial without an OS store. `cargo test -p nodin-core --test credentials -- --ignored` is an explicit real native-store test: creates a disposable random token, performs authenticated local HTTP, verifies redaction/persistence and replacement rollback, then deletes the credential. Run only in an unlocked graphical user session. Hosted tests that skip this test do not prove native credential-store availability. Fedora has live store evidence; Windows/macOS native-store behavior remains unverified until separately exercised.

Backend reference: https://docs.rs/keyring/3.6.3/keyring/

# Installing development builds

These packages are incomplete developer previews. The supported workflows are limited to the current Rust node catalog. Do not substitute the archived Python/Electron installers. Source version is 0.2.0-dev.1; installer metadata is 0.2.0, with RPM release 0.dev.1, to satisfy installer version rules.

## Linux
For a local source build, `python3 scripts/install_user_linux.py` installs the built desktop and CLI under `~/.local`, and adds **nodin (Development)** to the application menu. Python is needed for this setup script only. The installed executables do not need Python or Node. Add `~/.local/bin` to PATH if your shell does not already include it. This installer refuses to overwrite existing files. It requires the same system WebKit/GTK libraries as the native build.

To uninstall this user installation, remove only its `~/.local/bin/nodin` and `~/.local/bin/n3n` symlinks, `~/.local/share/applications/nodin.desktop`, and `~/.local/lib/nodin/0.2.0-dev.1` directory. Workflow data under `~/.nodin` is retained. User installation does not configure automatic background startup.

Use a package built for your distribution baseline. The local Fedora build was created on Fedora 45 x86_64 and has a direct glibc symbol requirement of at least 2.39; its system WebKit dependencies can impose newer distribution requirements. Ubuntu CI artifacts use Ubuntu 24.04. Debian variants older than these dependencies have not been validated.

After checking SHA256SUMS, install the RPM using `sudo dnf install ./nodin-0.2.0-0.dev.1.x86_64.rpm` or the DEB using `sudo apt install ./nodin_0.2.0_amd64.deb`. Launch **nodin** from the application menu. Remove using `sudo dnf remove nodin` or `sudo apt remove nodin`. User workflow data is retained separately.

The AppImage is executable after `chmod +x nodin_0.2.0_amd64.AppImage`; open it directly. It may need the distribution's FUSE compatibility package. `--appimage-extract-and-run` is an alternative that does not install it system-wide. AppImage is not a guarantee of compatibility with every Linux distribution.

The CLI archive contains a native `n3n` executable. Extract it, put it in a directory on PATH, and run `n3n doctor`. It requires normal system libraries, including libc; it does not require Python or Node. The desktop embeds the same Rust engine and does not need a CLI subprocess.

## Windows
Choose the x64 EXE or MSI built on the Windows runner. The desktop uses WebView2. Installation, GUI behavior and uninstallation on Windows 10/11 still require direct validation; passing a Windows Server runner build and CLI test is narrower evidence. Developer installers are unsigned. Extract `n3n.exe` separately for terminal-only use; it requires no Node installation.

## macOS
Choose the Intel (`x86_64-apple-darwin`) or Apple Silicon (`aarch64-apple-darwin`) artifact matching your Mac. The DMG contains the application. APP bundles are additionally archived as tar.gz to preserve executable permissions. The builds use ad-hoc signing when no signing identity is supplied, not Apple notarization. Respect the OS's normal trust and permission prompts; no security bypass is required or recommended by this project. No Accessibility or Automation permission is currently requested because native OS automation adapters are not implemented.

## State and verification
Set `NODIN_HOME` before starting the desktop or use `n3n --home PATH` for the CLI to select test state. Both must select the same directory to share workflows. The active database is `nodin-rust.sqlite`. It is separate from prototype data. No credentials should be stored in workflows: the Rust secret vault is not implemented yet.

```sh
n3n doctor
n3n workflow import examples/rust-hello.json
n3n workflow validate rust-hello
n3n workflow run rust-hello
n3n runs
```

The examples file is in the source repository. To build from source, use the root README. Local tests are `cargo test -p nodin-core -p n3n`; native desktop evidence and platform status are in `docs/development`.

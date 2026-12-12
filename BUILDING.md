# Building Sidelight

Sidelight is written in Rust. Refresh from anywhere adds one small helper written in Go, `sidelight-tailnet`
(`tools/sidelight-tailnet/`, built on Tailscale's `tsnet` library). It ships beside the app, and the app starts it only
while "Refresh from anywhere" is switched on in Settings.

The release workflow (`.github/workflows/release.yml`) is the reference for every platform. It can be run by hand
(workflow_dispatch) to build everything without publishing a release.

## What you need
- **Rust**, stable, through [rustup](https://rustup.rs/).
- **Go**, the version named in `tools/sidelight-tailnet/go.mod` or later (`go version`). `build.sh` uses `$GO` if set,
  otherwise `go` on the `PATH`.
- **CMake** and a C/C++ compiler.
- **macOS:** Xcode or its Command Line Tools (`codesign`, `lipo`, `strip`).
- **Windows:** NSIS (`makensis`) for the installer, plus `make` and a POSIX shell (Git for Windows' bash is enough).
- **Linux:** `usbmuxd` at run time, and to build (Ubuntu or Debian):
  `sudo apt-get install libclang-dev pkg-config libgtk-3-dev libpng-dev libjpeg-dev libgl1-mesa-dev libglu1-mesa-dev
  libxkbcommon-dev libexpat1-dev libtiff-dev libglib2.0-dev libsecret-1-dev libxdo-dev libappindicator3-dev`

## macOS
```sh
make macos BUNDLE=1 PROFILE=release
```
This builds Sidelight and sidelight-cli (one package at a time), the helper, and `dist/Sidelight.app` with the helper at
`Contents/MacOS/sidelight-tailnet`, then signs both ad hoc and checks the signature. The helper is built for Apple
silicon, or universal when the app is built universal, as the release workflow does.

To sign with your own certificate, pass its identity (the 40-character hash that
`security find-identity -v -p codesigning` lists):
```sh
make macos BUNDLE=1 PROFILE=release SIGN_IDENTITY=<hash>
```
The helper and the app are then signed with the hardened runtime, and the app with
`package/macos/Sidelight.entitlements` (Reminders). An ad hoc signature changes with every build, so macOS asks for the
Reminders permission again after each one; a real certificate keeps it. Never write the identity into the repository.

On a Mac with 8 GB of memory, build without debug info; otherwise the final link alone needs over 5 GB:
```sh
CARGO_PROFILE_RELEASE_DEBUG=false make macos BUNDLE=1 PROFILE=release
```

## Windows
```sh
make windows PROFILE=release NSIS=1
```
This builds:
- `dist/Sidelight-<suffix>-setup.exe`, the installer. It puts `sidelight-tailnet.exe` beside `Sidelight.exe` and
  removes both on uninstall.
- `dist/Sidelight-<suffix>-portable.exe` with `dist/sidelight-tailnet.exe`. Keep these two in the same folder, or
  refresh from anywhere can't start.

The release workflow publishes each portable as a zip holding `Sidelight.exe`, `sidelight-tailnet.exe` and the helper's
`THIRD_PARTY_LICENSES.txt`, and attaches the licences file to every release.

## Linux
```sh
make linux PROFILE=release APPIMAGE=1
```
This builds Sidelight, sidelight-cli and the helper, then `dist/Sidelight-<suffix>.appimage` with the helper inside,
made by fixed releases of linuxdeploy and the AppImage runtime (the Makefile's `LINUXDEPLOY` and `RUNTIME`), each
checked against its SHA-256 first.
The bare `dist/Sidelight-<suffix>` needs `dist/sidelight-tailnet` beside it for refresh from anywhere. Without
`APPIMAGE=1`, `make install` installs the programs, the helper, the desktop file, the icons and the metainfo.

## Building the helper separately
```sh
tools/sidelight-tailnet/build.sh mac       # or mac-universal, linux, linux-arm64, windows, windows-x86, windows-arm64, all
```
The output goes to `tools/sidelight-tailnet/build/`. The build leaves out the parts of Tailscale that Sidelight never
uses: log upload, network flow logs, device posture, the port list, self-update, SSH, Taildrop, the web client, Drive,
packet capture, TPM and the peer API. The tag list is in `build.sh`. The helper is about 20 MB.

After changing `go.mod`, build the helper once and run `tools/sidelight-tailnet/notices.py`. It rewrites
`THIRD_PARTY_LICENSES.txt`, the licences of every Go module the helper is built from, which belong with every release.

## Tests
```sh
SIDELIGHT_TEST_SWITCHES=1 cargo test -p sidelight -p sidelight_utils -p sidelight_store -p sidelight_core
(cd tools/sidelight-tailnet && go test -tags "$(sed -n 's/^TAGS=//p' build.sh)" ./...)
```
The Go tests use the same build tags as the helper (the ones that leave out unused parts of Tailscale), so they need
only the modules the helper is built from.
Three tests are marked `#[ignore]`: they need the Mac's power assertion, the real helper, or a download from Apple on
Windows. Run one with `cargo test -p <package> <test name> -- --ignored` on a machine that has what it needs.

Builds made with the environment variable `SIDELIGHT_TEST_SWITCHES` set at compile time accept extra test switches at
run time (for example `SIDELIGHT_TEST_COMMANDS`, `SIDELIGHT_TAILNET_HELPER`, `SIDELIGHT_TEST_REFUSE_PROFILE`). Release
builds ignore them completely. The tests need such a build: `sidelight_core`'s `apple_requests` sends Apple's traffic to
a local mock server (`SIDELIGHT_TEST_APPLE`), and refuses to run in a build without the switches.

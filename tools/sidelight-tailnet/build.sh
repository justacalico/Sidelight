#!/bin/sh
# Builds sidelight-tailnet into build/: mac (Apple silicon), mac-universal (Apple silicon and Intel in
# one file), linux (64-bit x86), linux-arm64, windows (64-bit), windows-x86 (32-bit), windows-arm64;
# all = mac and windows.
# Go: $GO, else `go` on the PATH.
set -eu
cd "$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
GO=${GO:-$(command -v go || echo go)}
"$GO" version >/dev/null 2>&1 || { echo "Go not found at $GO" >&2; exit 1; }
export GOTOOLCHAIN=local CGO_ENABLED=0
# Left out of Tailscale: log upload, network flow logs, device posture (serial numbers), the
# list of listening ports, self-update, the peer API (an open port on every network), and features
# Sidelight never uses. The release workflow reads this line too.
TAGS=ts_omit_logtail,ts_omit_netlog,ts_omit_posture,ts_omit_portlist,ts_omit_clientupdate,ts_omit_ssh,ts_omit_taildrop,ts_omit_webclient,ts_omit_drive,ts_omit_capture,ts_omit_tpm,ts_omit_peerapiserver
mkdir -p build
# Go won't write over a two-architecture file lipo made, so the old output goes first.
build() { rm -f "$3"; GOOS=$1 GOARCH=$2 "$GO" build -trimpath -tags "$TAGS" -ldflags "-s -w" -o "$3" .; }
case ${1:-all} in
  mac) build darwin arm64 build/sidelight-tailnet ;;
  mac-universal)
    build darwin arm64 build/sidelight-tailnet-arm64
    build darwin amd64 build/sidelight-tailnet-x86_64
    lipo -create -output build/sidelight-tailnet build/sidelight-tailnet-arm64 build/sidelight-tailnet-x86_64 ;;
  linux) build linux amd64 build/sidelight-tailnet ;;
  linux-arm64) build linux arm64 build/sidelight-tailnet ;;
  windows) build windows amd64 build/sidelight-tailnet.exe ;;
  windows-x86) build windows 386 build/sidelight-tailnet.exe ;;
  windows-arm64) build windows arm64 build/sidelight-tailnet.exe ;;
  all) build darwin arm64 build/sidelight-tailnet; build windows amd64 build/sidelight-tailnet.exe ;;
  *) echo "usage: build.sh [mac|mac-universal|linux|linux-arm64|windows|windows-x86|windows-arm64|all]" >&2; exit 2 ;;
esac

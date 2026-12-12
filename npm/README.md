# @orbit-tools/canon

npm proxy for the [canon](https://github.com/constellation-works/canon) CLI.

The package holds no native binary. On install, it downloads the `canon-<target>` binary from the GitHub Release whose tag is `v` plus this package's version, checks it against the release's `canon-<target>.sha256` sidecar and exposes it as the `canon` command. A missing asset, an invalid sidecar, a digest mismatch or an unsupported platform fails the install and installs no binary. The sidecar comes from the same release as the binary: it detects corruption but does not independently authenticate a compromised release.

## Usage

```sh
npm install -g @orbit-tools/canon
canon --version
canon setup
```

All arguments, standard streams, the exit status and a terminating signal pass through to the native binary. The package version always equals the canon release it installs, so `npm install -g @orbit-tools/canon@0.1.0` installs canon `v0.1.0`.

npm 12 and later block install scripts unless you approve them. If the postinstall does not run, the first `canon` command downloads and verifies the binary the same way, and npm's script policy stays as it is. To download at install time instead, approve the postinstall, but only when `npm config get ignore-scripts` prints `false`. `ignore-scripts`, set by a flag, the environment or npm config, overrides `allow-scripts`: while it is set, the approval runs nothing and npm reports nothing:

```sh
npm install -g --allow-scripts=@orbit-tools/canon @orbit-tools/canon
```

After installing or upgrading, run `canon --version` once so no editor or MCP server launch is the first to need the download. See the [install guide](https://github.com/constellation-works/canon/blob/agent-main/docs/reference/install.md) for other installation routes.

## Supported platforms

macOS and glibc-based Linux, on arm64 or x64. Other platforms fail with `unsupported platform`; native Windows and musl Linux are not supported.

## Environment variables

| Variable | Effect |
|---|---|
| `CANON_BINARY` | Path to a local `canon` binary. Skips the download, and the command runs that path without verifying it. |
| `CANON_SKIP_DOWNLOAD=1` | Skips the download. Unset it before the first `canon` command, which then downloads and verifies the binary. |

Canon's own variables, such as `CANON_ROOT` and `CANON_FORMAT`, reach the binary unchanged.

## License

MIT.

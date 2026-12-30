# @orbit-tools/canon

npm proxy for the [canon](https://github.com/constellation-works/canon) CLI.

**Installing today.** No published release carries `canon-release.txt` yet. For `@orbit-tools/canon@0.2.0`, follow the [v0.2.0 npm instructions](https://github.com/constellation-works/canon/blob/v0.2.0/npm/README.md#usage), which use signed checksums without authenticating the tag.

The package holds no native binary. It requests `canon-<target>` from the GitHub Release tagged `v` plus this package's version. Node's `crypto` checks the RSA PKCS#1 v1.5 / SHA-256 signature in `canon-checksums.txt.sig` against the embedded [canon release key](../release-signing.pub), the same key `install.sh` trusts.

The signed `canon-checksums.txt` covers `canon-release.txt`. After checking its digest, the installer matches the manifest against the product `canon`, the exact requested tag, and every expected filename, platform and digest in the list. Only then does it download the binary, verify its SHA-256 and install it. Missing, repeated, malformed or inconsistent metadata, an unsupported platform or a verification failure stops installation and preserves any existing binary.

Releases through `v0.2.0` lack this manifest. This installer refuses them. To use an older release, build from a trusted checkout of that tag. Older packages retain their original checks and cannot authenticate the tag.

## Usage

```sh
npm install -g @orbit-tools/canon
canon --version
canon setup
```

All arguments, standard streams, the exit status and a terminating signal pass through to the native binary.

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

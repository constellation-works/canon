# @orbit-tools/canon

npm proxy for the [canon](https://github.com/constellation-works/canon) CLI.

The package holds no native binary. On install, it requests the `canon-<target>` binary from the GitHub Release tag formed as `v` plus this package's version, checks it and exposes it as the `canon` command. It first downloads that tag's `canon-checksums.txt` and `canon-checksums.txt.sig` and verifies the RSA PKCS#1 v1.5 / SHA-256 signature with the canon release public key embedded in the package (the same key `install.sh` trusts, [`release-signing.pub`](../release-signing.pub)). Only then does it read the binary's digest from the signed list, which must name the binary exactly once, and compare the downloaded binary with it. A missing or invalid signature, a signature by another key, a missing or duplicated entry, a digest mismatch, a missing asset or an unsupported platform fails the install and installs no binary. The package needs no `openssl`; it uses Node's `crypto`.

The signature authenticates the checksum-list contents, and the digest check verifies the downloaded binary against its signed entry. The package version selects the release URL, but it is not included in the signed data, so these checks do not authenticate that the list or binary belongs to the requested release tag. A checksum list and matching binary signed for another release with the same key could pass if served at that URL.

## Usage

```sh
npm install -g @orbit-tools/canon
canon --version
canon setup
```

All arguments, standard streams, the exit status and a terminating signal pass through to the native binary. The package version selects the release tag: `npm install -g @orbit-tools/canon@0.1.0` requests assets at `v0.1.0`. The signature and digest checks do not authenticate that tag as part of the signed data.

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

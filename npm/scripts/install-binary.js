#!/usr/bin/env node
'use strict';

// Postinstall verifies the signed checksum list, release identity and platform binary
// before replacing binaries/canon. Any failure exits non-zero.

const fs = require('node:fs');
const path = require('node:path');
const https = require('node:https');
const crypto = require('node:crypto');

const PKG = require('../package.json');

const BINARY_REPO = PKG.config.canon.binaryRepo;
// The npm version selects the tag in both the asset URLs and the authenticated identity.
const BINARY_VERSION = `v${PKG.version}`;
const BIN_DIR = path.resolve(__dirname, '..', 'binaries');

// The release signing key (RSA, `canon-release-key-1`). release-signing.pub in the repository
// holds the same bytes, and scripts/check-installer-pubkey.sh keeps them equal. `install.sh`
// trusts the same key.
const RELEASE_PUBLIC_KEY = `\
-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEA7D3rxwwElVUqOdbcsW9f
bxML9KH9232QsG3ClLJMaiVhTKRAHixYjdNKaulk89W25Y02jVCgFEwOJ3Iiz8Zd
5pzPgrGp72J5cMdm+BrOMsQdh87VzVMPfHGlCYBVj5HXZ+1ugtOOcwBdtN69HPyM
DsrBG1/tHm1LYGR7lOW+ya6GMf3VujsaM+oO4fVraJoyE4PYPzT+uzKyh26QjkQz
Np0GQk5l3LcdvgSa21mYo44qZIax6TDxmtAII+tRmv3QHI/ZHKytL+l+8XYnK34l
eckVHQgsPbl2yKqDSpbG1FKiU6MLEmCqK/EBewzIPD98PHOisBBFl+0bXqnhxL0B
VXrLM68B0J/fJBjeY5vL4evGXImPXdSF7x1ZLZu+W21ICXHn8NBSlw34FORrWKkg
IFvgyyI8ROtA/ZH1tJvQ7q6MVe5Gzv/e8L7MuYqFWGUsfFR3SxvcUWAlAQts9DYk
sCQX5Qo3n01teP/ocKo8w3YK83jpLhX2M+uR691DC0FFAgMBAAE=
-----END PUBLIC KEY-----
`;

// Release assets are raw `canon-<target>` executables. The release also carries
// `canon-checksums.txt` (`sha256sum` format) and `canon-checksums.txt.sig`, a detached RSA
// PKCS#1 v1.5 / SHA-256 signature over it (scripts/release-publish.sh).
const TARGETS = Object.freeze({
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'linux-x64': 'x86_64-unknown-linux-gnu',
});
const LEGACY_GUIDANCE =
  'Releases through v0.2.0 lack canon-release.txt. ' +
  'For an older release, build from a trusted checkout of its tag.';
const MAX_BINARY_BYTES = 256 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES = 64 * 1024;
const MAX_SIGNATURE_BYTES = 4096;
const RETRY_DELAYS_MS = [4000, 8000, 16000];
const MAX_REDIRECTS = 5;
// An idle limit: it restarts while bytes arrive, so a slow live download finishes.
const SOCKET_TIMEOUT_MS = 30000;

async function main() {
  if (process.env.CANON_SKIP_DOWNLOAD === '1') {
    log('CANON_SKIP_DOWNLOAD=1 set; skipping binary download.');
    return;
  }

  if (process.env.CANON_BINARY) {
    log(`CANON_BINARY=${process.env.CANON_BINARY} set; skipping binary download.`);
    return;
  }

  await install();
}

// Downloads, verifies and installs one platform binary. Every input is a parameter so tests can
// drive all four platforms without a network.
async function install({
  platform = process.platform,
  arch = process.arch,
  glibc = platform !== 'linux' || hasGlibc(),
  version = BINARY_VERSION,
  repo = BINARY_REPO,
  binDir = BIN_DIR,
  fetch = fetchBuffer,
  publicKey = RELEASE_PUBLIC_KEY,
} = {}) {
  if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) {
    throw new Error(`invalid release version: ${version}`);
  }

  const target = resolveTarget(platform, arch, glibc);
  const { asset, binaryUrl, checksumsUrl, signatureUrl, manifestUrl } =
    releaseUrls(repo, version, target);
  log(`installing canon ${version} for ${target}...`);

  const checksums = await fetchAsset(fetch, checksumsUrl, MAX_CHECKSUMS_BYTES);
  const signature = await fetchAsset(fetch, signatureUrl, MAX_SIGNATURE_BYTES);
  // No digest in the list is read before the list is authenticated, and a list that does not
  // name the asset exactly once is refused before the binary download.
  verifySignature(checksums, signature, publicKey, version);
  const list = checksums.toString('utf8');
  const expected = parseChecksums(list, asset);
  const digest = parseChecksums(list, 'canon-release.txt');
  const manifest = await fetchAsset(fetch, manifestUrl, MAX_CHECKSUMS_BYTES);
  verifyBinary('canon-release.txt', manifest, digest);
  verifyIdentity(version, checksums, manifest);

  const binary = await fetchAsset(fetch, binaryUrl, MAX_BINARY_BYTES);
  verifyBinary(asset, binary, expected);

  fs.mkdirSync(binDir, { recursive: true });
  const destPath = path.join(binDir, 'canon');
  installBinary(binary, destPath);
  log(`installed canon binary at ${destPath}`);

  return destPath;
}

// The Linux release binaries link against glibc, so a musl system cannot run them.
function hasGlibc() {
  process.report.excludeNetwork = true;

  return Boolean(process.report.getReport().header.glibcVersionRuntime);
}

function resolveTarget(platform, arch, glibc) {
  const key = `${platform}-${arch}`;

  if (!Object.hasOwn(TARGETS, key)) {
    throw new Error(
      `unsupported platform/arch: ${key}. Supported: ${Object.keys(TARGETS).join(', ')}`
    );
  }

  if (platform === 'linux' && !glibc) {
    throw new Error(`unsupported platform: ${key} without glibc. The Linux binaries need glibc.`);
  }

  return TARGETS[key];
}

function releaseUrls(repo, version, target) {
  const asset = `canon-${target}`;
  const base = `https://github.com/${repo}/releases/download/${version}`;

  return {
    asset,
    binaryUrl: `${base}/${asset}`,
    checksumsUrl: `${base}/canon-checksums.txt`,
    manifestUrl: `${base}/canon-release.txt`,
    signatureUrl: `${base}/canon-checksums.txt.sig`,
  };
}

async function fetchAsset(fetch, url, maxBytes) {
  try {
    return await fetch(url, maxBytes);
  } catch (err) {
    const asset = url.slice(url.lastIndexOf('/') + 1);

    if (err.statusCode === 404) {
      throw new Error(
        `release asset ${asset} was not found at ${url}; ` +
          (asset === 'canon-release.txt' || asset === 'canon-checksums.txt'
            ? LEGACY_GUIDANCE
            : 'check that the release is published with its assets')
      );
    }

    throw new Error(`failed to download ${url}: ${err.message}`);
  }
}

// Four attempts per URL. Only network errors, HTTP 429 and 5xx are retried.
async function fetchBuffer(url, maxBytes) {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await fetchAttempt(url, maxBytes, MAX_REDIRECTS);
    } catch (err) {
      if (!err.retryable || attempt >= RETRY_DELAYS_MS.length) throw err;

      const delay = RETRY_DELAYS_MS[attempt];
      log(`download failed (${err.message}); retrying in ${delay / 1000}s...`);
      await new Promise((resolve) => setTimeout(resolve, delay));
    }
  }
}

// One request, following redirects. Every hop must be HTTPS: `https.get` refuses any other
// scheme for the first URL, and a redirect elsewhere is refused here.
function fetchAttempt(url, maxBytes, redirectsLeft) {
  return new Promise((resolve, reject) => {
    const failure = (err, retryable) => reject(Object.assign(err, { retryable }));
    const options = { headers: { 'user-agent': 'canon npm installer' } };

    const onResponse = (response) => {
      const { statusCode, headers } = response;

      if (statusCode >= 300 && statusCode < 400 && headers.location) {
        response.destroy();

        if (redirectsLeft <= 0) {
          return failure(new Error(`too many redirects fetching ${url}`), false);
        }

        let next;
        try {
          next = new URL(headers.location, url);
        } catch (err) {
          return failure(err, false);
        }

        if (next.protocol !== 'https:') {
          return failure(new Error('release download redirected to a non-HTTPS URL'), false);
        }

        return resolve(fetchAttempt(next.href, maxBytes, redirectsLeft - 1));
      }

      if (statusCode !== 200) {
        response.destroy();
        const retryable = statusCode === 429 || (statusCode >= 500 && statusCode <= 599);
        const err = new Error(`HTTP ${statusCode} fetching ${url}`);

        return failure(Object.assign(err, { statusCode }), retryable);
      }

      const chunks = [];
      let size = 0;

      response.on('data', (chunk) => {
        size += chunk.length;

        if (size > maxBytes) {
          failure(new Error(`${url} is larger than ${maxBytes} bytes`), false);
          response.destroy();
          return;
        }

        chunks.push(chunk);
      });
      response.on('end', () => resolve(Buffer.concat(chunks)));
      response.on('error', (err) => failure(err, true));
      // A connection that drops mid-body must settle the promise; after `end` this is a no-op.
      response.on('close', () => failure(new Error(`download was cut off fetching ${url}`), true));
    };

    const request = https.get(url, options, onResponse);
    request.on('error', (err) => failure(err, true));
    request.setTimeout(SOCKET_TIMEOUT_MS, () => {
      request.destroy(new Error(`download timed out fetching ${url}`));
    });
  });
}

// Checks the detached RSA PKCS#1 v1.5 / SHA-256 signature of the checksum list against the
// release key. A missing, malformed or foreign signature all end the install.
function verifySignature(checksums, signature, publicKey, version) {
  let valid = false;

  try {
    valid = crypto.verify('sha256', checksums, publicKey, signature);
  } catch {
    valid = false;
  }

  if (!valid) {
    throw new Error(
      `the signature of canon-checksums.txt for ${version} does not verify against the canon ` +
        'release signing key; refusing to install'
    );
  }
}

// The digest of `asset` in a `sha256sum`-format list (`<digest>  <name>` per line). The asset
// must appear on exactly one line: a duplicate or missing entry is not a checksum to trust.
function parseChecksums(text, asset) {
  const lines = text.split('\n').filter((line) => line !== '');
  const matches = lines.filter((line) => line.split(/[ \t]+/)[1] === asset);

  if (!matches.length && asset === 'canon-release.txt') {
    throw new Error(`canon-checksums.txt lacks ${asset}. ${LEGACY_GUIDANCE}`);
  }
  if (matches.length !== 1) {
    throw new Error(`canon-checksums.txt must list ${asset} exactly once`);
  }

  const digest = matches[0].split(/[ \t]+/)[0];

  if (!/^[0-9a-f]{64}$/.test(digest)) {
    throw new Error(`invalid SHA-256 for ${asset}`);
  }

  return digest;
}

// Reconstruct both files from the signed digests and our own release contract.
// Byte equality enforces the complete target set, unique rows, order and LF endings.
function verifyIdentity(version, checksums, manifest) {
  const list = checksums.toString('utf8');
  const targets = new Map([['install.sh', 'portable']]);
  for (const target of Object.values(TARGETS)) {
    targets.set(`canon-${target}`, target);
    targets.set(`canon-${target}.sha256`, target);
  }

  let identity = `canon-release-v1 canon ${version}\n`;
  let canonical = '';
  for (const name of [...targets.keys(), 'canon-release.txt'].sort()) {
    const digest = parseChecksums(list, name);
    canonical += `${digest}  ${name}\n`;
    if (targets.has(name)) identity += `${name} ${targets.get(name)} ${digest}\n`;
  }
  if (!checksums.equals(Buffer.from(canonical)) || !manifest.equals(Buffer.from(identity))) {
    throw new Error(`release identity does not match canon ${version} and its signed checksums`);
  }
}

function verifyBinary(asset, binary, expected) {
  const actual = sha256(binary);

  if (actual !== expected) {
    throw new Error(`SHA-256 mismatch for ${asset}: expected ${expected}, got ${actual}`);
  }
}

function sha256(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex');
}

// Stages the binary beside `destPath`, flushes it and renames it into place, so `destPath` only
// ever holds a complete executable. The command shim treats an existing file as installed, so a
// partial write (a full disk, a kill) must never land there.
function installBinary(contents, destPath, fsImpl = fs) {
  const suffix = `${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`;
  const tempPath = path.join(path.dirname(destPath), `.${path.basename(destPath)}.${suffix}`);

  try {
    const descriptor = fsImpl.openSync(tempPath, 'wx', 0o755);

    try {
      fsImpl.writeFileSync(descriptor, contents);
      fsImpl.fchmodSync(descriptor, 0o755);
      fsImpl.fsyncSync(descriptor);
    } finally {
      fsImpl.closeSync(descriptor);
    }

    fsImpl.renameSync(tempPath, destPath);
  } catch (err) {
    fsImpl.rmSync(tempPath, { force: true });
    throw err;
  }
}

function log(message) {
  process.stderr.write(`canon (npm): ${message}\n`);
}

if (require.main === module) {
  // Fail closed: the exit status is 0 only when the install reports success, even if Node
  // drains its event loop while a download is still unsettled.
  process.exitCode = 1;
  main().then(
    () => {
      process.exitCode = 0;
    },
    (err) => log(err.message)
  );
}

module.exports = {
  BINARY_VERSION,
  RELEASE_PUBLIC_KEY,
  TARGETS,
  install,
  installBinary,
  parseChecksums,
  releaseUrls,
  resolveTarget,
  sha256,
  verifyBinary,
  verifySignature,
};

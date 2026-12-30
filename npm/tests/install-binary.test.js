'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const crypto = require('node:crypto');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');

const pkg = require('../package.json');
const {
  BINARY_VERSION,
  TARGETS,
  install,
  installBinary,
  parseChecksums,
  RELEASE_PUBLIC_KEY,
  releaseUrls,
  resolveTarget,
  sha256,
  verifyBinary,
  verifySignature,
} = require('../scripts/install-binary.js');

const REPO = 'constellation-works/canon';
const INSTALLER = path.resolve(__dirname, '../scripts/install-binary.js');
const PLATFORMS = [
  ['darwin', 'arm64', 'aarch64-apple-darwin'],
  ['darwin', 'x64', 'x86_64-apple-darwin'],
  ['linux', 'arm64', 'aarch64-unknown-linux-gnu'],
  ['linux', 'x64', 'x86_64-unknown-linux-gnu'],
];
const UNSUPPORTED = [
  ['win32', 'x64'],
  ['linux', 'ia32'],
  ['linux', 'arm'],
  ['freebsd', 'x64'],
  ['darwin', 'ppc64'],
];

function scratch(context, prefix = 'canon-npm-') {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  context.after(() => fs.rmSync(root, { recursive: true, force: true }));

  return root;
}

// Every file under `root`, so a test can prove nothing was left behind.
function filesUnder(root) {
  if (!fs.existsSync(root)) return [];

  return fs.readdirSync(root, { recursive: true }).sort();
}

// The release signer, a stranger's key and the PEM forms the installer takes. No test touches
// the real release key: it cannot sign, and only its shape is checked.
function newKey() {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });

  return { publicPem: publicKey.export({ type: 'spki', format: 'pem' }), privateKey };
}

const SIGNER = newKey();
const STRANGER = newKey();

function sign(text, key = SIGNER) {
  return crypto.sign('sha256', Buffer.from(text), key.privateKey);
}

// One deterministic fixture release, including sidecars for all supported targets.
function metadata(target, contents, mutate = (text) => text) {
  const rows = [];
  for (const other of Object.values(TARGETS)) {
    const digest = sha256(Buffer.from(other === target ? contents : `binary for ${other}`));
    rows.push([`canon-${other}`, other, digest]);
    rows.push([`canon-${other}.sha256`, other, sha256(Buffer.from(`${digest}\n`))]);
  }
  rows.push(['install.sh', 'portable', sha256(Buffer.from('#!/bin/sh'))]);
  const byName = ([a], [b]) => (a < b ? -1 : a > b ? 1 : 0);
  rows.sort(byName);
  const identity = mutate(
    `canon-release-v1 canon ${BINARY_VERSION}\n` + rows.map((row) => row.join(' ')).join('\n') + '\n'
  );
  rows.push(['canon-release.txt', null, sha256(Buffer.from(identity))]);
  const list = rows.sort(byName).map(([name, , digest]) => `${digest}  ${name}\n`).join('');

  return { identity, list };
}

// A fetch stand-in serving one release: the raw binary, its checksum list and the list's
// detached signature by SIGNER.
function releaseAssets(target, contents = `binary for ${target}`, mutate) {
  const { binaryUrl, checksumsUrl, signatureUrl, manifestUrl } = releaseUrls(REPO, BINARY_VERSION, target);
  const { list, identity } = metadata(target, contents, mutate);
  const assets = new Map([
    [binaryUrl, Buffer.from(contents)],
    [manifestUrl, Buffer.from(identity)],
    [checksumsUrl, Buffer.from(list)],
    [signatureUrl, sign(list)],
  ]);
  const requested = [];
  const fetch = async (url) => {
    requested.push(url);

    if (!assets.has(url)) {
      throw Object.assign(new Error(`HTTP 404 fetching ${url}`), { statusCode: 404 });
    }

    return assets.get(url);
  };

  return { assets, requested, fetch, binaryUrl, checksumsUrl, signatureUrl, manifestUrl, list };
}

// The installer under test, trusting SIGNER instead of the release key.
function installFrom(options) {
  return install({ publicKey: SIGNER.publicPem, ...options });
}

test('the requested release tag is v plus the package version', () => {
  assert.equal(BINARY_VERSION, `v${pkg.version}`);
});

test('all four supported platforms map to their release targets', () => {
  for (const [platform, arch, target] of PLATFORMS) {
    assert.equal(resolveTarget(platform, arch, true), target);
  }

  assert.deepEqual(Object.values(TARGETS).sort(), PLATFORMS.map((row) => row[2]).sort());
});

test('the targets are exactly the ones the release workflow builds', () => {
  const workflow = fs.readFileSync(
    path.resolve(__dirname, '../../.github/workflows/release.yml'),
    'utf8'
  );
  const built = [...workflow.matchAll(/^\s*- target: (\S+)$/gm)].map((match) => match[1]);

  assert.deepEqual(
    built.sort(),
    Object.values(TARGETS).sort(),
    'npm TARGETS must name exactly the binaries release.yml publishes'
  );
});

test('unsupported platforms and architectures are refused by name', () => {
  for (const [platform, arch] of UNSUPPORTED) {
    assert.throws(
      () => resolveTarget(platform, arch, true),
      new RegExp(`unsupported platform/arch: ${platform}-${arch}`)
    );
  }
});

test('Linux without glibc is refused, and macOS needs none', () => {
  assert.throws(() => resolveTarget('linux', 'x64', false), /linux-x64 without glibc/);
  assert.equal(resolveTarget('darwin', 'x64', false), 'x86_64-apple-darwin');
});

test('release URLs name the exact tag, raw binary, manifest, checksum list and signature', () => {
  const base = 'https://github.com/constellation-works/canon/releases/download/v0.1.0';

  assert.deepEqual(releaseUrls(REPO, 'v0.1.0', 'x86_64-unknown-linux-gnu'), {
    asset: 'canon-x86_64-unknown-linux-gnu',
    binaryUrl: `${base}/canon-x86_64-unknown-linux-gnu`,
    checksumsUrl: `${base}/canon-checksums.txt`,
    manifestUrl: `${base}/canon-release.txt`,
    signatureUrl: `${base}/canon-checksums.txt.sig`,
  });
  assert.equal(pkg.config.canon.binaryRepo, REPO);
});

test('the embedded release key is one RSA public key', () => {
  const key = crypto.createPublicKey(RELEASE_PUBLIC_KEY);

  assert.equal(key.asymmetricKeyType, 'rsa');
  assert.equal(RELEASE_PUBLIC_KEY.match(/BEGIN PUBLIC KEY/g).length, 1);
});

test('the checksum list must name the asset exactly once, with one lowercase SHA-256', () => {
  const digest = sha256(Buffer.from('x'));
  const other = sha256(Buffer.from('y'));

  assert.equal(parseChecksums(`${other}  canon-b\n${digest}  canon-a\n`, 'canon-a'), digest);
  assert.equal(parseChecksums(`${digest}  canon-a`, 'canon-a'), digest);

  const invalid = [
    ['', /must list canon-a exactly once/],
    [`${other}  canon-b\n`, /must list canon-a exactly once/],
    [`${digest}  canon-a\n${digest}  canon-a\n`, /must list canon-a exactly once/],
    [`${digest}  canon-a\n${other}  canon-a\n`, /must list canon-a exactly once/],
    [`${digest}  canon-a.sha256\n`, /must list canon-a exactly once/],
    [`${digest.slice(1)}  canon-a\n`, /invalid SHA-256 for canon-a/],
    [`${digest.toUpperCase()}  canon-a\n`, /invalid SHA-256 for canon-a/],
    [`${digest}x  canon-a\n`, /invalid SHA-256 for canon-a/],
  ];

  for (const [text, message] of invalid) {
    assert.throws(() => parseChecksums(text, 'canon-a'), message);
  }
});

test('only a valid signature by the trusted key authenticates a list', () => {
  const list = Buffer.from('list\n');
  const verify = (data, signature, key = SIGNER.publicPem) =>
    verifySignature(data, signature, key, 'v0.1.0');

  verify(list, sign(list));
  assert.throws(() => verify(Buffer.from('list!\n'), sign(list)), /does not verify/);
  assert.throws(() => verify(list, sign(list, STRANGER)), /does not verify/);
  assert.throws(() => verify(list, sign(list), STRANGER.publicPem), /does not verify/);
  assert.throws(() => verify(list, Buffer.alloc(0)), /does not verify/);
  assert.throws(() => verify(list, Buffer.from('not a signature')), /does not verify/);
  assert.throws(() => verify(list, sign(list), 'not a key'), /does not verify/);
});

test('damaged bytes fail the digest check', () => {
  const good = Buffer.from('complete');

  verifyBinary('a', good, sha256(good));
  assert.throws(
    () => verifyBinary('a', Buffer.from('complete!'), sha256(good)),
    /SHA-256 mismatch for a/
  );
});

for (const [platform, arch, target] of PLATFORMS) {
  test(`install fetches the exact ${target} assets and installs an executable`, async (context) => {
    const binDir = path.join(scratch(context), 'binaries');
    const { requested, fetch, binaryUrl, checksumsUrl, signatureUrl, manifestUrl } = releaseAssets(target);
    const dest = await installFrom({ platform, arch, glibc: true, binDir, fetch });

    assert.deepEqual(requested, [checksumsUrl, signatureUrl, manifestUrl, binaryUrl]);
    assert.ok(binaryUrl.includes(`/releases/download/v${pkg.version}/`));
    assert.equal(dest, path.join(binDir, 'canon'));
    assert.equal(fs.readFileSync(dest, 'utf8'), `binary for ${target}`);
    assert.equal(fs.statSync(dest).mode & 0o777, 0o755);
    assert.deepEqual(filesUnder(binDir), ['canon']);
  });
}

const LINUX = { platform: 'linux', arch: 'x64', glibc: true };
const LINUX_ASSET = 'canon-x86_64-unknown-linux-gnu';

// What the signed list can get wrong, and the order of requests when it is refused.
const LEGACY = /through v0\.2\.0 lack canon-release\.txt.*build from a trusted checkout/;
const UNTRUSTED = [
  {
    name: 'a manifest changed after signing',
    mutate({ assets, manifestUrl }) {
      assets.set(manifestUrl, Buffer.from('altered'));
    },
    message: /SHA-256 mismatch for canon-release.txt/,
  },
  {
    name: 'a legacy signed list without identity',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const legacy = list.replace(/^.*  canon-release\.txt\n/m, '');
      assets.set(checksumsUrl, Buffer.from(legacy));
      assets.set(signatureUrl, sign(legacy));
    },
    message: LEGACY,
  },
  {
    name: 'a signed list with a duplicate manifest',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const twice = list + list.match(/^.*  canon-release\.txt\n/m)[0];
      assets.set(checksumsUrl, Buffer.from(twice));
      assets.set(signatureUrl, sign(twice));
    },
    message: /must list canon-release.txt exactly once/,
  },
  {
    name: 'a signed list with an extra field',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const extra = list.replace('  install.sh', '  install.sh extra');
      assets.set(checksumsUrl, Buffer.from(extra));
      assets.set(signatureUrl, sign(extra));
    },
    message: /release identity/,
  },
  {
    name: 'a tampered list',
    mutate({ assets, checksumsUrl, list }) {
      const forged = list.replace(/^[0-9a-f]{64}( {2}canon-x86_64-unknown-linux-gnu)$/m, `${'0'.repeat(64)}$1`);
      assert.notEqual(forged, list);
      assets.set(checksumsUrl, Buffer.from(forged));
    },
    message: /does not verify against the canon release signing key/,
  },
  {
    name: 'a signature by another key',
    mutate({ assets, signatureUrl, list }) {
      assets.set(signatureUrl, sign(list, STRANGER));
    },
    message: /does not verify against the canon release signing key/,
  },
  {
    name: 'a garbled signature',
    mutate({ assets, signatureUrl }) {
      assets.set(signatureUrl, Buffer.from('garbage'));
    },
    message: /does not verify against the canon release signing key/,
  },
  {
    name: 'an empty signature',
    mutate({ assets, signatureUrl }) {
      assets.set(signatureUrl, Buffer.alloc(0));
    },
    message: /does not verify against the canon release signing key/,
  },
  {
    name: 'a missing signature',
    mutate({ assets, signatureUrl }) {
      assets.delete(signatureUrl);
    },
    message: /release asset canon-checksums\.txt\.sig was not found/,
  },
  {
    name: 'a missing checksum list',
    mutate({ assets, checksumsUrl }) {
      assets.delete(checksumsUrl);
    },
    message: /release asset canon-checksums\.txt was not found/,
  },
  {
    name: 'a signed list without the asset',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const without = list.replace(/^.*canon-x86_64-unknown-linux-gnu\n/m, '');
      assets.set(checksumsUrl, Buffer.from(without));
      assets.set(signatureUrl, sign(without));
    },
    message: new RegExp(`canon-checksums\\.txt must list ${LINUX_ASSET} exactly once`),
  },
  {
    name: 'a signed list naming the asset twice',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const twice = `${list}${'a'.repeat(64)}  ${LINUX_ASSET}\n`;
      assets.set(checksumsUrl, Buffer.from(twice));
      assets.set(signatureUrl, sign(twice));
    },
    message: new RegExp(`canon-checksums\\.txt must list ${LINUX_ASSET} exactly once`),
  },
  {
    name: 'a signed list with a malformed digest',
    mutate({ assets, checksumsUrl, signatureUrl, list }) {
      const bad = list.replace(/^[0-9a-f]{64}( {2}canon-x86_64-unknown-linux-gnu)$/m, 'xyz$1');
      assets.set(checksumsUrl, Buffer.from(bad));
      assets.set(signatureUrl, sign(bad));
    },
    message: /invalid SHA-256 for canon-x86_64-unknown-linux-gnu/,
  },
];

for (const [name, change] of [
  ['another release tag', (text) => text.replace(BINARY_VERSION, 'v99.88.77')],
  ['another product', (text) => text.replace(' canon ', ' other ')],
  ['another target', (text) => text.replace(' x86_64-unknown-linux-gnu ', ' other ')],
  ['missing identity', (text) => text.slice(text.indexOf('\n') + 1)],
  ['duplicate identity', (text) => text + text.split('\n')[1] + '\n'],
  ['a different filename', (text) => text.replace('install.sh', 'setup.sh')],
  ['a missing sibling', (text) => text.replace(/^canon-aarch64-apple-darwin .*\n/m, '')],
  ['an extra asset', (text) => text + `other portable ${'a'.repeat(64)}\n`],
  ['reordered rows', (text) => text.replace(/\n(.+)\n(.+)\n/, '\n$2\n$1\n')],
  ['CRLF endings', (text) => text.replaceAll('\n', '\r\n')],
  ['extra whitespace', (text) => text.replace(' portable ', '  portable ')],
  ['no final newline', (text) => text.slice(0, -1)],
  ['different digest', (text) => text.replace(/[a-f0-9]{64}/, '0'.repeat(64))],
]) {
  test(`install refuses signed metadata with ${name} and preserves the prior binary`, async (context) => {
    const binDir = scratch(context);
    const dest = path.join(binDir, 'canon');
    fs.writeFileSync(dest, 'prior');
    const release = releaseAssets('x86_64-unknown-linux-gnu', 'binary', change);
    await assert.rejects(installFrom({ ...LINUX, binDir, fetch: release.fetch }), /release identity/);
    assert.ok(!release.requested.includes(release.binaryUrl));
    assert.equal(fs.readFileSync(dest, 'utf8'), 'prior');
  });
}

for (const untrusted of UNTRUSTED) {
  test(`install refuses ${untrusted.name}, downloads no binary and installs nothing`, async (context) => {
    const binDir = path.join(scratch(context), 'binaries');
    const release = releaseAssets('x86_64-unknown-linux-gnu');
    untrusted.mutate(release);

    await assert.rejects(installFrom({ ...LINUX, binDir, fetch: release.fetch }), untrusted.message);
    assert.ok(!release.requested.includes(release.binaryUrl), 'the binary is never fetched');
    assert.deepEqual(filesUnder(binDir), []);
  });
}

test('install trusts the embedded release key by default, not the test signer', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const { fetch } = releaseAssets('x86_64-unknown-linux-gnu');

  await assert.rejects(
    install({ ...LINUX, binDir, fetch }),
    /does not verify against the canon release signing key/
  );
  assert.deepEqual(filesUnder(binDir), []);
});

test('install refuses a binary that does not match the signed digest and installs nothing', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const { assets, fetch, binaryUrl } = releaseAssets('x86_64-unknown-linux-gnu');
  assets.set(binaryUrl, Buffer.from('damaged bytes'));

  await assert.rejects(
    installFrom({ ...LINUX, binDir, fetch }),
    /SHA-256 mismatch for canon-x86_64-unknown-linux-gnu/
  );
  assert.deepEqual(filesUnder(binDir), []);
});

test('a refused reinstall keeps the previous binary', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  fs.mkdirSync(binDir);
  fs.writeFileSync(path.join(binDir, 'canon'), 'previous binary');
  const { assets, fetch, binaryUrl } = releaseAssets('x86_64-apple-darwin');
  assets.set(binaryUrl, Buffer.from('damaged bytes'));

  await assert.rejects(installFrom({ platform: 'darwin', arch: 'x64', binDir, fetch }), /mismatch/);
  assert.equal(fs.readFileSync(path.join(binDir, 'canon'), 'utf8'), 'previous binary');
  assert.deepEqual(filesUnder(binDir), ['canon']);
});

test('install names a missing binary with its URL', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const noBinary = releaseAssets('x86_64-apple-darwin');
  noBinary.assets.delete(noBinary.binaryUrl);

  await assert.rejects(
    installFrom({ platform: 'darwin', arch: 'x64', binDir, fetch: noBinary.fetch }),
    new RegExp(`release asset canon-x86_64-apple-darwin was not found at ${noBinary.binaryUrl}`)
  );
  assert.deepEqual(filesUnder(binDir), []);
});

test('install refuses a version that is not a plain release tag', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const fetch = async () => assert.fail('no request expected');

  for (const version of ['0.1.0', 'v0.1', 'v0.1.0-rc.1', 'latest', 'v00.1.0']) {
    await assert.rejects(
      install({ platform: 'linux', arch: 'x64', glibc: true, version, binDir, fetch }),
      /invalid release version/
    );
  }
});

test('install refuses an unsupported platform before any request', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const fetch = async () => assert.fail('no request expected');

  for (const [platform, arch] of UNSUPPORTED) {
    await assert.rejects(
      install({ platform, arch, glibc: true, binDir, fetch }),
      /unsupported platform\/arch/
    );
  }

  assert.deepEqual(filesUnder(binDir), []);
});

// Real filesystem calls, except that the named one fails part way.
function failingFs(operation, failure) {
  const faults = {
    writeFileSync(descriptor, contents) {
      fs.writeFileSync(descriptor, contents.subarray(0, 4));
      throw failure;
    },
    renameSync() {
      throw failure;
    },
  };

  return { ...fs, [operation]: faults[operation] };
}

for (const operation of ['writeFileSync', 'renameSync']) {
  test(`a failed ${operation} leaves no partial binary and keeps the previous one`, (context) => {
    const binDir = scratch(context);
    const dest = path.join(binDir, 'canon');
    const failure = Object.assign(new Error('no space left on device'), { code: 'ENOSPC' });
    const attempt = () =>
      installBinary(Buffer.from('complete binary'), dest, failingFs(operation, failure));

    assert.throws(attempt, failure);
    assert.deepEqual(filesUnder(binDir), []);

    fs.writeFileSync(dest, 'previous binary');
    assert.throws(attempt, failure);
    assert.equal(fs.readFileSync(dest, 'utf8'), 'previous binary');
    assert.deepEqual(filesUnder(binDir), ['canon']);
  });
}

// End to end: run the real postinstall entry point against a loopback server. The preload
// replaces only the transport, the reported platform, the retry backoff and the public key the
// signature is checked against (the real key has no private half here), so the production code
// carries no download or trust bypass.
async function postinstall(context, { platform, arch, glibc = true, handler, env = {}, timeout = 15000 }) {
  const root = scratch(context, 'canon-npm-postinstall-');
  fs.mkdirSync(path.join(root, 'scripts'));
  fs.copyFileSync(INSTALLER, path.join(root, 'scripts/install-binary.js'));
  fs.writeFileSync(path.join(root, 'package.json'), JSON.stringify(pkg));

  const requests = [];
  const server = http.createServer((request, response) => {
    requests.push(request.url);
    handler(request, response, requests.length - 1);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  context.after(() => new Promise((resolve) => server.close(resolve)));

  const header = glibc ? { glibcVersionRuntime: '2.35' } : {};
  fs.writeFileSync(
    path.join(root, 'transport.cjs'),
    `
const https = require('node:https');
const http = require('node:http');
Object.defineProperty(process, 'platform', { value: ${JSON.stringify(platform)} });
Object.defineProperty(process, 'arch', { value: ${JSON.stringify(arch)} });
process.report.getReport = () => ({ header: ${JSON.stringify(header)} });
https.get = (url, options, callback) => {
  const parsed = new URL(url);
  if (parsed.protocol !== 'https:') throw new Error('not an HTTPS request: ' + url);
  const local = 'http://127.0.0.1:${server.address().port}/' + parsed.hostname + parsed.pathname;
  return http.get(local, options, callback);
};
const crypto = require('node:crypto');
const verify = crypto.verify;
crypto.verify = (algorithm, data, key, signature) =>
  verify(algorithm, data, ${JSON.stringify(SIGNER.publicPem)}, signature);
const originalTimeout = global.setTimeout;
global.setTimeout = (fn, delay, ...args) =>
  originalTimeout(fn, [4000, 8000, 16000].includes(delay) ? 0 : delay, ...args);
`
  );

  const childEnv = {
    ...process.env,
    HOME: root,
    TMPDIR: root,
    NODE_OPTIONS: '',
    CANON_BINARY: '',
    CANON_SKIP_DOWNLOAD: '',
    ...env,
  };
  let outcome;

  try {
    outcome = await promisify(execFile)(
      process.execPath,
      ['--require', path.join(root, 'transport.cjs'), path.join(root, 'scripts/install-binary.js')],
      { env: childEnv, timeout }
    );
  } catch (err) {
    outcome = err;
  }

  return {
    requests,
    outcome,
    binDir: path.join(root, 'binaries'),
    installed: path.join(root, 'binaries/canon'),
  };
}

// Serves one signed release. `list` replaces the checksum list text, `signer` signs it,
// `signature` replaces the signature bytes and `tamper` the binary bytes.
function serveRelease(target, contents, options = {}) {
  const { list, signer = SIGNER, signature, tamper, redirect, mutate } = options;
  const asset = `canon-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const release = metadata(target, contents, mutate);
  const text = list ?? release.list;

  return (request, response) => {
    if (request.url === `${prefix}canon-release.txt`) return response.end(release.identity);
    if (request.url === `${prefix}canon-checksums.txt`) return response.end(text);
    if (request.url === `${prefix}canon-checksums.txt.sig`) {
      return response.end(signature ?? sign(text, signer));
    }

    if (request.url === `${prefix}${asset}` && redirect) {
      response.writeHead(302, { location: redirect });
      return response.end();
    }

    const blob = '/release-assets.githubusercontent.com/blob/1';

    if (request.url === `${prefix}${asset}` || request.url === blob) {
      return response.end(tamper ?? contents);
    }

    response.writeHead(404);
    return response.end('missing');
  };
}

for (const [platform, arch, target] of PLATFORMS) {
  test(`postinstall for ${platform}-${arch} follows the redirect to ${target}`, async (context) => {
    const redirect = 'https://release-assets.githubusercontent.com/blob/1';
    const { requests, outcome, installed } = await postinstall(context, {
      platform,
      arch,
      handler: serveRelease(target, `binary for ${target}`, { redirect }),
    });
    const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/canon-${target}`;

    assert.equal(outcome.code, undefined, outcome.stderr);
    assert.equal(outcome.stdout, '');
    assert.equal(fs.readFileSync(installed, 'utf8'), `binary for ${target}`);
    assert.equal(fs.statSync(installed).mode & 0o777, 0o755);
    const release = `/github.com/${REPO}/releases/download/v${pkg.version}/`;

    assert.deepEqual(requests, [
      `${release}canon-checksums.txt`,
      `${release}canon-checksums.txt.sig`,
      `${release}canon-release.txt`,
      prefix,
      '/release-assets.githubusercontent.com/blob/1',
    ]);
  });
}

test('postinstall follows a redirect with an unfinished response body', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `canon-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const redirect = 'https://release-assets.githubusercontent.com/blob/1';
  const serve = serveRelease(target, 'binary');
  const { requests, outcome, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}`) {
        response.writeHead(302, { location: redirect });
        response.write('unfinished redirect body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr || outcome.message);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.deepEqual(requests, [
    `${prefix}canon-checksums.txt`,
    `${prefix}canon-checksums.txt.sig`,
    `${prefix}canon-release.txt`,
    `${prefix}${asset}`,
    '/release-assets.githubusercontent.com/blob/1',
  ]);
});

test('postinstall handles an unfinished permanent error body without retrying', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `canon-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const serve = serveRelease(target, 'binary');
  const { requests, outcome, binDir } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}`) {
        response.writeHead(404);
        response.write('unfinished error body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, 1, outcome.stderr || outcome.message);
  assert.equal(outcome.killed, false, 'permanent errors settle before the process timeout');
  assert.match(outcome.stderr, /release asset canon-x86_64-unknown-linux-gnu was not found/);
  assert.equal(requests.length, 4, 'a permanent 404 is not retried');
  assert.deepEqual(filesUnder(binDir), []);
});

test('postinstall retries an unfinished transient error body', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `canon-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const serve = serveRelease(target, 'binary');
  let failedOnce = false;
  const { requests, outcome, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}` && !failedOnce) {
        failedOnce = true;
        response.writeHead(503);
        response.write('unfinished transient error body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr || outcome.message);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.equal(requests.length, 5, 'the 503 is retried before installation');
});

const UNSIGNED_LIST = metadata('x86_64-unknown-linux-gnu', 'binary').list;
const NO_ASSET_LIST = UNSIGNED_LIST.replace(/^.*canon-x86_64-unknown-linux-gnu\n/m, '');

const REFUSED = [
  {
    name: 'a valid signature for another release',
    release: { mutate: (text) => text.replace(BINARY_VERSION, 'v99.88.77') },
    message: /release identity/,
    requests: 3,
  },
  {
    name: 'damaged bytes',
    release: { tamper: 'binary-damaged' },
    message: /SHA-256 mismatch for canon-x86_64-unknown-linux-gnu/,
    requests: 4,
  },
  {
    name: 'a signature by another key',
    release: { signer: STRANGER },
    message: /does not verify against the canon release signing key/,
    requests: 2,
  },
  {
    name: 'a garbled signature',
    release: { signature: Buffer.from('garbage') },
    message: /does not verify against the canon release signing key/,
    requests: 2,
  },
  {
    name: 'a list changed after signing',
    release: { signature: sign(UNSIGNED_LIST), list: UNSIGNED_LIST.replace('a', 'b') },
    message: /does not verify against the canon release signing key/,
    requests: 2,
  },
  {
    name: 'a signed list without the asset',
    release: { list: NO_ASSET_LIST },
    message: /canon-checksums\.txt must list canon-x86_64-unknown-linux-gnu exactly once/,
    requests: 2,
  },
  {
    name: 'a signed list naming the asset twice',
    release: { list: `${UNSIGNED_LIST}${UNSIGNED_LIST}` },
    message: /canon-checksums\.txt must list canon-x86_64-unknown-linux-gnu exactly once/,
    requests: 2,
  },
  {
    name: 'an oversized checksum list',
    release: { list: 'a'.repeat(70000) },
    message: /is larger than 65536 bytes/,
    requests: 1,
  },
  {
    name: 'a redirect away from HTTPS',
    release: { redirect: 'http://release-assets.githubusercontent.com/blob/1' },
    message: /redirected to a non-HTTPS URL/,
    requests: 4,
  },
  {
    name: 'a redirect loop',
    release: {
      redirect:
        `https://github.com/${REPO}/releases/download/v${pkg.version}/` +
        'canon-x86_64-unknown-linux-gnu',
    },
    message: /too many redirects/,
    requests: 9,
  },
];

for (const refused of REFUSED) {
  test(`postinstall refuses ${refused.name} and installs nothing`, async (context) => {
    const { requests, outcome, binDir } = await postinstall(context, {
      platform: 'linux',
      arch: 'x64',
      handler: serveRelease('x86_64-unknown-linux-gnu', 'binary', refused.release),
    });

    assert.equal(outcome.code, 1);
    assert.match(outcome.stderr, refused.message);
    assert.equal(requests.length, refused.requests);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

for (const [name, requestsBefore] of [
  ['canon-checksums.txt', 1],
  ['canon-checksums.txt.sig', 2],
  ['canon-release.txt', 3],
  ['canon-aarch64-apple-darwin', 4],
]) {
  test(`postinstall fails on a missing ${name} without retrying`, async (context) => {
    const serve = serveRelease('aarch64-apple-darwin', 'binary');
    const { outcome, requests, binDir } = await postinstall(context, {
      platform: 'darwin',
      arch: 'arm64',
      handler: (request, response) => {
        if (request.url.endsWith(`/${name}`)) return response.writeHead(404).end('missing');

        return serve(request, response);
      },
    });

    assert.equal(outcome.code, 1);
    assert.ok(outcome.stderr.includes(`release asset ${name} was not found`), outcome.stderr);
    if (name === 'canon-release.txt') assert.match(outcome.stderr, LEGACY);
    assert.equal(requests.length, requestsBefore, 'a permanent 404 is not retried');
    assert.deepEqual(filesUnder(binDir), []);
  });
}

for (const [platform, arch, glibc] of [
  ['win32', 'x64', true],
  ['linux', 'ia32', true],
  ['linux', 'x64', false],
]) {
  const name = `${platform}-${arch}${glibc ? '' : ' without glibc'}`;

  test(`postinstall refuses ${name} without a request`, async (context) => {
    const { requests, outcome, binDir } = await postinstall(context, {
      platform,
      arch,
      glibc,
      handler: (request, response) => response.end(),
    });

    assert.equal(outcome.code, 1);
    assert.match(outcome.stderr, /unsupported platform/);
    assert.equal(requests.length, 0);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

test('postinstall retries transient failures and a cut-off body, then installs', async (context) => {
  const serve = serveRelease('aarch64-unknown-linux-gnu', 'binary');
  const { outcome, requests, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'arm64',
    handler: (request, response, index) => {
      if (index === 0) return response.writeHead(503).end('busy');
      if (index === 1) return request.socket.destroy();

      if (index === 5) {
        response.writeHead(200, { 'content-length': '6' });
        return response.write('bin', () => request.socket.destroy());
      }

      return serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.equal(requests.length, 7);
});

test('postinstall gives up after four attempts and installs nothing', async (context) => {
  const { outcome, requests, binDir } = await postinstall(context, {
    platform: 'darwin',
    arch: 'x64',
    handler: (request, response) => response.writeHead(500).end('broken'),
  });

  assert.equal(outcome.code, 1);
  assert.match(outcome.stderr, /HTTP 500/);
  assert.equal(requests.length, 4);
  assert.deepEqual(filesUnder(binDir), []);
});

for (const env of [{ CANON_SKIP_DOWNLOAD: '1' }, { CANON_BINARY: '/local/canon' }]) {
  test(`postinstall skips the download under ${Object.keys(env)[0]}`, async (context) => {
    const { outcome, requests, binDir } = await postinstall(context, {
      platform: 'linux',
      arch: 'x64',
      env,
      handler: (request, response) => response.end(),
    });

    assert.equal(outcome.code, undefined, outcome.stderr);
    assert.match(outcome.stderr, /skipping binary download/);
    assert.equal(requests.length, 0);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

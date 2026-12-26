# Installing the native companion

Diligent's Node skill works on its own for scope, applicability, the gate and the report. The automated stages (browser capture, accessibility checks, network checks, inventory and sampling) need the companion binary `diligent-rs`. On first use the CLI downloads and installs it for you; this guide covers that behaviour and the manual alternative.

The public repository `Simple-Cortex/diligent` carries the Rust source and the workflow that builds the binary, so you can either download a release asset or build it yourself. The release version equals the git tag without its leading `v`, and the workflow refuses to publish a binary whose `--version` differs from the tag. The npm package does not contain the binary or the Rust source.

## Automatic install

The first command that needs the engine (`diligent audit`, `diligent gate`, `diligent rules validate`, or `diligent engine install`) does this when no engine is found:

1. It prints `diligent: installing the engine diligent-rs <version> for <target> (one time) from <url>`.
2. It downloads the archive for this package's version and `SHA256SUMS` from the public Release over HTTPS (no "latest" lookup, redirects only to https, 100 MB cap, timeout).
3. It refuses unless the Ed25519 signature `SHA256SUMS.sig` verifies `SHA256SUMS` under the public key shipped in `keys/release-signing-ed25519.pub.pem`, the archive's SHA-256 matches its `SHA256SUMS` line, and every tar entry is a regular file or directory inside the archive with exactly one `diligent-rs` binary (plain ustar only; pax extended headers are refused). Nothing is written before all of these checks pass.
4. It writes the binary into a temporary directory, runs `diligent-rs --version`, requires the package version, and renames it into `${XDG_DATA_HOME:-$HOME/.local/share}/diligent/engine/<version>/diligent-rs`.
5. It prints `diligent: engine installed at <path>` and carries on.

If anything fails, the command prints the reason, points back to this guide and falls back exactly as it does without an engine; a failed download never fails a command that works without the engine. `diligent engine status` shows what resolves, and `diligent engine install --force` reinstalls. Set `DILIGENT_AUTO_INSTALL=0` (or `DILIGENT_ENGINE=node`) to turn the download off. `DILIGENT_ENGINE=node` also stops the binary doing any command's work, so `diligent audit`, which has no Node path, exits 3. A set `DILIGENT_RS_BIN` is never replaced. `--help`, `--version` and `init` never download. The signature ties `SHA256SUMS` to the maintainer's release key, so a changed archive or a changed `SHA256SUMS` is refused. After a failed automatic attempt the CLI waits an hour before trying again; `diligent engine install` retries at once. Releases before 0.3.1 are unsigned and are never installed by this version.

Supported: macOS Apple silicon (`aarch64-apple-darwin`), macOS Intel (`x86_64-apple-darwin`) and Linux x86-64 (`x86_64-unknown-linux-gnu`). On Windows and Linux arm64 no download is attempted; build from source (see the end of this guide).

## 1. Download by hand

The release workflow in the public repository builds each platform in CI when a version tag is pushed. It attaches one archive per platform and a `SHA256SUMS` file to a draft release that a person reviews and publishes:

| Platform | Archive |
| --- | --- |
| macOS, Apple silicon | `diligent-rs-<version>-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `diligent-rs-<version>-x86_64-apple-darwin.tar.gz` |
| Linux, x86-64 (glibc) | `diligent-rs-<version>-x86_64-unknown-linux-gnu.tar.gz` |

The binary supports macOS and Linux only. Windows is not built and not supported.

## 2. Verify

First check the signature on `SHA256SUMS`. Download `SHA256SUMS` and `SHA256SUMS.sig` next to the archive, then run this from a copy of the skill (it prints `true` when the signature is good):

```
node -e "const c=require('crypto'),f=require('fs');console.log(c.verify(null,f.readFileSync('SHA256SUMS'),c.createPublicKey(f.readFileSync('keys/release-signing-ed25519.pub.pem')),Buffer.from(f.readFileSync('SHA256SUMS.sig','utf8').trim(),'base64')))"
```

With OpenSSL 3 the equivalent is `openssl pkeyutl -verify -pubin -inkey keys/release-signing-ed25519.pub.pem -rawin -in SHA256SUMS -sigfile <(base64 -d SHA256SUMS.sig)`. Releases before 0.3.1 have no signature. Then check the archive against `SHA256SUMS`:

Download the archive and `SHA256SUMS` into one folder, then check the archive you have:

```
shasum -a 256 -c SHA256SUMS --ignore-missing      # macOS
sha256sum -c SHA256SUMS --ignore-missing          # Linux
```

Do not run a binary whose checksum does not match. Each archive holds the binary, the project `LICENSE`, and `licenses/axe-core/` with the notice and MPL-2.0 text for the vendored axe-core bundle.

## 3. Place it

Unpack and either put `diligent-rs` on your `PATH`, or point to it:

```
tar -xzf diligent-rs-<version>-<target>.tar.gz
export DILIGENT_RS_BIN="$PWD/diligent-rs-<version>-<target>/diligent-rs"
```

Check it: `diligent-rs --version` prints the version and `diligent-rs protocol-version` prints `1`. On macOS a downloaded binary may need `xattr -d com.apple.quarantine <path>` once, because the binary is not notarized.

## 4. Chrome

Browser capture drives a local Chrome or Chromium over the DevTools Protocol. The binary finds Chrome from `--chrome-path`, then `DILIGENT_CHROME`, then common install paths. Where Chrome cannot create its sandbox (some containers), set `DILIGENT_CHROME_NO_SANDBOX=1`.

```
export DILIGENT_CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
```

## 5. What the skill does and does not do

It looks for the binary at `DILIGENT_RS_BIN`, then on `PATH`, then in the managed install. If none is found it installs the matching one once (see Automatic install) unless you opted out. When nothing can be installed, the automated stages say so and stop; `init`, `status`, `gate` and `report` keep working. It never updates a binary in place (each skill version gets its own directory), and it never runs one whose protocol major version is not 1.

## Building from source

From a clone of the public repository, `cargo build --release -p diligent-cli --locked` produces `target/release/diligent-rs`. Rust 1.85 or newer is needed. A source build is not checksum-verified against a release, so prefer the release archive when you can.

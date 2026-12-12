# Packaging the Cel toolchain for Windows and Linux

Build the Cel toolchain itself from source, assemble the Windows or Linux distribution, and verify the resulting archive. This guide lists the dependencies for the packaging host and for the machines that run the release.

---

## Packaging host requirements

### Windows (`x86_64-pc-windows-msvc`)

| Dependency | Requirement | Installation |
| --- | --- | --- |
| Rust toolchain | `rustup` and stable `rustc` and `cargo` versions that support the workspace and lockfile | After installing Rust, run `rustup target add x86_64-pc-windows-msvc`. |
| C/C++ linker tools | Visual Studio 2022 Build Tools with **Desktop development with C++** and the Windows 10 or 11 SDK | The Visual Studio Installer supplies `link.exe`, `lib.exe` and the system libraries. |
| Shell | PowerShell 5.1 or later, included with Windows | Provides `Compress-Archive` and `Get-FileHash`. |
| Clang (optional) | LLVM `clang` to verify native AOT artifacts from `cel build` | Run `winget install LLVM.LLVM` or set `CEL_CLANG` to the compiler path. |

> For an offline build with `-Offline`, populate the Cargo cache while network access is available by running `cargo fetch --locked --target x86_64-pc-windows-msvc`.

---

### Linux (`x86_64-unknown-linux-gnu` or `aarch64-unknown-linux-gnu`)

| Dependency | Requirement | Installation |
| --- | --- | --- |
| Rust toolchain | `rustup` and stable `rustc` and `cargo` versions that support the workspace and lockfile | Install the selected Rust target and its host linker tools. |
| C compiler and system linker | `gcc` or `clang` plus the libc development headers | Debian/Ubuntu users can run `sudo apt update && sudo apt install -y build-essential pkg-config`. On RHEL, Rocky or Fedora, run `sudo dnf groupinstall -y "Development Tools"`. |
| Archiving and checksum tools | `tar`, `gzip` and `sha256sum` or `shasum` | These are usually present. On an apt-based system, install missing tools with `apt install -y tar gzip coreutils`. |
| Clang (optional) | Required to verify native AOT builds with `cel build` | On Debian/Ubuntu use `sudo apt install -y clang`. On Fedora/Rocky use `sudo dnf install -y clang`. |

- For glibc compatibility with newer production systems, build on an older baseline distribution, such as an Ubuntu 22.04 LTS, Debian 12 or Rocky Linux 9 container. For a fully static package without a glibc dependency, install `musl-tools`, add the Rust target with `rustup target add x86_64-unknown-linux-musl`, then pass `--target x86_64-unknown-linux-musl`.
- For ARM64, pass `--target aarch64-unknown-linux-gnu` on an ARM64 Linux host, or configure the `aarch64-linux-gnu-gcc` cross-linker.

---

## Run the packaging scripts

### Windows archives (.zip and .zip.sha256)

```powershell
# Build, run the tests/stdlib smoke tests, and collect third-party notices
.\scripts\release-windows.ps1

# Replace earlier artifacts and choose an output directory
.\scripts\release-windows.ps1 -Clean -OutputDirectory dist

# Build offline and skip the smoke tests
.\scripts\release-windows.ps1 -Clean -Offline -SkipTests
```

> The repository also provides `scripts/package-windows-candidate.ps1`, a strictly offline script used to collect evidence when validating a release candidate.

### Linux archives (.tar.gz and .tar.gz.sha256)

```bash
chmod +x scripts/release-linux.sh

# Build for the default x86_64-unknown-linux-gnu target and run the tests/stdlib smoke tests
./scripts/release-linux.sh

# Replace earlier artifacts and choose an output directory
./scripts/release-linux.sh --clean --out dist

# Build for ARM64 or musl
./scripts/release-linux.sh --clean --target aarch64-unknown-linux-gnu
./scripts/release-linux.sh --clean --target x86_64-unknown-linux-musl

# Build offline and skip tests on the host when cross-compiling
./scripts/release-linux.sh --clean --offline --skip-tests
```

---

## Distribution contents

The x64 Windows archive is named `cel-<version>-windows-x64.zip`. The x64 Linux archive is `cel-<version>-linux-x64.tar.gz`. They share the following structure after extraction.

```text
cel-<version>-<platform>/
├── cel(.exe)                    # Frontend, managed execution, project and deployment tools, embedded standard library
├── cel-noded(.exe)              # Distributed node discovery daemon
├── lib/
│   └── cel_value_runtime.lib    # Static AOT value runtime (libcel_value_runtime.a on Linux)
├── stdlib/                      # .cer sources for browsing, checking and generating documentation
│   ├── README.md
│   └── std/*.cer
├── examples/
│   └── http-service/
│       ├── main.cer             # Ready-to-run reference HTTP service
│       └── service.conf
├── README.md                    # Usage and deployment instructions
├── BUILD-INFO.json              # Version, target, rustc/cargo versions, Cargo.lock SHA-256
├── THIRD-PARTY-NOTICES.txt      # Dependency and license notices (Windows also includes licenses/)
└── SHA256SUMS.txt               # SHA-256 checksums for the package contents
```

> The repository retains the older `celc` compiler for low-level `emit-mir` and `emit-llvm` debugging. The distribution provides its build and execution commands through `cel`. The bundled `stdlib/` sources support editor features such as go-to-definition and source browsing. The runtime also embeds its standard library.

---

## Deployment host requirements

| Use | Windows target | Linux target |
| --- | --- | --- |
| JIT or VM execution, single-file .cpl packages, `cel test`, `cel shell` and services | Windows x64 and the Microsoft Visual C++ Redistributable (`VCRUNTIME140.dll`) | glibc at least as new as on the build host. A fully static musl build has no external runtime dependencies. |
| Native AOT compilation into a standalone executable with `cel build` | Additionally requires `clang`, the MSVC linker and the Windows SDK | Additionally requires `clang` and a system linker such as `ld` or `lld`. |

> The build embeds the registered .cer standard-library modules for this version into `cel`. A deployment host can run programs that use these modules directly. The `stdlib/` sources in the distribution are provided for readers and development tools. See the [module registry and embedding implementation](../../src/celc-project/src/lib.rs).

---

## Verify the release before shipping

```powershell
# Inspect the Windows archive hash, check the version, and run the standard library tests
Get-FileHash .\target\release-dist\cel-*-windows-x64.zip -Algorithm SHA256
.\target\release-dist\cel-*-windows-x64\cel.exe --version
.\target\release-dist\cel-*-windows-x64\cel.exe test tests/stdlib
```

```bash
# Verify the Linux archive checksum, extract it, and check its version
cd target/release-dist
sha256sum -c cel-*-linux-x64.tar.gz.sha256
tar -xzf cel-*-linux-x64.tar.gz
./cel-*-linux-x64/cel --version
```

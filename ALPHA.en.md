[日本語](ALPHA.md) | English

# ALPHA.md — Guide to the Kasane (ksn) public alpha 0.1.0-alpha.1

> This is an alpha release. The language specification, the standard library and the tools may change in incompatible ways during the alpha (the rule while the version is `0.x`; see the compatibility row in chapter 10 of the spec). Edition 1 will be frozen (5.4.1, "Scope of Edition 1") only after we have heard from alpha users.

## 1. What is Kasane?

Kasane is "a contract-oriented systems language in which an LLM writes and a machine verifies" (Implementation plan 1.1). A human reads only three things: function headers (the `uses` / `panics` contracts), `test` definitions, and the public API. For bodies, the checker guarantees types, borrows and effects. The toolchain is a single binary `ksn` written in Rust, and it runs on a Linux x86_64 host. Source extensions are `.ksn` (the canonical form, without comments) and `.ksnr` (with comments, the Rust-subset input language humans write; `tests/ksnr_roundtrip.py --strict` checks that translating it back gives a `.ksn` that matches byte for byte). A published package ships only `.ksn`. The older `.ksnh` (a `.ksn` with comment lines) is deprecated and, together with `ksn strip` and `ksn sync`, is removed in the next release (the repository's `.ksnh` files have been moved to `.ksnr`).

## 2. Requirements

- Host OS: Linux (x86_64). macOS is not supported. Development on a Windows host is not supported either, but cross-compiling from Linux to Windows is possible.
- This binary release (`ksn-<version>-x86_64-linux-gnu.tar.gz`): runs on x86_64 Linux with glibc 2.30 or later (for `ksn` itself, the targets checked are current Debian 12, Debian 13 and Arch; the required glibc version is written in `REQUIRES.txt` in the tarball). LLVM and the linker (lld) are inside the executable, so clang, ld and LLVM are not needed. The only shared libraries are glibc's `libc` / `libm` / `libpthread` / `libdl`.
- C development files on the user's machine (the crt object files and libgcc), which `ksn build` (native generation) uses:
- Environments that can run an executable built with `ksn build --release` are limited to Linux 6.7 or later. Just before start-up the executable applies Landlock ABI 4 (which narrows TCP ports; introduced in Linux 6.7) and seccomp to itself, and on a kernel without ABI 4 it stops with exit code 101 (the sandbox is not weakened). On Debian 12 (kernel 6.1) and Ubuntu 22.04 (5.15) `ksn` itself runs but the release executables it produces do not start (Debian 13 and Ubuntu 24.04 or later are fine). `ksn check` / `test` / `run` (VM) are not affected.
  - Debian / Ubuntu: `sudo apt install libc6-dev libgcc-12-dev` (Debian 12. On Debian 13 it is `libgcc-14-dev`. Installing `gcc` brings in everything.)
  - Arch: `sudo pacman -S gcc glibc` (`gcc` provides crtbeginS.o and libgcc in `/usr/lib/gcc/x86_64-pc-linux-gnu/<version>/`)
  - If something is missing, `ksn build` fails and shows the missing file and the package to install. `ksn check` / `test` / `run` do not need these.
- To build from source yourself: Rust (cargo), clang or gcc, Python 3.10 or later, and git. The default build with native generation also needs the LLVM 20 development files and the zlib/zstd development files ("Requirements" in the README).

## 3. Installation (steps we actually verified)

Download the tarball (`ksn-<version>-x86_64-linux-gnu.tar.gz`) from the GitHub Release and extract it. `ksn` itself runs on Arch Linux and Debian 12 or later (the required glibc is 2.30 or later). Executables built with `ksn build --release` run only on Linux 6.7 or later (section 2).
Extract the tarball and put `ksn` on your PATH. The licenses are `LICENSE-MIT` / `LICENSE-APACHE`, the bundled third-party licenses are in `THIRD_PARTY_LICENSES`, and integrity is checked with `SHA256SUMS`.

```bash
# ksn を PATH に置く（例）
tar xzf ksn-<版>-x86_64-linux-gnu.tar.gz
cd ksn-<版>-x86_64-linux-gnu
# ksn 単体で動作します（標準ライブラリは実行体に埋め込まれています）
mkdir -p "$HOME/.local/opt" && cp -r . "$HOME/.local/opt/ksn"
ln -sf "$HOME/.local/opt/ksn/ksn" "$HOME/.local/bin/ksn"
export PATH="$HOME/.local/bin:$PATH"

# キャッシュは既定で ~/.ksn/cache（自分だけが書ける 0700 のディレクトリ）に置かれます。
# KSN_CACHE_DIR で変える場合も、ほかの利用者が書き込める場所（/tmp など）は避けてください。

ksn --version   # ksn 0.1.0
```

(In the block above, `<版>` stands for `<version>`. By default the cache is placed in `~/.ksn/cache`, a 0700 directory writable only by you. If you change it with `KSN_CACHE_DIR`, avoid places other users can write to, such as `/tmp`.)

Run the `ksn` command inside a package (a place with `kasane.toml`). It also finds the package by walking up from a subdirectory.

## 4. 10-minute tutorial

### 4.1 Create a package

```bash
mkdir -p /tmp/alpha_try && cd /tmp/alpha_try
ksn new hello && cd hello
```

Generated files: `kasane.toml`, `kasane.lock`, `src/hello.ksn`.

### 4.2 Write code (a function using `uses` / `panics`, and a test)

Rewrite `src/hello.ksn` as follows.

```kasane
fn hello.double(n: i32) -> i32 uses [] panics never
    (core.num.Wrapping.new(n) + core.num.Wrapping.new(n)).get()
end hello.double

fn hello.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    std.io.print_line("double: 4")?
    Ok(())
end hello.main

test hello.double.test_basic
    core.check.eq(hello.double(2i32), 4i32)
end hello.double.test_basic
```

- `uses [...]` declares side effects (console output, allocation, and so on).
- `panics never` guarantees that the function does not panic (expressions that can panic, such as the index `a[i]` or integer `+`, are not allowed). Deadlock detection (exit code 101), resource exhaustion, and the call-depth limit (exit code 102) are outside this guarantee.
- `?` propagates a `Result` failure to the caller.

### 4.3 Check, format, run

```bash
ksn fmt        # 正規形へ整える（書き方は 1 通り）
ksn check      # 診断 0 件なら何も出力しない
ksn test       # テストを実行
ksn run        # 実行 (既定は VM。--engine=tree で木走査)
```

(The comments above say: `ksn fmt` formats into the canonical form (one canonical form); `ksn check` prints nothing when there are 0 diagnostics; `ksn test` runs the tests; `ksn run` runs the program (the default is the VM; `--engine=tree` selects the tree walker).)

Output of `ksn test`: `test hello.double.test_basic ... ok` / `1 passed; 0 failed`.
Output of `ksn run`: `double: 4`.

A file that differs from the output of `ksn fmt` gets E0020 (not formatted). Other errors are reported at the same time, so format with `ksn fmt` first and then fix the rest.

### 4.4 Build and run a native executable

```bash
ksn build --release
./target/release/hello
```

Output: `double: 4`. At the end of the build, `built: target/release/hello (native)` shows where the executable is.

## 5. Where the documentation is

- Cheat sheet (a list of how to write things, with error examples such as E0042 and the correct forms): `docs/en/cheatsheet.md` (Japanese: `チートシート.md`)
- Grammar: `spec/grammar.ebnf`; standard library API: `spec/stdlib/`
- Tutorial (three worked examples): `docs/en/tutorial.md`
- Known limitations: `docs/en/known-limitations.md`
- Explanation of diagnostic codes: `ksn explain <code>` (for example `ksn explain E0042`)
- API documentation of a package: `ksn doc` (`target/doc/index.html`); standard library: `ksn doc --std`
- Current state and limits of the implementation: `docs/plan/実装計画.md`

## 6. Known limitations (as of the alpha)

- The default execution engine for `ksn run` / `ksn test` is the VM (KIR → bytecode). A form that cannot be lowered to the VM falls back to the tree walker, and then one line `vm engine skipped: <reason>; falling back to the tree walker` is written to stderr (with `--engine=vm` / `KSN_ENGINE=vm` it does not fall back: it prints the reason and fails). If the output looks wrong, compare with `--engine=tree` (or `KSN_ENGINE=tree`) and let us know. `--watch` uses the tree walker. The VM reserves a large virtual region at startup, so if you set `ulimit -v`, use 8 GB or more (with a smaller limit, large I/O causes an `AllocError` panic or a fallback to the tree walker). Standard output is written line by line in the tree walker, the VM and native alike (when printing a lot, it is faster to gather the text into one string and print it once).
- Running and building on a macOS host is not supported. Development on a Windows host is not supported either (cross-building from Linux is possible).
- Distributions are for x86_64 Linux only (`ksn` itself on Arch and Debian 12 or later; release executables need Linux 6.7 or later). The license is MIT or Apache-2.0 (`LICENSE-MIT` / `LICENSE-APACHE`; the bundled LLVM and others are in `THIRD_PARTY_LICENSES`).
- The checker (`ksn check`) aims to reject code that must not pass, but holes are still being found in hole-hunting (fixed ones are in `stage0/tests/data/unsound/`). For code where safety matters, also verify native builds with ASan or similar. If you find a wrong acceptance, please tell us.
- A package that uses `[native]` in `kasane.toml` (linking C libraries), including through its dependencies, must write `native = true` in `[unsafe]` (otherwise E9024). This is because a C library can run code at startup; you can list them with `ksn unsafe`.
- There is no central public package registry. You can publish to a registry (or a path) with `ksn publish --registry <URL>`. Dependencies are specified in `kasane.toml` by a local path or a Git URL + commit hash.
- The async API of `std.net` (`accept_async` / `read_async` / `write_async`) is Linux only.
- A `std.process` child gets only the base set of the parent's environment (PATH, HOME, LANG, LC_ALL, LC_CTYPE, TZ, TMPDIR, TERM; on Windows also SYSTEMROOT, SYSTEMDRIVE, WINDIR, COMSPEC, PATHEXT, TEMP, TMP and USERPROFILE) and the variables named (or prefixed) in `"env.vars"` of the `[scope]` in the root `kasane.toml`. To pass any other variable (an API key, say) to a child, set it explicitly with `Command.env`. `env_clear()` removes the base set too.
- `std.tls.connect` reads the system CA bundle from the first of a fixed list of paths (`/etc/ssl/certs/ca-certificates.crt`, `/etc/pki/tls/certs/ca-bundle.crt`, `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, `/etc/ssl/ca-bundle.pem`, `/etc/ssl/cert.pem`). Swapping the CA with `SSL_CERT_FILE` or `SSL_CERT_DIR` does not work; to verify against another CA, pass a PEM file as the `ca_file` of `std.tls.connect_with`.
- When a form cannot be lowered to native generation (some of `std.tls`, FFI, and others) or the required compiler is missing, `ksn build` (debug and `--release` alike) fails with E9040 and the reason (the fallback to the interpreter bundle was removed, and so were `--allow-bundle` and `--native-required`). `ksn test --both` fails only the tests that cannot be lowered, with E9040. `ksn check` points out such forms beforehand: a form with a rewrite of the same meaning that can be lowered is the error E9041 (with the rewrite), and the others are the warning W9040. The main forms still not lowered are a local `Mutex` passed to a thread, `checked_neg`, `checked_abs`, `checked_shl`, `checked_shr`, `try_from_*` with a 128-bit destination and `parse` of 128-bit integers, and a host build of a package that uses wasm32-only functions ([Known limitations](docs/en/known-limitations.md)).
- Arrays are Copy values: a copy made by `let`, assignment, `capture [move x]`, `for v in x` or `*r` does not share memory with the original (the same in all three engines). A whole copy of a local array of arrays cannot be lowered to KIR, and `ksn build --release` fails with E9040 (`docs/en/known-limitations.md`).
- The `drop` of a hand-written `impl core.ops.Drop` is called at the end of a scope (in reverse order of declaration), on reassignment, on `core.mem.drop`, and for temporaries at the end of a statement (the same in `ksn run` / `ksn test` / native. Execution goes through KIR; a package with a hand-written `Drop` does not fall back to the tree walker, and if it cannot be lowered to KIR it fails with a reason). For failures when a form that cannot be lowered to KIR is included, see `docs/en/known-limitations.md`. `ksn debug` / `ksn dap` also run on the VM, so packages with a hand-written `Drop` can be debugged too.
- `ksn fix` can automatically fix only some diagnostics (E1108 / E1020 / E2041 / E2042).
- When `std.thread.spawn` fails because a thread cannot be created, the program stops with a `spawn failed: ...` panic (exit code 101). `spawn` returns the `JoinHandle` directly; there is no `Err(SpawnError)` form (same on every engine).
- On the VM, `std.task.block_on_threads` runs cooperatively on one thread rather than in parallel (it switches at `sleep`, an empty `recv`, a full `send`, lock waits and `join`). Programs whose task closures capture a channel end (`Sender` / `Receiver`) still fall back to the tree walker and may report a deadlock (101) when one task waits for another, and a busy `loop` that never calls a lock, the clock or `sleep` does not yield to other tasks. Such programs work in native builds (`ksn build`).
- On the VM, `block_on_threads` may wrongly report a deadlock (101) when a task sleeps (`std.thread.sleep`) while holding a lock that another task is waiting for. Native builds (`ksn build`) behave correctly.
- Some features are unsupported or limited, such as `dyn` types and passing closures as C function pointers (which needs `core.ffi.trampoline`).

- The base type of distinct and range types is one of the 12 integer types only. `T.new(..)` of a range type accepts integer literals only. The proofs that use a range type are only the overflow of `x.get() ± k`, `/` and `%` by `n.get()` of a range type whose lower bound is at least 1 (`core.num.NonZeroU8` and others), and indexing a fixed-length array with a range type whose upper bound is below N; indexing a `Vec` or a slice cannot be written in a `panics never` function. Static proof of `pre` / `post` contracts covers a limited set of forms (unprovable forms are E4043 / E4044).
- To carry a closure with an environment as an erased function value, wrap it with `alloc.closure.pack(f)?` (E4040). The wrapped value is an owned `alloc.closure.Closure` (neither Copy nor Clone; clone with `try_clone`), and captured types are scalars, `&str` and moved `Vec` / `String`. The `ksn fix` repair for E4040 covers few shapes. Arrays of references and passing a reference-capturing closure through a generic type parameter out of the call are E3060.
- `std.secret.Secret<T>`: `expose` returns `&T`; there is no zeroing and no constant-time comparison guarantee. The seed of `HashMap.with_seed` does not change iteration order.
- G14 sockets: an executable with only scoped network leaves rejects AF_UNIX (when `io.display` is absent) and, when every scope entry is an IP or CIDR, UDP and other non-TCP sockets (destinations are not inspected; a hostname scope keeps UDP open). An executable with only `io.display` rejects AF_INET/AF_INET6, so X11 over TCP does not work.
- The scope of `io.net.connect` / `io.net.listen` also accepts `unix:/absolute/path` (UNIX domain sockets). They match by exact path, and the OS layer cannot restrict the destination path. `heap M` of the entry point counts only `alloc.raw.Buf` allocations. The typed-Ptr check of the verifier covers spatial safety (type and range) only; temporal safety of borrows and data races stay with the front stage (premises and scope in [Known limitations](docs/en/known-limitations.md)).
- Reproducible builds: the sysroot identifier is a content hash; musl static linking, `--verify-reproducible` and `ksn audit` are not done. `ksn verify-bin --rebuild` verifies byte equality only for the same ksn and sysroot hash.
- Option/Result combinators (E2076), `core.iter` adapters (E2077) and `let _name = e` (E2078) are banned in user code. See [known limitations](docs/en/known-limitations.md).

### Migrating to the 22 effect leaves

Effects are written with the 22 leaves only (`io.fs.read`, `io.console.out`, `io.handle`, `time.wall` and so on). Code written with the previous names (parents such as `io.fs`, `io.console`, `time`) is E4032; run `ksn fix --weaken` once in the package directory to migrate it (function headers get exactly the body's leaves, and `--weaken` adds newly required leaves such as `state` for shared-state operations). An `extern` without an effect clause is E4034 and `ksn fix` does not fill it in: check what the foreign function does and write `uses [..] panics ..` by hand. Omitted effect arguments of an `Fn*` bound are E4036; `ksn fix` writes the explicit form. The effect argument of an `Fn*` bound is a list of leaves `[..]` or a declared effect variable, and its panic argument is `never`, `may` or a declared panic variable (a bare name such as `state` is E4033 and a parent such as `process` is E4032; `ksn fix` rewrites it to `[..]` when the leaves are determined). An E4001 for a leaf newly required by a public function is not fixed by plain `ksn fix`; its message points to `ksn fix --weaken`.

### Migrating an existing package (the trust change)

A package with dependencies migrates in this order.

1. **A dependency that uses unsafe or native code stops unless the root `kasane.toml` has a `[trusted]` row for it** (E5001 for the unsafe surface, E9063 when the surface changes, E9024 for `[native]`). `ksn fix` does not write this row. A person who has reviewed the dependency writes the line the message shows (`dep = { unsafe = { hash = "sha256:…" } }`, plus `link` if it has an `extern` and `native` if it has `[native]`).
2. Run `ksn fix` in the package root. It renames the old extension `.ksnl` (E9049) to `.ksn` without changing the contents (a file whose module also has a `.ksn` is not renamed; delete one of them). <!-- ksnl-keep -->
3. A person writes `[allow]` (the bound of approval leaves per dependency or module; exceeding it is E9045 and `ksn lock --accept` does not pass it) and `[scope]` (the scopes of the six leaves that take one; an allowed leaf without a key is E9046) next to `[trusted]` in the root `kasane.toml`. A property leaf in `[allow]` is E9047 (`ksn fix` removes it). If the root writes no row of its own, it has no bound and no scope. `[scope.<dependency>]` is only reserved (`docs/en/known-limitations.md`).
4. Run `ksn lock --upgrade` to move the lock to version 4 and the current premises (ksn version, stdlib hash, effect table) (E9048; it moves what is recorded and accepts nothing new). Then read `ksn lock --diff` and a person accepts with `ksn lock --accept <dependency>@<token>`.

## 7. How to report problems

For bugs or anything unclear, please tell us through GitHub Issues: https://github.com/sen10f/kasane-lang/issues

Please attach the following to your report.

- The output of `ksn --version`, and your OS (distribution and version)
- A minimal reproducible program (`kasane.toml` and the `.ksn` files in `src/`), and the commands you ran
- The expected result, and the actual output and exit code (for diagnostics, the output of `ksn check --json` helps)
- If you suspect a difference between execution engines, also the result of running with `--engine=tree`

If you think code that must not pass the checker did pass (a soundness hole), say so in the title.

If you can send a reproduction, please include the following.
- The output of `ksn --version`
- The host OS and architecture (`uname -a`)
- A minimal `.ksn` source and `kasane.toml` that reproduce it
- The error message of `ksn check` / `ksn run` / `ksn build` (copy and paste is fine)

## 8. Scope of Edition 1 (what is in, what is experimental)

Edition 1 freezes only the core of the toolchain.

- Frozen (language, core standard library, tools): the checker (`ksn check`), the execution engines (VM + LLVM native), `check` / `run` / `test` / `build` / `fmt` / `fix`, the LSP, and the language specification and core standard library these use (the range of `core` / `alloc` / `std` that is settled for Edition 1).
- Experimental and outside Edition 1: `ui/` (UI), the WASM SPA, the package registry / `publish`, self-hosting (stage1/stage2), and bindgen. These are not part of the Edition 1 contract and will be considered for v1 and later. `ui/` is written only in safe Kasane that calls std.display (a C bridge embedded in ksn) and has no `[unsafe]` or `[native]`. Drawing needs libwgpu_native.so and friends at run time (see the std.display section of docs/en/known-limitations.md).

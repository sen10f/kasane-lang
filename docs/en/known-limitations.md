[日本語](../known-limitations.md) | English

# Known limitations

This document summarizes the usage and implementation constraints of the alpha `0.1.0-alpha.1`.

## Host and distribution targets

- Running on a macOS host and building for macOS are not supported. The host verified to work is Linux (x86_64).
- Windows executables can be cross-compiled from Linux, but a development environment on a Windows host is not supported.
- The prebuilt binary for distribution is for x86_64 Linux (Arch, Debian 12 or later; glibc 2.30 or later is required). The license is MIT or Apache-2.0 (`LICENSE-MIT` / `LICENSE-APACHE`).

## Package registry

There is no central public package registry. Dependency packages are fetched from a local path written in `kasane.toml`, or from a Git URL and commit hash. There is no version-range syntax. You can publish to a registry (or a path) with `ksn publish --registry <URL>`, and `ksn update` and `ksn vendor` are available, but the real network behavior of `vendor` is unverified.

Of the `[trusted]` table of the root `kasane.toml` (the surface hash of `unsafe`, `link`, and `native` for each dependency), all three items take effect. A dependency's `[unsafe] modules` takes effect only when the `unsafe` hash in the root's `[trusted]` matches its current surface, and its `extern` declarations also need a matching `link` hash (E5001 without it, E9063 when the surface changed). A dependency's `[native]` needs a matching `native` hash (E9024 without it). An approved dependency's `[native] dynamic` shared library is looked up in the dependency's `search` and opened at run time, so the VM, the tree-walker, and native builds all use it. Only the root's `[native]` is passed to the linker (`-l` and `static` archives). A person writes the dependency name and the items (a pending `dep = { unsafe = {} }` is fine), and `ksn lock --accept <dep>@<token>` with the token of `ksn lock --diff` writes the hash (a person may also copy the value that the E5001 or E9024 of `ksn check` shows; `ksn fix` and the LSP do not write it). `reviewed_from`, the hash of the surface the diff was reviewed from, is not written yet (stage 2b). A full-power dependency that is not in the root's `[trusted]` is treated as approved when the policy `/etc/ksn/policy.toml` (owned by root, with the file, `/etc/ksn`, and `/etc` not writable by group or others; otherwise it is ignored with a warning) keeps every effect of the root and the dependencies within its `effects` bound and lists the dependency's surface hashes in its `[trusted]` (G3; it does not apply to a dependency a person wrote in `[trusted]`, so a widening from a person's approval still stops with E9063 or E9060). The policy's protection assumes that the AI's account has no sudo and cannot write the ksn executable; WSL can become root from the Windows side with `wsl -u root`, so the OS protection does not hold there (an AI plugin's or hook's write denial is guidance, not protection). The lock does not record the kind of approval. The token of `ksn lock --diff` can be read by an AI, so without `approvals = "root"` in the policy an AI can type a person's approval (the check summary says so in one line). With it (G4), a gated approval counts only when a person records it with `sudo ksn approve <dep>@<token>` in the root-owned `/etc/ksn/approvals/`; `ksn lock --accept` is refused, and a widening of the lock or `[trusted]` that is not in the record, or a dependency without a record that the policy does not cover (including one added after the baseline), stops with E9064 (right after enabling it, a person reviews the current state and runs `sudo ksn approve --baseline`). This too assumes that the AI's account has no sudo (passwordless sudo or a cached sudo breaks it, so running the AI as a dedicated user without sudo is the safe way) and that the ksn executable run with `sudo` is owned by root; WSL breaks it. The record does not travel with the repository, so approvals are per machine and per CI (moving them needs a signature by a key only people hold, to be decided when teams use it). Like `git` and `registry` dependencies, a `path` dependency has its hash and its public signatures and effects recorded in `kasane.lock` and checked, so each edit of a `path` dependency in the same working tree stops with E9022 and needs `ksn update` to record it again (if its signatures or effects changed, E9060-E9062 and `ksn lock --accept` follow). A `[native] static` archive is part of the hash, so rebuilding the archive locally has the same effect.

The full-power marks (the `note: full power` line of `ksn check` and the `full power:` lines of `ksn unsafe`) are shown per package and used only by the gate of `ksn lock --accept`. They do not change whether the check passes and are not yet recorded in `kasane.lock` or a certificate. Moving a "declared" mark onto the leaves of functions that transitively call a full-power dependency (per function) comes in stage 2.

The `link` of an extern must be `"<library>:symbol"`, and the library can only be the logical name `c` (libc), `m` (libm) or a name listed in the `[native]` table of the declaring package (no library is E1031; a path, a file name or a name not in `[native]` is E1032; the wasm `env:` and the Windows `msvcrt` are outside this rule). Only the spelling is checked: the VM looks up the symbols of `c`, `m` and static names in the host process and in the `[native] dynamic` libraries, so resolving to a symbol of the same name in another library is not stopped. A dynamic name is passed to the linker as `-l` by `ksn build`, so the library must exist when linking (on ELF it is linked with `--as-needed`, so a library that is only loaded at run time is not needed to start). The standard library files (`rt_panic`, and `libssl.so.3` of `std.tls`) are not checked.

The gate of `ksn lock --accept` (E9060, E9063 and a new full-power mark or route need the token `<dependency>@<8 hex digits>`) only stops accepting a stale or unread diff by mistake. Anyone, an AI included, can read the token from the output of `ksn lock --diff`, so it does not stop an AI from accepting in place of a person. The previous marks are computed from the records of `kasane.lock` (`unsafe_modules`, externs, `native_libs` and `deps`), so a route through a full-power dependency that newly appears in the `deps` rewritten by `ksn update` is not seen as an increase. The first record that `ksn update` and `ksn lock --upgrade` write for a dependency without one is not gated either. The approved surface contents that `ksn lock --diff` diffs against live only in the per-user ksn cache (`<KSN_CACHE_DIR>/surfaces/`), written when ksn computes that surface hash (such as `ksn lock --diff` or check before the approval). With G4 on, `sudo ksn approve` also puts the approved surface contents next to the root-owned record (`/etc/ksn/approvals/surfaces/`), so on that machine the diff appears on root's screen and after the cache is cleaned too. With G4 off (and for approvals before the G4 `--baseline`), on another machine, for another user (including root under `sudo`, whose HOME changes; root does not write the cache), or after the cache is cleaned (`KSN_CACHE_MAX`), the approved contents are missing, so it shows the whole current surface instead of a diff. How to carry the contents between machines is not decided yet. The AI can write the store too, so only a regular file whose hash matches is read, up to 64 MiB (a FIFO and the like count as missing). With G4 off, the diff is taken from the hash in the root `[trusted]`, so pointing `[trusted]` at contents the AI put in the store itself can make the diff look smaller (with G4 off the AI can accept on its own anyway, so this adds no hole). With G4 on, the diff is taken from the hash in the root-owned approval record. The summary of what changed in what it can do, above the diff, is counted lexically: a use of a C function is counted only for the exact FQN path of an extern (a call or a function value), and only the sources of the unsafe modules are counted. Unsafe operations that use no extern, such as raw pointers, and the contents of C sources are not counted, so `=> no new …` does not mean "no need to read the diff"; it means no new C function, library, unsafe module or `unsafe`, and the changes are still read in the diff. The green `=> no change in what it can do` appears only when the surfaces are exactly the same and there are no other gate lines (E9060, E9064).

The `[trusted]` table and `kasane.lock` of the template of the benchmark FFI task `ffi_tags` (`bench/tasks/ffi_tags/fixture/`) were written by an AI with `ksn lock --accept`, as the user approved (Q7). On a machine with G4 on (`approvals = "root"` in `/etc/ksn/policy.toml`) there is no record of a person's approval, so this task stops at check.

## S4 checker migration

S4 (the work of moving the checker onto the TAST (typed AST) and lowering to KIR from the TAST) has been integrated (commit `97178d39`). The default of `KSN_CHECKER` is `s4` (the new TAST-based checks). `KSN_CHECKER=old|new|shadow` is accepted for one more release, but the same checker runs and a deprecation notice is printed. The old checker has been removed.

## Scope of execution of a hand-written `Drop`

The `drop` of a hand-written `impl core.ops.Drop` (spec 4.4) is called at the end of a scope (in reverse order of declaration; after the outer `drop`, the fields in declaration order), for an old value discarded on reassignment, on `core.mem.drop`, and for temporaries at the end of a statement. On `return` / `?` / `break` / `continue`, and on exits from the body of `with`, the scopes being left are also dropped. It is not called on a panic or on process exit. Moved-out values are not dropped (a conditional move is decided by a run-time flag). When a value is moved into a `spawn` closure, it is dropped inside the thread.

Execution is carried out by KIR (the VM for `ksn run` / `ksn test`, native for `ksn build`). The tree walker does not track ownership of values, so a package with a hand-written `Drop` always runs on the VM even for `ksn run` / `ksn test`; when the form cannot be lowered to KIR, it does not fall back to the tree walker, and fails with a reason. The `Drop` of a type with type parameters is monomorphized per type argument and called. A value `move`d into an `Fn` / `FnMut` closure is dropped at the end of the closure binding's scope, right away on `core.mem.drop(c)`, and after the call when the closure is passed by value (forms where the closure escapes that scope are out of scope). The environment of an `FnOnce` that was never called is dropped at the same places. When a form that cannot be lowered to KIR is included (for example a struct that has a `Result` as a field), it fails with a reason.

Taking a field of a `Drop` type out with `let s = g.s` is rejected with E3002. Even if you explicitly pass `--engine=tree`, a package with a hand-written `Drop` runs on the VM. The debugger (`ksn debug` / `ksn dap`) also runs on the VM, so you can debug a package with a hand-written `Drop` (only the `--engine=tree` debugger is refused, because it does not run `Drop`).

## Known holes in the checker

By convention, code that must not pass is placed in `stage0/tests/data/unsound/`, one case per file, and the ones that cannot be closed yet are listed in `KNOWN_HOLES` in `stage0/tests/check_diag.rs`.

## Support per execution engine

Support per feature is summarized in the [engine support matrix](../engine-matrix.md). The key points: `ksn run` / `ksn test` default to the VM (a form that cannot be lowered to the VM falls back to the tree walker with the reason on stderr, and `--engine=vm` fails instead of falling back), `ksn build` uses LLVM, a form that cannot be lowered falls back to the debug bundle, and a release build fails with E9040.

Rooted file operations (`std.fs.Dir.open_file_beneath`, and `create_beneath` / `append_beneath` of the writing Dir `std.fs.WriteDir`) are Unix only and return `Err` (Unsupported / ENOSYS) on Windows and wasm. `WriteDir` has no remove, rename, or make-directory operations yet.

## Fallback to the interpreter

If you use a feature that cannot be lowered to a native executable, or the required compiler is missing, `ksn build` may fall back to a bundle that includes the interpreter, and it prints the reason. An ordinary debug build allows this fallback, but a release build fails with E9040. To explicitly allow the fallback in a release build, pass `--release --allow-bundle`.

`ksn test --both` also uses the bundle when the comparison through LLVM is not possible. In that case, the comparison target is the runtime bundled with the interpreter, not native machine code.

## External tools (`--untrusted-toolchain`)

The environment variables that replace part of the native toolchain (`KSN_CLANG`, `KSN_CLANG_ARGS`, `KSN_CODEGEN`, `KSN_LINKER`, `KSN_SYSROOT`, `KSN_WASM_LD`, `KSN_THREAD_MAIN`) are read only by `ksn build`, `ksn kir --native/--llvm`, and `ksn test --both` with the flag `--untrusted-toolchain`. If one is set without the flag, the command stops with E9044 (there is no automatic migration: add the flag or unset the variable). Without the flag, `ksn build --release` uses only the embedded LLVM, lld, and runtime bitcode, so a ksn without them (a `--no-default-features` build) cannot make a release and stops with E9040. Building for macOS (which needs KSN_SYSROOT) and overriding the sysroot of an aarch64 cross build always need the flag. `KSN_STDLIB`, the location of the standard library, is treated the same way when its contents differ from the standard library built into ksn: without the flag it is E9044 (pointing to the same contents does not stop the build). wasm32 uses the external `wasm-ld`, but its output is treated as untrusted, so it builds without the flag.

## Copying arrays

An array `[T; N]` is a Copy value: `let`, assignment, `capture [move x]`, `for v in x`, `*r`, and moving it into or out of a struct field all make a copy (the same in all three engines). Remaining limitations:

- A whole copy of a local array of arrays (`let bb = aa` with `aa: [[u64; 2]; 2]`) cannot be lowered to KIR. `ksn run` prints the reason and runs it on the tree walker, and `ksn build --release` fails with E9040 (even when nothing is modified).
- Arrays placed in tuples, Option, arguments, return values, `Vec.push` or `clone`, and writes to an array field of a struct inside an array (`os[i].inner.arr[j] = v`) cannot be lowered to KIR either, with the same tree-walker fallback and E9040.
- Creating a `capture [move x]` closure inside a loop grows the copy area by one per iteration (it is not returned until the function exits).

## spawn failure

When `std.thread.spawn` fails because a thread cannot be created, native and the VM do not return `Err(SpawnError)`; they stop the program with a `spawn failed: ...` panic (exit code 101). Only the tree walker (`--engine=tree`) can return the closure.

## Limit on panic and entry Err messages

A run writes only one `panic: ...` or entry `Error: ...` line. Control characters, DEL, C1, bidi and zero-width characters and invalid UTF-8 in the message become `\xNN` per byte, and anything past 256 bytes after that is cut at a character boundary and followed by ` ...[truncated]` (the same in the VM, native code and the tree walker). The tail of a long `core.check.eq` value or a long Err Debug display is not shown. The runtime deadlock messages (about 330 bytes) are also cut, which hides the advice at their end. If another thread panics afterwards, the second and later ones become the single line `panic: (a further panic or error message was suppressed)` (in native code the first thread may end the process before that line is written). `ksn test` applies the same rule to each test. `ksn debug` (DAP) does not.

## Initializer purity (E4026)

A `const` / `static` initializer that can reach a stateful `static` (a type that contains an Atomic, Mutex, or RwLock) is rejected, even inside a branch that is not evaluated (the check is conservative). Placing the address of a stateful `static` as a value is accepted only where the path from the initializer's root goes through array, tuple, and struct construction only (`static t.R: &core.sync.AtomicU64 = &t.C`). It is rejected inside an enum constructor such as `Some(&t.C)` or through a function that returns `&t.C`. Method calls inside a dependency's function bodies count every method of the same name as a candidate, so a dependency that has a same-named method that reads state can cause a rejection.

## Remaining drop-timing gaps (semantics baseline D1-D4)

- Passing a lock guard by value to a function, and a closure that captures a guard, cannot be lowered to KIR (the VM falls back to the tree walker; `--release` stops with E9040). The tree walker releases the lock when the guard is given up. Moving a guard into an outer binding by assignment (`h = g`) keeps the lock until the end of the original binding's scope.
- When a callee takes by value a closure that captured a value with a hand-written `Drop`, and then passes, captures, or returns that closure, the program is refused with a reason. So is passing an `FnOnce` closure to a callee that does not always call it.
- The unbound part of `let (a, _) = t.two()` is dropped when the pattern is destructured, not at the end of the statement.
- `ksn fmt` rewrites `_name` in a one-line match arm to `_` without looking at the type (the same direction as the E2056 fix: the value is not moved and is dropped with its original owner). The standard library's channel ends, `Vec`, and `String` themselves are not covered by E2056.

## Remaining runtime gaps (semantics baseline U1, P1, P2, T3)

- The VM's thread table has 1024 entries. Joined entries are reused only while they form a run at the end of the table, so 1024 threads that are not joined (or not-yet-joined threads spawned after them) still panic with `thread table full`. Native code has no limit.
- Reads and writes on a standard descriptor (fd 0-2) that was closed at startup return an EBADF error in the VM and native code, but the tree walker (`--engine=tree`) writes to the /dev/null that the Rust runtime reopened and returns Ok.

## Array statics

- Reading an array `static` by value, `let a = t.A`, makes a copy: changing `a` does not change `t.A` (V1). All three engines agree. A `static` of an array reference (`&[T; N]`), a `static` tuple with an array element, a `static` array of arrays, and the forms `t.A[i]` and `for x in t.A` are refused with a reason (going through `let r = &t.A` lowers).

## Initializer evaluation and `size_of`

The checker evaluates `const` / `static` initializers with the tree walker (a panic there is E4024). The tree walker's `core.mem.size_of` returns values that differ from native code for enums, types with an `Option` field, `String`, and others, so an initializer that depends on `size_of` can get a different value on the VM and native code than the one the checker saw. An integer `const` used from a `panics never` function is exempt from the run-time panic check because the checker already evaluated it, so the VM and native code can panic there (the tree walker does not).

## Scope of "no resource leaks" (G11)

- For the OS handles in std (File, Dir, WriteDir, TcpStream, TcpListener, UdpSocket, TlsStream, TlsAcceptor, Child, Command, JoinHandle), the checker requires that every path passes the handle exactly once to a consuming function (`close`, `wait`, and so on). That no descriptor leaks is checked, for the handles that hold descriptors (File, Dir, WriteDir, TcpStream, TcpListener, UdpSocket, the connection of TlsStream, Child, Command), by looping tests under a descriptor limit of 40 on the Linux VM and native code. JoinHandle (threads) and the OpenSSL memory held by TlsAcceptor and TlsStream do not show up as descriptors, so they have no test and rest only on the standard-library axiom (the consuming function releases the resource). It is not checked on Windows.
- A path that ends in a panic, 102, `std.process.exit`, or abort runs neither close nor the wait for a child. The OS reclaims descriptors when the process ends, but an unwaited child, the TLS close_notify, and fsync are not covered. Handles kept on a path that never ends, Stdin, Stdout, Stderr, and handles from a full-trust package or returned by an extern are also out of scope.
- `std.thread` on the VM runs cooperatively on one OS thread and does not switch to another thread inside blocking I/O such as `accept` or `read`. Blocking I/O whose peer is a thread of the same process (one thread in `accept`, another in `connect`, for example) stays stuck (the same form also gets stuck in the tree walker). It works in native code from `ksn build`.

## std.display (window, GPU, text)

- The implementation exists only on Linux x86_64. On other systems the window, GPU and text functions return a failure (`Unavailable`, 0); PNG writing works everywhere. It is not available on wasm.
- The external libraries (libSDL3.so.0, libwgpu_native.so, libfreetype.so.6, libharfbuzz.so.0) are dlopen'd by their system names the first time they are needed. Put them on LD_LIBRARY_PATH or in the system search path. If one is missing, the creating function returns `Err(Unavailable)` or 0 and does not panic. `ui/tools/fetch_wgpu.sh` fetches wgpu-native at the pinned version and SHA-256 into `~/ksn-deps`.
- Only one GPU device can exist at a time (a second `Gpu.create` while one is in use returns `Err`).
- In edition 1 the window, GPU and clipboard functions are `uses []`, `png_write` (which writes a file) is `uses [io.fs]`, and `shape_text`, `raster_glyph` and `line_height` (which open a font) are `uses [alloc, io.fs]` (edition 1 has no io.display or io.clipboard name). The edition 2 leaves (io.display, io.clipboard.read/write, io.fs.write, io.fs.read) are copied over in EF4.
- Every entry point is serialized by one mutex, so the functions can be called from several threads but do not run at the same time.
- The window, event, IME and clipboard paths (SDL3) have not been tried on real hardware, because the development environment has no SDL3. The text path has only been checked with a substitute for the golden images' Noto Sans CJK font, where the VM and native write the same PNG.

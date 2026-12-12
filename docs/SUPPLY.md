# Dependency policy

The policy is checked by `cargo test`, on Linux and on Windows, with no extra
tool and no network call during the test.

| File | What it holds |
|---|---|
| `tools/supply-policy.toml` | allowed licences and the duplicate versions that are allowed, each with a reason |
| `tools/advisories.toml` | known advisories for the crates in `Cargo.lock`, each with a status |
| `crates/larphook-packages/tests/supply.rs` | the check itself |

## Why a small test, not a tool

`cargo-deny` and `cargo-audit` are good tools, but each adds a binary, a
download and a second copy of the advisory data. The dependency tree here has
about 126 registry crates. A test of about 300 lines reads
`cargo metadata --locked`, evaluates the licence of each crate and compares the
versions and advisories with the two files above. It needs nothing that the
workspace does not already have, so it runs in the normal test step on both
operating systems.

The trade-off is honest: the advisory table is a snapshot, not a live feed. A
new advisory is caught when a person adds its row, which is part of the
dependency update checklist. The table cannot grow without a reason, and the
test fails on a stale row.

## What fails the build

1. **Two versions of one crate**, unless `tools/supply-policy.toml` lists that
   crate and exactly those versions with a reason. A changed set also fails.
2. **A licence that is not allowed.** Common permissive licences are allowed:
   MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, 0BSD, CC0-1.0,
   Unlicense, Unicode-3.0 and the LLVM exception.
   - `MIT OR GPL-3.0-only` passes: the crate offers a permissive choice.
   - `GPL-3.0-only` and `LGPL-2.1-or-later` alone fail.
   - Our own crates are `GPL-3.0-or-later`; that is the project licence, not a
     dependency, and path crates are not part of this check.
3. **An open advisory that matches a locked version.** Each row in
   `tools/advisories.toml` has `status = "open"` or `status = "not_used"`.
   `open` must not match any locked version. `not_used` needs a one-line reason
   that names the code we do not build or do not call, and it must still match
   a locked version; an entry that no longer matches fails so it is deleted.

## Current exceptions

- Duplicates: `getrandom` 0.2/0.4, `syn` 2/3, `windows-sys` 0.61/0.101 and
  `windows-link` 0.2/0.101. Each comes from two upstream crates that have not
  moved to the same major version. `supply-policy.toml` names the dependants.
- Advisories: `zip` 2.6.1 carries six `ZipArchive::extract` and reader
  advisories; LarpHook does not call `extract`, does not use `ZipStreamReader`,
  and does not turn on `aes-crypto`, so each one is recorded as `not_used` with
  the reason. `curve25519-dalek` 4.1.3 has an AVX-512 backend bug; that backend
  is not enabled.

## Update a dependency

1. Change the version and run `cargo test -p larphook-packages --test supply`.
2. If the duplicate set changed, update `tools/supply-policy.toml` with the new
   versions and the reason.
3. If a crate gained or fixed a licence, update the allow list only with a
   reason in the commit.
4. Read the new rows for the crate in the RustSec advisory database. Add a row
   with a status and a reason, or delete a row that no longer matches.

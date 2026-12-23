# The cook manifest: how a stale cook is caught

`data/.hlpsx-cook.json` records what wrote `data/`. `cargo hl-build pack|disc|...` refuses to
build when it does not match, and tells you to run `cargo hl-build assets`.

What it checks (`verify_cook_manifest` in host/hl-build/main.rs):

* `cook_inputs_sha256`: a digest of every file the cooker reads: `host/hl-bsp`, `host/hl-content`,
  `shared/hl-format`, `host/hl-build/model_variants.rs`, the three game files the cooker includes by
  path (`game/src/env_bubbles.rs`, `weaponbox.rs`, `map_catalog.rs`) and the toolchain pins. A cooker
  change moves it and forces a recook; a game, test or pack-step change does not (they cannot change
  cooked bytes), so landings that touch only those need no recook and no hand-edit of the manifest.
* the PSoXide source, revision and hydrated tree it was cooked against;
* `cooked_tree_sha256`, a digest of `data/` itself, so edited or partial data is caught.

A manifest without `cook_inputs_sha256` (written before the field existed) is refused with the
digest in the message: nothing says which cooker wrote its data, so recook. Do not edit the manifest
to make a build pass; the failure that motivated this (10-31) was data cooked on 10-25 with a manifest
copied forward to 82fee48, which lacked the SCRIPT_EVENT_DEAD records and cost a journey 80 HP.

When you add a file the cooker reads (a new `#[path]` include or `include_str!` of a game file from
a host crate), add it to `COOK_INPUT_FILES`.

## Local edits to the SDK profiler

When only existing Rust source files under `tools/psoxide-pgo/src/` changed between two local
SDK revisions, the builder can verify the original receipt without running the cooker again.
This tool orders guest code after the asset cook. The builder checks the edited files against
the new Git blobs, then hashes the entire hydrated tree with the original blobs substituted
in memory. That hash must equal the full SDK hash recorded at cook time.

The local SDK path, cooker inputs and cooked data must still match. A new or deleted source
file, a dependency change, unavailable Git history, or a mismatch in the reconstructed tree
requires a fresh cook. The builder prints the original and current revisions and leaves
the original manifest untouched. Git-pinned builds still require an exact match.

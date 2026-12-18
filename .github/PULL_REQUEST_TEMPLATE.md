<!-- Title: say what this PR does, e.g. "Add an openrt inspect command". It becomes the commit message, so leave out issue numbers and prefixes like "feat:". -->

Closes #

## Summary

<!-- Show the change, don't only describe it. Pick the smallest view that makes it clear:
     - a diff of the public API (types, functions, CLI flags, app.toml fields), with + and - lines
     - pseudocode for new logic
     - a Mermaid diagram for data flow
     Here that could be a diff of a crate's public items, of the host functions in crates/host, or of the bundle or manifest format.
     Then a line or two on how you did it, why this way, and anything you tried that didn't work. -->

## Evidence

<!-- Proof that it works, as a before and after: the commands you ran and their output, pasted as text. For a limit or a security check, show it refusing what it should. -->

- **Before:**
  **After:**

Tested on:

- Operating system:
- Rust version:

## Merge Danger

**Door:** <!-- "two-way" if reverting the PR undoes it cleanly. "one-way" if it's hard to undo, e.g. it changes the host functions, the app.toml format or the bundle format, so apps or bundles made with it stop working. -->

**Blast Radius:** <!-- One or two words for what could break if this is wrong, e.g. "none", "CLI output", "every app", "sandbox". -->

## Checklist

- [ ] This PR closes exactly one issue, and I'm assigned to it
- [ ] `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass locally
- [ ] Added or updated tests if behaviour changed
- [ ] Updated the docs in `docs/` if I changed a format, a limit or a host function
- [ ] I've read [CONTRIBUTING.md](https://github.com/IMGIITRoorkee/mergefest-openruntime/blob/main/CONTRIBUTING.md) and filled in every section above
- [ ] Tried the build from the preview comment

## AI tools used

<!-- Which tools, and for what. "None" is fine. -->

# Contributing

OpenRuntime runs code that its users didn't write, so a small mistake can let an app do something it shouldn't.
It is part of MergeFest 2026 by IMG, IIT Roorkee.
You don't need to know WebAssembly or Wasmtime to start: most issues touch one crate, and say what you need to know.

## Setup

You need Rust 1.97 or newer, installed with [rustup](https://rustup.rs).

1. Fork [IMGIITRoorkee/mergefest-openruntime](https://github.com/IMGIITRoorkee/mergefest-openruntime) on GitHub, then clone your fork and add the original as `upstream`:

   ```sh
   git clone https://github.com/<your-username>/mergefest-openruntime.git
   cd mergefest-openruntime
   git remote add upstream https://github.com/IMGIITRoorkee/mergefest-openruntime.git
   ```

2. Add the WebAssembly target, run the tests, and run the example:

   ```sh
   rustup target add wasm32-unknown-unknown
   cargo test --workspace
   cd examples/hello-world
   cargo build --target wasm32-unknown-unknown --release
   cargo run -q --manifest-path ../../Cargo.toml -p openrt-cli -- run
   ```

3. You should see `Hello from OpenRuntime!`. The first build compiles Wasmtime and takes a few minutes; later ones are quick. It needs about 2 GB of free disk.

## Find your way around

| Folder | What's there | Good first place to look if you're working on |
| --- | --- | --- |
| `crates/manifest` | Reading and checking `app.toml` | the manifest format, error messages |
| `crates/bundle` | Packing and checking `.ort` files | bundles |
| `crates/runtime` | Running apps, and their limits (`sandbox.rs`) | limits, loading modules |
| `crates/host` | Host functions, permissions (`capabilities.rs`), storage (`storage.rs`) | anything an app can call |
| `crates/cli` | The `openrt` command | commands, flags, output |
| `crates/guest` | The library apps use | writing apps in Rust |
| `examples/` | Two apps | examples |
| `tests/` | End-to-end tests and the small test apps they run | tests |

[docs/architecture.md](docs/architecture.md) explains how a run goes through them.

## Checks

Before pushing, run:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same ones on your pull request, on the newest Rust and on 1.97, and also builds and runs both examples.

## Picking an issue

Issues are labelled by difficulty:

| Label | Points | Usually about | You'll need |
| --- | --- | --- | --- |
| [easy](https://github.com/IMGIITRoorkee/mergefest-openruntime/labels/easy) | 15, 1st years only | docs, examples, CLI messages, manifest checks, tests | basic Rust |
| [medium](https://github.com/IMGIITRoorkee/mergefest-openruntime/labels/medium) | 30 | bundles, storage, new commands, end-to-end tests | Rust, and reading one crate well |
| [hard](https://github.com/IMGIITRoorkee/mergefest-openruntime/labels/hard) | 60 | Wasmtime, the sandbox, permissions, new formats | Rust, and willingness to learn how Wasmtime works |

Every issue says which crate it touches, what you need to know, and how to test it.
Comment on an open issue to ask for it, and wait to be assigned before starting.
If the issue asks for a plan or a proposal, post it as a comment first and wait for a maintainer to agree.
Follow the MergeFest rules at https://mergefest.channeli.in.
Branch from an up-to-date `main`: run `git fetch upstream` and `git switch -c <branch> upstream/main`.

## Pull requests

- One issue per pull request, from a branch in your fork.
- The pull request must close that issue (`Closes #12`), and you must be assigned to it. CI fails without it.
- The title says what the pull request does, e.g. "Add an openrt extract command". It becomes the commit message when merged, so leave out issue numbers and prefixes like `feat:`.
- If it isn't finished yet, open it as a draft. You still get a build to try.
- Add or update tests if you change how something behaves. Test apps are small `.wat` files in [`tests/fixtures/`](tests/fixtures), so tests don't need a wasm toolchain.
- Paste the commands you ran and their output as evidence.
- Fill in every section of the pull request template: a **Summary** that shows the change, **Evidence** as a before and after, and the **Merge Danger** (can a revert undo it, and what could break).

A bot comments a download link on your pull request a few minutes after you open it.
It's `openrt` and the example bundles built from your branch, so try your change with it.

## Review

Every pull request needs two things before it can be merged:

- **CI passes.** The `CI passed` and `Linked issue` checks must be green.
- **A maintainer approves it.** Maintainers are listed in [`.github/CODEOWNERS`](.github/CODEOWNERS) and are asked to review automatically when you open the pull request or mark it ready.

Reviewers may ask for changes. Push new commits to the same branch instead of opening a new pull request, reply to every comment, and resolve a conversation only once you've dealt with it. A new push dismisses earlier approvals, so ask for a re-review when you're done. Maintainers squash-merge, so your pull request title becomes the commit message.

## Ground rules

- **Check permissions first.** A host function that needs a capability calls `Grants::require` before it does anything else. What `app.toml` asks for is a request, never a permission. [docs/capability-system.md](docs/capability-system.md) shows how to add one.
- **Don't trust the app.** Every pointer, length, key and file in a bundle comes from code that may be hostile. Check it and return an error; never `unwrap` or index on something an app gave you.
- **No new dependencies without asking** in the issue first.
- **Keep the CLI thin.** It reads arguments and prints. The work belongs in a library crate.
- **No `unsafe`** outside `crates/guest`.
- **Error messages say how to fix the problem**, in plain words: "add `storage = true` under [capabilities] in app.toml", not "E_CAP_UNDECLARED".

## Reporting bugs and security issues

Open an issue using the bug report template, with the commands you ran and the full error.
A small `.wat` file that shows the bug is the best way to reproduce it.

Don't open a public issue for a security problem, such as a way for an app to get past its limits or read another app's storage. See [SECURITY.md](SECURITY.md).

## AI tools

You can use AI tools, but say which ones in the pull request, and be ready to explain every line of your code.

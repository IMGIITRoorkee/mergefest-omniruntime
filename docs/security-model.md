# Security model

OmniRuntime is meant to run apps you don't fully trust. This page says what OmniRuntime actually protects, and where it falls short. **Don't use it to run hostile code in production yet.**

## What an app can do

Compute, use memory up to its limit, and call `log`, `storage_get`, `storage_set` and `data_point_get`. Nothing else: there is no WASI, so no files, network, clock, randomness, environment or processes. A module that imports anything else isn't loaded.

## What protects what

| Threat | Protection | Where |
| --- | --- | --- |
| Reading or writing the host's memory | WebAssembly's memory safety, enforced by Wasmtime | Wasmtime |
| Calling host code it wasn't given | Only `omnirt` functions exist, and imports are checked at load | `runtime` |
| Using storage without permission | `Grants::require` first in every storage function | `host` |
| Reading information about the person without permission | `data_point_get` checks the data point was granted before it looks at the person, and only ever returns that one value | `host` |
| Passing bad pointers to the host | Every pointer and length is checked against the app's memory | `host` |
| Using all the memory | Growing past `memory_mb` stops the app, and a module may have only one memory | `runtime` |
| Endless loops | Fuel, and a time limit | `runtime` |
| Flooding the log | 1 MiB of log output per run | `host` |
| Filling the host's memory with storage | 1 MiB of storage per app | `host` |
| Reading another app's storage | An app's storage handle can't name another app | `host` |
| Leaving something behind for the next run | A new instance every run | `runtime` |
| A changed bundle | A BLAKE3 hash of every file, checked before use | `bundle` |
| A bundle that writes outside its folder | Paths are checked; unpacking never overwrites | `bundle` |

## What it relies on

Wasmtime being correct. A bug in Wasmtime can break everything above, so keep it up to date.

## Known limits

- **omnirt doesn't know who anyone is.** The person in a run is whatever the host says. `omnirt run --person` and `--as` are for testing, and anyone can write any name in a person file. Checking identity is Omniport's job.
- **Bundles aren't signed.** The digest shows a bundle hasn't changed since it was built, not who built it.
- **An app is known by its name.** Two apps with the same name share storage.
- **Storage is in memory only.** It's gone when `omnirt` exits.
- **Fuel doesn't count time inside host functions.** The time limit still applies.
- **The time limit is checked every 10 ms**, so a run may go slightly over.
- **Limits are per run.** Nothing limits how many runs a host starts at once.

If you find a way around something in the table, please report it as described in [SECURITY.md](../SECURITY.md).

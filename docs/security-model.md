# Security model

OmniRuntime is meant to run apps you don't fully trust. This page says what OmniRuntime actually protects, and where it falls short. **Don't use it to run hostile code in production yet.**

## What an app can do

An app can compute and use memory up to its limit. Core modules can call `log`,
`storage_get`, `storage_set`, `storage_delete`, `data_point_get`,
`clock_now`, `http_request`, `http_response_headers` and `http_response_body`. Components can import the four WIT interfaces
`omnirt:app/logging`, `omnirt:app/storage`, `omnirt:app/clock` and
`omnirt:app/data-points`. Explicit grants are required for storage, the
clock, data points and outbound HTTP. The runtime rejects other imports, including WASI, so
apps have no direct access to files, the network, randomness, the environment
or processes.

## What protects what

| Threat | Protection | Where |
| --- | --- | --- |
| Reading or writing the host's memory | WebAssembly's memory safety, enforced by Wasmtime | Wasmtime |
| Calling host code it wasn't given | Core imports and versioned WIT interfaces are checked at load. Both paths exclude WASI | `runtime` |
| Using storage without permission | Every storage function, including `storage_delete`, checks the grant before reading guest memory or changing data | `host` |
| Reading information about the person without permission | `data_point_get` checks the data point was granted before it looks at the person, and only ever returns that one value | `host` |
| Reading the time without permission | `clock_now` and the component `clock` interface check the `clock` capability before they read the host's clock | `host` |
| Timing other programs with the clock | The time is in whole seconds, and stays the same for the whole run | `host` |
| Passing bad pointers to the host | Core calls check pointer ranges. Wasmtime lifts component values through the canonical ABI | `host` |
| Using all the memory | One memory per module. All modules in a component share one `memory_mb` budget | `runtime` |
| Endless loops | One fuel budget and epoch deadline per store, including component instantiation and calls to host functions | `runtime` |
| Flooding the log | 1 MiB of log output per run | `host` |
| Storing too much data | `storage_kb` of keys and values per app, in memory or on disk: 1 MiB by default, 16 MiB at most | `host` |
| Reading another app's storage | The handle is bound to a validated app name, and keys are bytes inside the data file | `host` |
| Keeping guest memory between runs | A new instance every run | `runtime` |
| A changed bundle | A BLAKE3 hash of every file, checked before use | `bundle` |
| A bundle that writes outside its folder | Paths are checked; unpacking never overwrites | `bundle` |
| Running a bundle from an untrusted or forged publisher | Optional Ed25519 signature over the bundle digest, enforced with `--trusted-key` | `bundle`, `cli` |
| Calling disallowed websites or bypassing the origin allowlist | `http_request` requires the `network` grant and exact `(scheme, host, port)` intersection of `capabilities.network` and `--allow-origin`, HTTPS-only by default, re-checked on every redirect hop (`Authorization` stripped cross-origin) | `manifest`, `host` |
| SSRF, DNS rebinding, and cloud metadata access | Custom pinned DNS resolver validates every resolved IP before connecting and blocks private, loopback (unless `--allow-local-network`), link-local (`169.254.0.0/16`), CGNAT, multicast, reserved, IPv6 ULA/link-local, IPv4-mapped IPv6, and NAT64 ranges; `Host` and hop-by-hop request headers are rejected | `host` |
| Slow servers or oversized HTTP payloads exhausting host resources | Per-run cap of 20 requests, max 5 redirects, 8 KiB URL, 16 KiB headers, 64 KiB request body, 1 MiB response body (with automatic decompression disabled), and shared `limits.timeout_ms` wall-clock deadline | `host`, `runtime` |

## What it relies on

Wasmtime being correct. A bug in Wasmtime can break everything above, so keep it up to date.

## Persistent storage

`omnirt run` keeps storage at `<data-dir>/<app>/shared/storage.json`. The default
data directory is `.omnirt/storage` relative to the current working directory.
Use `--data-dir` to point multiple invocations at the same host-controlled
directory. Keep that directory writable only by trusted local users. The runtime
checks both the manifest's storage request and the host's grant before opening it.

The host holds an exclusive lock on a separate lock file for each app for the
whole run. A concurrent run of the same app in that directory fails with a
message to retry once storage is free. Runs of different apps use separate locks.
Keys and values are stored as JSON byte arrays. Each successful change replaces
the previous snapshot atomically after flushing the new file, so a process
crash during a write leaves a complete snapshot.

## Known limits

- **`omnirt build` runs the `[build]` command from `app.toml` on your machine.** Only run `omnirt build` on app folders you trust, or pass `--no-build` to skip it. `omnirt run` and `omnirt verify` never execute this command.
- **omnirt doesn't know who anyone is.** The person in a run is whatever the host says. `omnirt run --person` and `--as` are for testing, and anyone can write any name in a person file. Checking identity is Omniport's job.
- **An app granted the clock knows when it runs.** It can behave differently on a certain date, so a test run today doesn't show what it does tomorrow. With storage as well, it can record when each run happened, and so when a person uses it. It can also see if the host's clock is wrong.
- **The clock isn't the only way to measure time.** `clock_now` can't time anything within a run, but an app that also has storage can compare runs to the nearest second, and whoever sees its log can time the lines.
- **Signatures are only required when `--trusted-key` is given.** `omnirt run` accepts unsigned bundles unless `--trusted-key` is passed; managing and distributing trusted public keys is up to the host.
- **An app is known by its name.** Two apps with the same name share storage.
- **Fuel doesn't measure how long a host function takes.** Each call has a [set cost](application-format.md#what-each-call-costs-in-fuel), so on a slow disk the time limit may stop the app first.
- **The time limit is checked every 10 ms**, so a run may go slightly over.
- **Only successful runs report memory use.** The summary's peak memory is the memory the app reserved (the size of its memory), not what it touched. A run that stops for a memory limit says how much the app asked for; one that stops for fuel, time or a crash says nothing about memory.
- **Limits are per run.** Nothing limits how many runs a host starts at once.
- **An app granted `network` can send any data it can read to its allowed origins.** Only pass `--allow-origin` for origins you trust with whatever data points or storage the same run is granted. `--allow-local-network` exposes loopback services (`127.0.0.0/8`, `::1`) on those allowed loopback origins and should only be used for local development and testing.

If you find a way around something in the table, please report it as described in [SECURITY.md](../SECURITY.md).

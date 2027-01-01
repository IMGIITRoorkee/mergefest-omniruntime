# Capability system

An app can compute and log without asking anyone. Anything more needs a **capability**: a permission for one thing, such as using storage or reading the name of the person using the app.

## What the loader checks

When an app loads, every import that requires a fixed capability must have that capability
declared in `app.toml`. For example, importing `omnirt.storage_get` requires
`storage = true` under `[capabilities]`. An app that imports `omnirt.data_point_get`
must declare at least one supported entry in `data_points`. The specific data point
depends on the function argument and is checked when the app calls it.

`omnirt build` and `omnirt verify` both load the app, so they report missing declarations
before the app runs.

## What each call checks

Two sets decide what an app gets in a run:

- **requested**: what the app's `app.toml` asks for. A wish, not a permission.
- **allowed**: what whoever runs the app is willing to give, such as `omnirt run --grant storage`. When Omniport runs apps, Omniport will decide this.

The app is **granted** only what is in both. Asking without being allowed, or being allowed without asking, gets nothing.

Every host function that needs a capability checks it first, on every call, before it does any work (`Grants::require` in `crates/host/src/capabilities.rs`). A call without the capability stops the app with an error that names the capability and the function:

```text
error: the app called `omnirt.storage_get`, which needs the `storage` capability, but it was not granted
If you trust this app, allow it with --grant storage
```

## The capabilities

| Capability | Ask in `app.toml` | Grant with | Lets the app |
| --- | --- | --- | --- |
| `storage` | `storage = true` | `--grant storage` | read, set and delete keys in its own storage |
| `clock` | `clock = true` | `--grant clock` | read the current date and time |
| `person.full_name` | `data_points = ["person.full_name"]` | `--grant person.full_name` | read the full name of the person using it |
| `network` | `network = ["https://api.example.com"]` | `--grant network --allow-origin https://api.example.com` | make outbound HTTP requests to allowed origins |

## The clock

An app granted `clock` can ask for the current time with `clock_now`, for example to stop taking answers after a deadline. In Rust, that's `omnirt_guest::clock::unix_seconds()`. A component calls `now` in the `omnirt:app/clock` interface.

- **Which time:** the host's date and time, as seconds since 1970-01-01 00:00 UTC. There is no time zone; an app that shows a local time has to add the offset itself (19,800 seconds for India).
- **How precise:** whole seconds, which is enough for a deadline.
- **Once per run:** the host reads its clock the first time the app asks, and gives the same answer for the rest of the run. So the app can't time its own work with it.

It needs a capability because it lets an app act differently depending on when it runs: behave well while it's being tested and badly a week later, for instance. [security-model.md](security-model.md) says what else it gives away.

## Data points

A **data point** is one piece of information about the person using the app, such as their full name. Each data point is its own capability, named exactly as Omniport names it (`person.full_name`, `student.enrolment_number`, and so on), so an app's permissions mean the same thing in omnirt and in Omniport. Don't invent other names such as `read_user_name`.

An app asks for data points in a list:

```toml
[capabilities]
data_points = ["person.full_name"]
```

Only `person.full_name` is supported so far. Any other name in `data_points` is an error when the app is checked.

The app reads a data point with the host function `data_point_get`, passing the data point's name. The host:

1. reads the name, and stops the app if omnirt doesn't support that data point
2. checks that the data point was granted, and stops the app if it wasn't
3. only then looks at the person, and returns the value, or `-1` if the run has no person

So the app never sees the whole person, only the data points it was granted, one at a time. The person comes from the run's *execution context*: for now, the test person given with `omnirt run --person` or `--as`.

In Rust, `omnirt_guest::person::full_name()` does all of this.

## Network

An app asks for outbound HTTP access by listing exact origins (`scheme://host[:port]`) under `[capabilities]` in `app.toml`:

```toml
[capabilities]
network = ["https://api.example.com"]
```

Paths, queries, fragments, userinfo, wildcards, and non-`http`/`https` schemes are rejected when `app.toml` is parsed.

At run time, the runner must both grant the capability (`--grant network`) and supply one or more `--allow-origin <ORIGIN>` flags. The effective allowlist is the exact `(scheme, host, port)` intersection of `capabilities.network` and `--allow-origin`. Omitting `--allow-origin` leaves the allowlist empty (fail-closed).

- **HTTPS by default:** `http://` origins and all loopback, private, link-local, and reserved IP ranges are blocked by default.
- **Local testing (`--allow-local-network`):** disabled by default. Passing `--allow-local-network` permits loopback addresses (`127.0.0.0/8`, `::1`) and `http://` for loopback origins while keeping the origin allowlist intersection and all non-loopback private/link-local blocks active.
- **Redirects & limits:** redirects are checked hop-by-hop against the same allowlist and IP filter (max 5 redirects; `Authorization` stripped cross-origin), requests are capped at 20 per run, and every request shares the run's `limits.timeout_ms` wall-clock deadline.

In Rust, `omnirt_guest::http` provides `get`, `send`, `Request`, `Response`, and `HttpError`.

## Adding a capability

1. Add a variant to `Capability` in `crates/manifest/src/lib.rs`, with its name in `name()` and in `ALL`.
2. Let `app.toml` ask for it: a `bool` in `RawCapabilities` for an ordinary capability, or nothing more for a data point (`data_points` already accepts any data point in `ALL`).
3. Add the host functions that need it in `crates/host/src/lib.rs`. Each calls `grants.require(...)` before anything else, and is listed in `FUNCTIONS` with the capability it needs.
4. If it gives the app something new, add it to `RunOptions` in `crates/runtime` and to `omnirt run` in `crates/cli`.
5. Wrap the host functions in `omnirt-guest`.
6. Test both sides: granted, it works; not granted, the app stops before anything happens.
7. Document it here, in [application-format.md](application-format.md) and in [security-model.md](security-model.md).

### Adding a data point

A data point is a capability with `is_data_point()` true, read through `data_point_get`, so it needs no new host function:

1. Add the variant, with Omniport's name for it, in `crates/manifest/src/lib.rs`.
2. Give `Person` the field, if it doesn't have it, in `crates/host/src/context.rs`, and return it from `ExecutionContext::data_point`.
3. Read it from the person file in `crates/cli/src/person.rs`.
4. Add a helper to `omnirt_guest::person`, and tests for granted and not granted.

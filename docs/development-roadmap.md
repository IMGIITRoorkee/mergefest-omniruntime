# Development roadmap

OmniRuntime is building v0.1: a small runtime that takes an app from source to a safe, limited run, built to run apps for Omniport later. This page lists what's done and what's still open. Most open items are an issue you can pick up.

## Done

- [x] `app.toml`, checked
- [x] Bundles with a BLAKE3 hash of every file
- [x] Running apps with Wasmtime, a fresh instance every run
- [x] Memory, fuel and time limits
- [x] Capabilities granted by the host and checked at every call
- [x] Storage in memory, separate for each app
- [x] Persistent storage for `omnirt run`, in each app's `shared/` directory
- [x] `omnirt new`, `build`, `run`, `verify`
- [x] App names that follow Omniport's rule
- [x] The execution context (who a run is for), with test people from `--person` and `--as`
- [x] Data points with Omniport's names, starting with `person.full_name`
- [x] Signed bundles (Ed25519)
- [x] The current time, for apps granted the clockain

## Easier to use

- More helpful CLI messages and commands, such as `omnirt extract`
- Passing input to an app and getting output back
- Checking at load that an app only uses capabilities it asks for
- More examples, including one in another language
- More tests

## Storage

- Storage quotas set in `app.toml`
- Deleting keys

## Capabilities

- Network access, limited to hosts the person running the app allows
- Reading an app's own files

## Trust

- Signed bundles (Ed25519)
- Apps known by who signed them, not just their name

## Omniport

Done once OmniRuntime is connected to Omniport, not before.

- More data points, such as `student.enrolment_number` and `person.roles`
- Omniport running `omnirt` and passing the logged-in person and the grants
- Roles, active statuses and IP address rings, as in Omniport's `acceptables`
- Storage per person, as well as per app
- Notifications and emails through Omniport

## Bigger ideas

These need a proposal before any code:

- Evaluate the [Component Model prototype](component-model.md) across languages and compare build times and bundle sizes
- An HTTP server that runs an app per request

## Not planned

- Running anything other than WebAssembly
- Hosting, accounts or billing: those belong to Omniport
- Logging people in or checking who they are: that is Omniport's job
- Being a general runtime for any platform: OmniRuntime is built for Omniport

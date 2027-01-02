# Security

OmniRuntime's job is to run code its users didn't write without letting that code do harm. A way around that is a security problem.

## What counts

- An app reading or changing another app's storage.
- An app calling a host function it wasn't granted, or a capability being granted without the host allowing it.
- An app using more memory, fuel, time or storage than its limits, or log output past the cap.
- An app reaching the host's files, network, environment or processes.
- A bundle that passes `omnirt verify` but contains something other than what its index lists, or that writes outside the target folder when unpacked.
- Anything that crashes or hangs the host process from inside an app.

Bugs in Wasmtime itself go to the [Wasmtime project](https://github.com/bytecodealliance/wasmtime/blob/main/SECURITY.md).

## Reporting

Don't open a public issue. Use GitHub's [private vulnerability reporting](https://github.com/IMGIITRoorkee/mergefest-omniruntime/security/advisories/new), or message a maintainer from [`.github/CODEOWNERS`](.github/CODEOWNERS) privately.

Include the app (a `.wat` file is ideal), its `app.toml`, the command you ran and what happened. We'll reply within a week, agree on a fix and a date, and credit you unless you'd rather we didn't.

## What isn't protected yet

[docs/security-model.md](docs/security-model.md) lists the known limits, including that bundle signatures are only checked when `--trusted-key` is provided and that fuel doesn't measure how long a host call takes. Reports about those are welcome as ordinary issues.

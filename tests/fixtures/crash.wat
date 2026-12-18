;; Traps straight away, like a Rust panic does.
(module
  (func (export "run") unreachable))

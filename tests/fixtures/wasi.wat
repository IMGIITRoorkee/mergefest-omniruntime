;; Imports a WASI function. openrt doesn't link WASI, so this must not load.
(module
  (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "run")))

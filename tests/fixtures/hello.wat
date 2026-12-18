;; Logs "Hello from OpenRuntime!" once. The same thing examples/hello-world does, written
;; by hand so tests don't need a Rust-to-wasm toolchain.
(module
  (import "openrt" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 16) "Hello from OpenRuntime!")
  (func (export "run")
    (call $log (i32.const 16) (i32.const 23))))

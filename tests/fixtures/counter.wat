;; Keeps a run count in storage under "count", as one ASCII digit, and logs "count: N".
;; Counts up to 9, which is enough for tests.
(module
  (import "openrt" "log" (func $log (param i32 i32)))
  (import "openrt" "storage_get" (func $get (param i32 i32 i32 i32) (result i32)))
  (import "openrt" "storage_set" (func $set (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "count")
  (data (i32.const 32) "count: 0")
  (func (export "run")
    (local $digit i32)
    (i32.store8 (i32.const 64) (i32.const 48)) ;; buffer at 64 starts as "0"
    ;; A missing key leaves the "0" in place.
    (drop (call $get (i32.const 0) (i32.const 5) (i32.const 64) (i32.const 1)))
    (local.set $digit (i32.add (i32.load8_u (i32.const 64)) (i32.const 1)))
    (i32.store8 (i32.const 64) (local.get $digit))
    (if (i32.ne (call $set (i32.const 0) (i32.const 5) (i32.const 64) (i32.const 1)) (i32.const 0))
      (then unreachable))
    (i32.store8 (i32.const 39) (local.get $digit))
    (call $log (i32.const 32) (i32.const 8))))

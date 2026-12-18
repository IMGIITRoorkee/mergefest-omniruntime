;; Adds one to a number in its own memory and logs "runs: N". If two runs shared an
;; instance, the second would log 2.
(module
  (import "openrt" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "runs: 0")
  (func (export "run")
    (i32.store8 (i32.const 6) (i32.add (i32.load8_u (i32.const 6)) (i32.const 1)))
    (call $log (i32.const 0) (i32.const 7))))

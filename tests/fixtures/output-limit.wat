;; Sets an output of exactly 1 MiB, then one of a byte more, and logs what happened to each.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "output_set" (func $output (param i32 i32) (result i32)))
  (memory (export "memory") 17)
  (data (i32.const 1048600) "set")
  (data (i32.const 1048608) "refused")
  (func $try (param $len i32)
    (local $status i32)
    (local.set $status (call $output (i32.const 0) (local.get $len)))
    (if (i32.eqz (local.get $status))
      (then (call $log (i32.const 1048600) (i32.const 3)))
      (else
        (if (i32.ne (local.get $status) (i32.const -2)) (then unreachable))
        (call $log (i32.const 1048608) (i32.const 7)))))
  (func (export "run")
    (call $try (i32.const 1048576))
    (call $try (i32.const 1048577))))

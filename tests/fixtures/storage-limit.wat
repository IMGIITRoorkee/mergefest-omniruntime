;; Stores exactly 1 KiB (a 1-byte key and 1023 bytes), then 1 byte more (a 1-byte key and
;; no value). Logs "stored" or "refused" for each write.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "storage_set" (func $set (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "ab")
  (data (i32.const 16) "stored")
  (data (i32.const 32) "refused")
  (func $report (param $status i32)
    (if (i32.eqz (local.get $status))
      (then (call $log (i32.const 16) (i32.const 6)))
      (else
        ;; Anything but -2 (over the limit) is a bug in the test.
        (if (i32.ne (local.get $status) (i32.const -2)) (then unreachable))
        (call $log (i32.const 32) (i32.const 7)))))
  (func (export "run")
    (call $report (call $set (i32.const 0) (i32.const 1) (i32.const 1024) (i32.const 1023)))
    (call $report (call $set (i32.const 1) (i32.const 1) (i32.const 1024) (i32.const 0)))))

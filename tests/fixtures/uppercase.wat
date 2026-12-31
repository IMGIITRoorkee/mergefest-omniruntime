;; Gives back its input with the letters a to z in capitals, or logs "no input". The same
;; idea as examples/uppercase, written by hand.
(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "input_get" (func $input (param i32 i32) (result i32)))
  (import "omnirt" "output_set" (func $output (param i32 i32) (result i32)))
  (memory (export "memory") 17)
  (data (i32.const 0) "no input")
  (func (export "run")
    (local $len i32)
    (local $at i32)
    (local $end i32)
    ;; The input goes into a 1 MiB buffer, the most there can be, at 64.
    (local.set $len (call $input (i32.const 64) (i32.const 1048576)))
    (if (i32.lt_s (local.get $len) (i32.const 0))
      (then
        (call $log (i32.const 0) (i32.const 8))
        (return)))
    (local.set $at (i32.const 64))
    (local.set $end (i32.add (i32.const 64) (local.get $len)))
    (block $done
      (loop $next
        (br_if $done (i32.eq (local.get $at) (local.get $end)))
        ;; a to z are 97 to 122, and each capital is 32 before its small letter.
        (if (i32.lt_u (i32.sub (i32.load8_u (local.get $at)) (i32.const 97)) (i32.const 26))
          (then
            (i32.store8 (local.get $at)
              (i32.sub (i32.load8_u (local.get $at)) (i32.const 32)))))
        (local.set $at (i32.add (local.get $at) (i32.const 1)))
        (br $next)))
    (if (call $output (i32.const 64) (local.get $len)) (then unreachable))))

;; Hands its input back as its output. Without an input, tries an output that is a byte over
;; 1 MiB and logs "refused".
(component
  (import "omnirt:app/logging@0.1.0" (instance $logging
    (export "log" (func (param "message" string)))))
  (import "omnirt:app/io@0.1.0" (instance $io
    (type $e (enum "too-large"))
    (export "output-error" (type $error (eq $e)))
    (export "input" (func (result (option (list u8)))))
    (export "set-output" (func (param "output" (list u8)) (result (result (error $error)))))))

  (core module $memory
    (memory (export "memory") 33)
    ;; The host calls this once, for room to put the input in: at 64.
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 64)))
  (core instance $m (instantiate $memory))
  (core func $log (canon lower (func $logging "log") (memory (core memory $m "memory"))))
  (core func $input (canon lower (func $io "input")
    (memory (core memory $m "memory")) (realloc (core func $m "realloc"))))
  (core func $output (canon lower (func $io "set-output") (memory (core memory $m "memory"))))

  (core module $app
    (import "host" "memory" (memory 33))
    (import "host" "log" (func $log (param i32 i32)))
    ;; The parameter is where the result goes: 1 if there is an input, then its address and
    ;; its length.
    (import "host" "input" (func $input (param i32)))
    ;; The result is 0 or 1 for ok or error.
    (import "host" "output" (func $output (param i32 i32 i32)))
    (data (i32.const 32) "refused")
    (func (export "run")
      (call $input (i32.const 0))
      (if (i32.load8_u (i32.const 0))
        (then
          (call $output (i32.load (i32.const 4)) (i32.load (i32.const 8)) (i32.const 16))
          (if (i32.load8_u (i32.const 16)) (then unreachable)))
        (else
          (call $output (i32.const 64) (i32.const 1048577) (i32.const 16))
          (if (i32.eqz (i32.load8_u (i32.const 16))) (then unreachable))
          (call $log (i32.const 32) (i32.const 7))))))

  (core instance $i (instantiate $app (with "host" (instance
    (export "memory" (memory $m "memory"))
    (export "log" (func $log))
    (export "input" (func $input))
    (export "output" (func $output))))))
  (func (export "run") (canon lift (core func $i "run"))))

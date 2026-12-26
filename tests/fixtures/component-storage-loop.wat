;; storage-loop.wat as a component.
(component
  (import "omnirt:app/storage@0.1.0" (instance $storage
    (type $e (enum "invalid-key" "quota-exceeded"))
    (export "storage-error" (type $error (eq $e)))
    (export "set" (func (param "key" (list u8)) (param "value" (list u8))
      (result (result (error $error)))))))

  (core module $memory (memory (export "memory") 1) (data (i32.const 0) "k"))
  (core instance $m (instantiate $memory))
  (core func $set (canon lower (func $storage "set") (memory (core memory $m "memory"))))

  (core module $app
    (import "host" "set" (func $set (param i32 i32 i32 i32 i32)))
    (func (export "run")
      (loop $again
        (call $set (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8))
        (br $again))))
  (core instance $i (instantiate $app
    (with "host" (instance (export "set" (func $set))))))
  (func (export "run") (canon lift (core func $i "run"))))

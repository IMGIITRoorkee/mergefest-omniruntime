;; Sets one byte in storage, over and over.
(module
  (import "omnirt" "storage_set" (func $set (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "k")
  (func (export "run")
    (loop $again
      (drop (call $set (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1)))
      (br $again))))

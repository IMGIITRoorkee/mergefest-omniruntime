;; Grows its memory one page (64 KiB) at a time until growing fails.
(module
  (memory (export "memory") 1)
  (func (export "run")
    (loop $more
      (br_if $more (i32.ne (memory.grow (i32.const 1)) (i32.const -1))))))

;; A tight loop of i64 arithmetic: a checksum of i*i + (i xor 31) for i below n.
(module
  (func (export "run") (param $n i32) (result i32)
    (local $i i64) (local $sum i64)
    (block $done
      (loop $next
        (br_if $done (i64.ge_u (local.get $i) (i64.extend_i32_u (local.get $n))))
        (local.set $sum (i64.add (local.get $sum)
          (i64.add (i64.mul (local.get $i) (local.get $i)) (i64.xor (local.get $i) (i64.const 31)))))
        (local.set $i (i64.add (local.get $i) (i64.const 1)))
        (br $next)))
    (i32.wrap_i64 (i64.xor (local.get $sum) (i64.shr_u (local.get $sum) (i64.const 32))))))

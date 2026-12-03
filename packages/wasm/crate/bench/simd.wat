;; A pass over 64 KiB of bytes, sixteen at a time: add, xor, store, and keep
;; an i32x4 running sum. v128.load/store, i8x16.add, v128.xor, i32x4.add and
;; extract_lane are all native in the JIT.
(module
  (memory 1)
  (func (export "run") (param $passes i32) (result i32)
    (local $i i32) (local $p i32) (local $v v128) (local $acc v128) (local $k v128) (local $x v128)
    (block $filled
      (loop $fill
        (br_if $filled (i32.ge_u (local.get $i) (i32.const 65536)))
        (i32.store8 (local.get $i) (i32.mul (local.get $i) (i32.const 31)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $fill)))
    (local.set $k (i8x16.splat (i32.const 3)))
    (local.set $x (v128.const i32x4 0x5a5a5a5a 0x0f0f0f0f 0x33333333 0x01020408))
    (block $end
      (loop $pass
        (br_if $end (i32.ge_u (local.get $p) (local.get $passes)))
        (local.set $i (i32.const 0))
        (block $row
          (loop $vec
            (br_if $row (i32.ge_u (local.get $i) (i32.const 65536)))
            (local.set $v
              (v128.xor (i8x16.add (v128.load (local.get $i)) (local.get $k)) (local.get $x)))
            (v128.store (local.get $i) (local.get $v))
            (local.set $acc (i32x4.add (local.get $acc) (local.get $v)))
            (local.set $i (i32.add (local.get $i) (i32.const 16)))
            (br $vec)))
        (local.set $p (i32.add (local.get $p) (i32.const 1)))
        (br $pass)))
    (i32.add
      (i32.add (i32x4.extract_lane 0 (local.get $acc)) (i32x4.extract_lane 1 (local.get $acc)))
      (i32.add (i32x4.extract_lane 2 (local.get $acc)) (i32x4.extract_lane 3 (local.get $acc))))))
